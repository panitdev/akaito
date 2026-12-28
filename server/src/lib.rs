mod auth;
pub use auth::AuthConfig;
pub mod contract;
pub mod daemon;
pub mod product;
mod workspace;

use axum::{
    Router,
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use secrecy::ExposeSecret;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use std::{
    fs::DirBuilder,
    net::{IpAddr, SocketAddr},
    path::Path,
};
use tower_http::services::{ServeDir, ServeFile};
use url::{Host, Position, Url};

/// Open the application database. Pyratite manages its own SQLite file.
pub async fn open_database(path: impl AsRef<Path>) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .pragma("recursive_triggers", "ON")
        // The container has no writable temporary directory for migrations.
        .pragma("temp_store", "MEMORY")
        .journal_mode(SqliteJournalMode::Wal);
    let pool = SqlitePool::connect_with(options).await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}

fn public_origin(bind: SocketAddr, value: &str) -> Result<Url, &'static str> {
    const INVALID: &str = "Set AKAITO_ORIGIN to an HTTPS origin or use HTTP on loopback only. AKAITO_ORIGIN에 HTTPS 주소를 지정하세요. HTTP는 루프백에서만 사용할 수 있습니다.";
    let url = Url::parse(value).map_err(|_| INVALID)?;
    let local = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    let allowed =
        url.scheme() == "https" || (url.scheme() == "http" && local && bind.ip().is_loopback());
    if !allowed || value.strip_suffix('/').unwrap_or(value) != url.origin().ascii_serialization() {
        return Err(INVALID);
    }
    Ok(url)
}

// ServeDir follows symlinks. Validate the build at startup and treat it as
// immutable until the next server restart.
fn check_web_build(web: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind;
    let assets = web.join("assets");
    if !web.symlink_metadata()?.is_dir()
        || !web.join("index.html").symlink_metadata()?.is_file()
        || !assets.symlink_metadata()?.is_dir()
    {
        return Err(ErrorKind::InvalidData.into());
    }

    let mut directories = vec![assets];
    while let Some(directory) = directories.pop() {
        for entry in directory.read_dir()? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                directories.push(entry.path());
            } else if !kind.is_file() {
                return Err(ErrorKind::InvalidData.into());
            }
        }
    }
    Ok(())
}

/// HTTPS deployments terminate TLS at a trusted ingress preserving the public Host.
pub async fn router(
    bind: SocketAddr,
    origin: &str,
    data: &Path,
    web: &Path,
    auth: AuthConfig,
) -> Result<Router, &'static str> {
    let origin = public_origin(bind, origin)?;
    let keys = product::builtin::Keys::environment()?;
    if let AuthConfig::Embedded(pepper) = &auth
        && pepper.expose_secret().trim().len() < 32
    {
        return Err(
            "Set AKAITO_PEPPER to a private random value of at least 32 bytes. AKAITO_PEPPER에 32바이트 이상의 무작위 비밀 값을 지정하세요.",
        );
    }
    const WEB_ERROR: &str = "Check AKAITO_WEB_DIR for a complete build without symlinks. AKAITO_WEB_DIR에 심볼릭 링크 없이 빌드된 웹 앱이 있는지 확인하세요.";
    check_web_build(web).map_err(|_| WEB_ERROR)?;
    let web = web.canonicalize().map_err(|_| WEB_ERROR)?;
    let index = web.join("index.html");
    let assets = web.join("assets");

    let mut directory = DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    const DATA_ERROR: &str = "Cannot open AKAITO_DATA_DIR. AKAITO_DATA_DIR을 열 수 없습니다.";
    directory.create(data).map_err(|_| DATA_ERROR)?;
    let data = data.canonicalize().map_err(|_| DATA_ERROR)?;
    if data.starts_with(&web) {
        return Err(
            "Keep AKAITO_DATA_DIR outside AKAITO_WEB_DIR. AKAITO_WEB_DIR 밖에 AKAITO_DATA_DIR을 지정하세요.",
        );
    }
    // Hold the instance lock for the router and any upgraded sockets.
    // A second listener on another port must not clear the first one's links.
    let instance = std::fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data.join("server.lock"))
        .map_err(|_| DATA_ERROR)?;
    instance.try_lock().map_err(|_| "Cannot lock AKAITO_DATA_DIR. Check for another running server. AKAITO_DATA_DIR을 잠글 수 없습니다. 실행 중인 다른 서버를 확인하세요.")?;
    let pool = open_database(data.join("app.db")).await.map_err(
        |_| "Cannot open workspace database. 워크스페이스 데이터베이스를 열 수 없습니다.",
    )?;
    // Sockets do not survive a process restart. Opening an additional
    // database handle in the running server must not invalidate live links.
    sqlx::query("UPDATE daemon SET connection_id = NULL WHERE connection_id IS NOT NULL")
        .execute(&pool)
        .await
        .map_err(|_| "Cannot reset machine connections. 기기 연결을 초기화할 수 없습니다.")?;
    let (provider, browser) = auth::browser(&data.join("auth.db"), &origin, auth).await?;
    let executor = product::builtin::start(pool.clone(), keys.clone())
        .await
        .map_err(|_| "Cannot recover server runs. 서버 실행을 복구할 수 없습니다.")?;
    let api = workspace::routes(pool.clone())
        .layer(axum::Extension(keys))
        .layer(axum::Extension(executor))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn_with_state(
            provider,
            auth::require_session,
        ));

    Ok(Router::new()
        .nest("/api", api)
        .nest("/auth", browser)
        .merge(daemon::link::routes(pool, instance))
        .route_service("/", ServeFile::new(&index))
        .route_service("/index.html", ServeFile::new(index))
        .nest_service("/assets", ServeDir::new(assets))
        .layer(middleware::from_fn_with_state(origin, same_origin)))
}

