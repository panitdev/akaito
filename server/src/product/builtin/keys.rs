use crate::{
    product::{ErrorCode, scope::Scope},
    workspace::expected_owner,
};
use akaito_agent::{Client, Failure, Provider};
use axum::{
    Extension, Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response,
    routing::{get, put},
};
use pyratite::Identity;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Default)]
pub(crate) struct Keys(Option<Arc<LessSafeKey>>);

impl Keys {
    pub(crate) fn environment() -> Result<Self, &'static str> {
        const INVALID: &str = "AKAITO_SECRET_KEY must be 64 hex digits. AKAITO_SECRET_KEY는 64자리 16진수여야 합니다.";
        match std::env::var("AKAITO_SECRET_KEY") {
            Err(std::env::VarError::NotPresent) => Ok(Self::default()),
            value => value
                .ok()
                .and_then(|s| Self::parse(s.into()))
                .ok_or(INVALID),
        }
    }

    fn parse(value: SecretString) -> Option<Self> {
        let mut bytes = secrecy::SecretBox::new(Box::new([0u8; 32]));
        use secrecy::ExposeSecretMut;
        hex::decode_to_slice(value.expose_secret(), bytes.expose_secret_mut()).ok()?;
        let key = UnboundKey::new(&AES_256_GCM, bytes.expose_secret()).ok()?;
        Some(Self(Some(Arc::new(LessSafeKey::new(key)))))
    }
    pub(crate) fn enabled(&self) -> bool {
        self.0.is_some()
    }

    async fn store(
        &self,
        pool: &SqlitePool,
        w: Uuid,
        p: Provider,
        key: &SecretString,
    ) -> Result<(), ErrorCode> {
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| ErrorCode::Internal)?;
        let mut data = key.expose_secret().as_bytes().to_vec();
        self.0
            .as_ref()
            .ok_or(ErrorCode::Forbidden)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                binding(w, p),
                &mut data,
            )
            .map_err(|_| ErrorCode::Internal)?;
        sqlx::query(
            "INSERT INTO provider_key VALUES(?,?,?,?) ON CONFLICT(workspace_id,provider)
            DO UPDATE SET nonce=excluded.nonce,ciphertext=excluded.ciphertext",
        )
        .bind(w.to_string())
        .bind(p.name())
        .bind(nonce.as_slice())
        .bind(data)
        .execute(pool)
        .await?;
        Ok(())
    }
    pub(super) async fn load(
        &self,
        pool: &SqlitePool,
        w: Uuid,
        p: Provider,
    ) -> Result<SecretString, ErrorCode> {
        let (nonce, mut data): (Vec<u8>, Vec<u8>) = sqlx::query_as(
            "SELECT nonce,ciphertext FROM provider_key WHERE workspace_id=? AND provider=?",
        )
        .bind(w.to_string())
        .bind(p.name())
        .fetch_one(pool)
        .await?;
        let nonce = Nonce::try_assume_unique_for_key(&nonce).map_err(|_| ErrorCode::Internal)?;
        let len = self
            .0
            .as_ref()
            .ok_or(ErrorCode::Forbidden)?
            .open_in_place(nonce, binding(w, p), &mut data)
            .map_err(|_| ErrorCode::Internal)?
            .len();
        data.truncate(len);
        Ok(String::from_utf8(data)
            .map_err(|_| ErrorCode::Internal)?
            .into())
    }
}

fn binding(w: Uuid, p: Provider) -> Aad<Vec<u8>> {
    Aad::from(format!("akaito:{w}:{}", p.name()).into_bytes())
}

pub(crate) fn routes() -> Router<SqlitePool> {
    Router::new()
        .route("/providers", get(list))
        .route("/providers/{provider}", put(set).delete(delete))
        .route("/providers/{provider}/models", get(models))
}

