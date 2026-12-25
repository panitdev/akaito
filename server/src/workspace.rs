use crate::contract::{CreateWorkspace, Session, Workspace};
use axum::{
    Extension, Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use icu_casemap::CaseMapper;
use icu_normalizer::ComposingNormalizer;
use pyratite::Identity;
use sqlx::SqlitePool;
use uuid::Uuid;

pub(crate) fn routes(pool: SqlitePool) -> Router {
    Router::new()
        .route("/session", get(session))
        .route("/workspaces", post(create))
        .route("/workspaces/{workspace_id}", get(read))
        .nest(
            "/workspaces/{workspace_id}",
            crate::product::api::routes()
                .merge(crate::daemon::machines::routes())
                .merge(crate::daemon::api::routes()),
        )
        .with_state(pool)
}

pub(crate) fn name_key(name: &str) -> String {
    let nfkc = ComposingNormalizer::new_nfkc();
    let normalized = nfkc.normalize(name);
    let folded = CaseMapper::new().fold_string(&normalized);
    nfkc.normalize(&folded)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn display_name(identity: &Identity) -> &str {
    let name = identity.display_name.trim();
    if name.is_empty() || name.contains(char::is_control) {
        identity.username.as_str()
    } else {
        name
    }
}

fn database_error(_: sqlx::Error) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn session(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
) -> Result<Json<Session>, StatusCode> {
    let workspaces = sqlx::query_as(
        "SELECT workspace_id AS id, name, owner_actor_id AS actor_id
         FROM workspace WHERE owner_identity_id = ? ORDER BY name, workspace_id",
    )
    .bind(identity.id.to_string())
    .fetch_all(&pool)
    .await
    .map_err(database_error)?;
    Ok(Json(Session {
        identity_id: identity.id,
        name: display_name(&identity).to_owned(),
        workspaces,
    }))
}

async fn read(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    Path(workspace_id): Path<String>,
) -> Result<Json<Workspace>, StatusCode> {
    let workspace = sqlx::query_as(
        "SELECT workspace_id AS id, name, owner_actor_id AS actor_id
         FROM workspace WHERE workspace_id = ? AND owner_identity_id = ?",
    )
    .bind(workspace_id)
    .bind(identity.id.to_string())
    .fetch_optional(&pool)
    .await
    .map_err(database_error)?
    .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(workspace))
}

// A different tab may have replaced the session since this form opened.
pub(crate) fn expected_owner(
    headers: &HeaderMap,
    identity: &Identity,
) -> Result<String, StatusCode> {
    let owner = identity.id.to_string();
    if !headers
        .get_all("x-akaito-expected-identity")
        .iter()
        .eq([owner.as_str()])
    {
        return Err(StatusCode::PRECONDITION_FAILED);
    }
    Ok(owner)
}

async fn create(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    headers: HeaderMap,
    body: Result<Json<CreateWorkspace>, JsonRejection>,
) -> Result<(StatusCode, Json<Workspace>), StatusCode> {
    let owner = expected_owner(&headers, &identity)?;
    let Json(input) = body.map_err(|error| error.status())?;
    let workspace = Workspace {
        id: Uuid::new_v4().to_string(),
        name: input.name,
        actor_id: Uuid::new_v4().to_string(),
    };
    let system_id = Uuid::new_v4().to_string();
    let name = display_name(&identity);
    let key = name_key(name);
    let mut tx = pool.begin().await.map_err(database_error)?;
    sqlx::query(
        "INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&workspace.id)
    .bind(owner)
    .bind(&workspace.name)
    .bind(&workspace.actor_id)
    .bind(&system_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    sqlx::query(
        "INSERT INTO actor (workspace_id, id, kind, name, name_key)
         VALUES (?, ?, 'human', ?, ?), (?, ?, 'system', 'Akaito', 'akaito')",
    )
    .bind(&workspace.id)
    .bind(&workspace.actor_id)
    .bind(name)
    .bind(key)
    .bind(&workspace.id)
    .bind(system_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(workspace)))
}
