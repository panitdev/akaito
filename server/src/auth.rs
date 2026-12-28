use axum::{
    Router,
    extract::Request,
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
};
use cookie::{Cookie, SameSite};
use pyratite::{
    AuthProvider, AuthSession, EmbeddedConfig, EmbeddedProvider, RemoteConfig, RemoteProvider,
    router::{BrowserRouterConfig, PostgresRateLimiter},
};
use secrecy::SecretString;
use std::{path::Path, sync::Arc, time::Duration};
use url::Url;
use uuid::Uuid;

pub enum AuthConfig {
    Embedded(SecretString),
    Remote {
        base_url: Url,
        service_token: SecretString,
    },
}

#[derive(Clone)]
pub(crate) struct Auth(Arc<dyn AuthProvider>);

impl AsRef<Arc<dyn AuthProvider>> for Auth {
    fn as_ref(&self) -> &Arc<dyn AuthProvider> {
        &self.0
    }
}

pub(crate) async fn browser(
    path: &Path,
    origin: &Url,
    auth: AuthConfig,
) -> Result<(Auth, Router), &'static str> {
    const AUTH_ERROR: &str =
        "Cannot open the sign-in database. 로그인 데이터베이스를 열 수 없습니다.";
    let session_ttl = Duration::from_secs(7 * 24 * 60 * 60);
    let public = origin.origin().ascii_serialization();
    // The remote proxy uses only the cookie domain and browser origins.
    let mut config = BrowserRouterConfig {
        cookie_domain: origin.host_str().ok_or(AUTH_ERROR)?.to_owned(),
        session_ttl,
        auth_ui_origin: public.clone(),
        session_cors_origins: vec![],
        browser_public_origin: Some(public),
        rate_limiter: None,
        return_origins: None,
        bare_identifier_directory: None,
        factor_policy: None,
        allow_inline: Some(true),
        multi_account: false,
        maintenance_interval: None,
    };
    let provider: Arc<dyn AuthProvider> = match auth {
        AuthConfig::Embedded(pepper) => {
            // Pyratite seeds the self-service directory at UUID 1 in SQLite.
            config.bare_identifier_directory = Some(Uuid::from_u128(1));
            let provider = EmbeddedProvider::new(EmbeddedConfig {
                database_url: path.to_str().ok_or(AUTH_ERROR)?.into(),
                pepper,
                session_ttl,
                bare_identifier_directory: config.bare_identifier_directory,
            })
            .await
            .map_err(|_| AUTH_ERROR)?;
            // Despite its name this uses the embedded engine's SQLite counters.
            config.rate_limiter = Some(Arc::new(PostgresRateLimiter::new(
                provider.engine(),
                Default::default(),
            )));
            Arc::new(provider)
        }
        AuthConfig::Remote {
            base_url,
            service_token,
        } => Arc::new(
            RemoteProvider::new(RemoteConfig {
                base_url,
                service_token,
                // Proxied logout cannot invalidate cached bearer sessions.
                cache_ttl: Duration::from_secs(5),
                cache_max_entries: 10_000,
                timeout: Duration::from_secs(5),
            })
            .map_err(|_| "Cannot initialize Pyratite. Pyratite를 초기화할 수 없습니다.")?,
        ),
    };
    let router = provider.clone().browser_router(config);
    Ok((
        Auth(provider),
        router.layer(middleware::map_response(host_only)),
    ))
}

// Akaito has one public host. Keep both issuance and clearing local to that host.
async fn host_only(mut response: Response) -> Result<Response, StatusCode> {
    for (name, header) in response.headers_mut() {
        if name != header::SET_COOKIE {
            continue;
        }
        let error = StatusCode::INTERNAL_SERVER_ERROR;
        let mut cookie = Cookie::parse(header.to_str().map_err(|_| error)?).map_err(|_| error)?;
        cookie.unset_domain();
        cookie.set_same_site(SameSite::Lax);
        *header = cookie.to_string().parse().map_err(|_| error)?;
        header.set_sensitive(true);
    }
    Ok(response)
}

pub(crate) async fn require_session(
    AuthSession(session): AuthSession,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !request.method().is_safe() {
        let mut csrf = request.headers().get_all("x-pyratite-csrf").iter();
        if !csrf.next().is_some_and(|value| value == "1") || csrf.next().is_some() {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    request.extensions_mut().insert(session.identity);
    Ok(next.run(request).await)
}