async fn list(
    State(pool): State<SqlitePool>,
    Extension(identity): Extension<Identity>,
    Extension(keys): Extension<Keys>,
    Path(w): Path<Uuid>,
) -> Result<Json<Value>, ErrorCode> {
    Scope::owner_read(&pool, identity.id, w).await?;
    let providers: Vec<String> =
        sqlx::query_scalar("SELECT provider FROM provider_key WHERE workspace_id=?")
            .bind(w.to_string())
            .fetch_all(&pool)
            .await?;
    Ok(Json(json!({
        "available":keys.enabled(),
        "openai":{"configured":providers.iter().any(|p| p=="openai")},
        "anthropic":{"configured":providers.iter().any(|p| p=="anthropic")}
    })))
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Input {
    Object {
        #[serde(deserialize_with = "secret")]
        key: SecretString,
    },
}
fn secret<'de, D: serde::Deserializer<'de>>(d: D) -> Result<SecretString, D::Error> {
    String::deserialize(d).map(Into::into)
}

fn provider_error(f: Failure) -> response::ErrorResponse {
    (StatusCode::BAD_GATEWAY, Json(json!({"code":f}))).into()
}

async fn set(
    State(pool): State<SqlitePool>,
    Extension(identity): Extension<Identity>,
    Extension(keys): Extension<Keys>,
    Path((w, p)): Path<(Uuid, Provider)>,
    headers: HeaderMap,
    body: Result<Json<Input>, JsonRejection>,
) -> response::Result<Json<Value>> {
    expected_owner(&headers, &identity)?;
    Scope::owner_read(&pool, identity.id, w).await?;
    if !keys.enabled() {
        return Err(ErrorCode::Forbidden.into());
    }
    let Json(Input::Object { key }) = body.map_err(|_| ErrorCode::InvalidInput)?;
    let value = key.expose_secret();
    if value.is_empty() || value.len() > 4096 || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ErrorCode::InvalidInput.into());
    }
    Client::new(p, &key)
        .map_err(provider_error)?
        .models()
        .await
        .map_err(provider_error)?;
    keys.store(&pool, w, p, &key).await?;
    Ok(Json(json!({"configured":true})))
}

async fn delete(
    State(pool): State<SqlitePool>,
    Extension(identity): Extension<Identity>,
    Path((w, p)): Path<(Uuid, Provider)>,
    headers: HeaderMap,
) -> response::Result<Json<Value>> {
    expected_owner(&headers, &identity)?;
    Scope::owner_read(&pool, identity.id, w).await?;
    sqlx::query("DELETE FROM provider_key WHERE workspace_id=? AND provider=?")
        .bind(w.to_string())
        .bind(p.name())
        .execute(&pool)
        .await
        .map_err(ErrorCode::from)?;
    Ok(Json(json!({"configured":false})))
}

async fn models(
    State(pool): State<SqlitePool>,
    Extension(identity): Extension<Identity>,
    Extension(keys): Extension<Keys>,
    Path((w, p)): Path<(Uuid, Provider)>,
) -> response::Result<Json<Value>> {
    Scope::owner_read(&pool, identity.id, w).await?;
    let key = keys.load(&pool, w, p).await?;
    let mut ids = Client::new(p, &key)
        .map_err(provider_error)?
        .models()
        .await
        .map_err(provider_error)?;
    ids.retain(|id| !id.contains(key.expose_secret()));
    Ok(Json(json!({"models":ids})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn encrypted_replacement_is_bound_to_workspace_and_provider() {
        assert!(Keys::parse("short".into()).is_none());
        assert!(Keys::parse("xx".repeat(32).into()).is_none());
        let keys = Keys::parse("8f".repeat(32).into()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::open_database(dir.path().join("keys.db"))
            .await
            .unwrap();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        for w in [a, b] {
            let mut tx = pool.begin().await.unwrap();
            sqlx::query(
                "INSERT INTO workspace(workspace_id,owner_identity_id,name,owner_actor_id,system_actor_id)
                VALUES(?,'owner','test','a','b')",
            )
            .bind(w.to_string())
            .execute(&mut *tx)
            .await.unwrap();
            sqlx::query(
                "INSERT INTO actor(workspace_id,id,kind,name,name_key) VALUES
                (?1,'a','human','a','a'),(?1,'b','system','b','b')",
            )
            .bind(w.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }
        let mut last = Vec::new();
        for text in ["first", "second", "second"] {
            keys.store(&pool, a, Provider::OpenAI, &text.into())
                .await
                .unwrap();
            let secret = keys.load(&pool, a, Provider::OpenAI).await.unwrap();
            assert_eq!(secret.expose_secret(), text);
            assert!(!format!("{secret:?}").contains(text));
            let (nonce, cipher): (Vec<u8>, Vec<u8>) =
                sqlx::query_as("SELECT nonce,ciphertext FROM provider_key")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_ne!(last, nonce);
            last = nonce;
            assert!(!cipher.windows(text.len()).any(|s| s == text.as_bytes()));
        }
        sqlx::query("UPDATE provider_key SET provider='anthropic'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(keys.load(&pool, a, Provider::Anthropic).await.is_err());
        sqlx::query("UPDATE provider_key SET provider='openai',workspace_id=?")
            .bind(b.to_string())
            .execute(&pool)
            .await
            .unwrap();
        assert!(keys.load(&pool, b, Provider::OpenAI).await.is_err());
    }
}