/// Behind a proxy every visitor has the proxy's address, so one of them could
/// use up everyone's sign-in attempts. Take the visitor's address from the
/// proxy instead. Only for a server that nothing but the proxy can reach.
pub fn behind_proxy(app: Router) -> Router {
    app.layer(middleware::from_fn(visitor_address))
}

async fn visitor_address(mut request: Request, next: Next) -> Response {
    // The proxy appends the address it saw. Anything before it is unverified.
    let visitor = request
        .headers()
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|value| value.to_str().ok()?.rsplit(',').next()?.trim().parse().ok());
    if let Some(ip) = visitor {
        let ip: IpAddr = ip;
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(ip, 0)));
    }
    next.run(request).await
}

async fn same_origin(State(origin): State<Url>, request: Request, next: Next) -> Response {
    let authority = &origin[Position::BeforeHost..Position::AfterPort];
    let headers = request.headers();
    let mut hosts = headers.get_all(header::HOST).iter();
    let host = hosts.next().map(HeaderValue::as_bytes);
    let target = request.uri().authority().map(|a| a.as_str().as_bytes());
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let valid = host.or(target).is_some()
        && hosts.next().is_none()
        && host
            .into_iter()
            .chain(target)
            .all(|h| h.eq_ignore_ascii_case(authority.as_bytes()))
        && request
            .uri()
            .scheme_str()
            .is_none_or(|s| s == origin.scheme())
        && origins
            .next()
            .is_none_or(|o| o == &origin[..Position::AfterPort])
        && origins.next().is_none();
    let asset = request.uri().path().starts_with("/assets/");
    let mut response = if valid {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    if !asset {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_address_added_by_the_proxy_counts() {
        use axum::{body::Body, routing::get};
        use tower::ServiceExt;
        let echo = |ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.to_string() };
        let app = Router::new().route("/", get(echo));
        for (proxied, forwarded, expected) in [
            (true, vec!["198.51.100.7"], "198.51.100.7:0"),
            (true, vec!["203.0.113.9, 198.51.100.7"], "198.51.100.7:0"),
            (true, vec!["203.0.113.9", "2001:db8::7"], "[2001:db8::7]:0"),
            (true, vec!["203.0.113.9, unknown"], "10.0.0.2:80"),
            (true, vec![], "10.0.0.2:80"),
            (false, vec!["198.51.100.7"], "10.0.0.2:80"),
        ] {
            let peer: SocketAddr = "10.0.0.2:80".parse().unwrap();
            let mut request = Request::builder().uri("/").extension(ConnectInfo(peer));
            for value in &forwarded {
                request = request.header("x-forwarded-for", *value);
            }
            let app = if proxied {
                behind_proxy(app.clone())
            } else {
                app.clone()
            };
            let response = app
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let body = axum::body::to_bytes(response.into_body(), 64)
                .await
                .unwrap();
            assert_eq!(body, expected, "{forwarded:?}");
        }
    }

    #[test]
    fn http_requires_loopback_and_configuration_is_an_origin() {
        let local = "127.0.0.1:3210".parse().unwrap();
        let public = "0.0.0.0:3210".parse().unwrap();
        for value in ["http://localhost:3210", "http://127.0.0.1", "http://[::1]"] {
            assert!(public_origin(local, value).is_ok());
            assert!(public_origin(public, value).is_err());
        }
        assert!(public_origin(public, "https://akaito.example").is_ok());
        for value in [
            "http://akaito.example",
            "http://localhost.example",
            "https://user@akaito.example",
            "https://akaito.example/app",
            "https://akaito.example/?query",
            "https://akaito.example/#fragment",
            "ftp://localhost",
        ] {
            assert!(public_origin(local, value).is_err(), "{value}");
        }
    }
}
