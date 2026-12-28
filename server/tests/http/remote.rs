use super::*;
use akaito_server::{AuthConfig, behind_proxy};
use axum::{
    Json,
    http::StatusCode,
    routing::{get as route_get, post},
};
use tokio::net::TcpListener;

const SERVICE: &str = "aeg_svc_mock_service";
const COOKIE: &str = "pyratite_session=aeg_s_valid";
const OWNER: &str = "01943c4b-fdeb-74e6-b315-703e5601a857";

async fn verify(headers: HeaderMap, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    assert!(headers[header::AUTHORIZATION] == format!("Bearer {SERVICE}"));
    if body["token"] != "aeg_s_valid" {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"invalid_token"})),
        );
    }
    let issued = "2026-12-01T00:00:00Z";
    let directory = Uuid::from_u128(1);
    (
        StatusCode::OK,
        Json(json!({
            "id": Uuid::new_v4(), "issued_at": issued, "expires_at": "2099-01-01T00:00:00Z",
            "authenticated_via": "password", "directory_id": directory,
            "directory_kind": "managed", "username": "mina", "address_id": Uuid::new_v4(),
            "identity": {
                "id": OWNER, "directory_id": directory, "username": "mina",
                "display_name": "Mina", "state": "active", "created_at": issued, "updated_at": issued
            }
        })),
    )
}

async fn login(headers: HeaderMap) -> HeaderMap {
    for (key, expected) in [
        ("x-pyratite-service-token", SERVICE),
        ("x-pyratite-client-ip", "192.0.2.7"),
        (
            "cookie",
            "pyratite_session=aeg_s_valid; pyratite_browser=browser",
        ),
    ] {
        assert!(headers.get_all(key).iter().eq([expected]), "{key}");
    }
    let mut response = HeaderMap::new();
    response.insert(
        header::SET_COOKIE,
        "pyratite_session=aeg_s_valid; Domain=.panit.dev; Path=/; Secure; HttpOnly; Max-Age=300"
            .parse()
            .unwrap(),
    );
    response
}

async fn remote(root: &Path, addr: SocketAddr) -> Router {
    let app = router(
        "127.0.0.1:3210".parse().unwrap(),
        ORIGIN,
        &root.join("data"),
        &web_build(root),
        AuthConfig::Remote {
            base_url: format!("http://{addr}").parse().unwrap(),
            service_token: SERVICE.into(),
        },
    )
    .await
    .unwrap();
    behind_proxy(app)
}

#[tokio::test]
async fn remote_sessions_and_browser_proxy() {
    let root = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock = Router::new()
        .route("/v1/sessions/verify", post(verify))
        .route("/v1/login", route_get(login));
    let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    let app = remote(root.path(), addr).await;
    let mut req = request(
        "/auth/v1/login",
        "other=private; pyratite_session=aeg_s_valid; pyratite_browser=browser; pyratite_other=private",
        None,
    );
    for (name, value) in [
        ("x-forwarded-for", "203.0.113.1, 192.0.2.7"),
        ("x-pyratite-service-token", "forged"),
        ("x-pyratite-client-ip", "203.0.113.2"),
    ] {
        req.headers_mut().insert(name, value.parse().unwrap());
    }
    let (headers, _) = send(&app, req, 200).await;
    assert_eq!(session_cookie(&headers, false), COOKIE);
    assert_eq!(
        get(&app, "/api/session", COOKIE).await["identity_id"],
        OWNER
    );
    let mut req = workspace_request(COOKIE, OWNER, json!({"name":"Studio"}));
    req.headers_mut().remove(CSRF);
    send(&app, req, 401).await;
    create(&app, COOKIE, "Studio").await;
    let pool = open_database(root.path().join("data/app.db"))
        .await
        .unwrap();
    let owner: String = sqlx::query_scalar("SELECT owner_identity_id FROM workspace")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(owner, OWNER);
    send(
        &app,
        request("/api/session", "pyratite_session=aeg_s_bad", None),
        401,
    )
    .await;
    assert!(!root.path().join("data/auth.db").exists());
    server.abort();
}

#[tokio::test]
async fn unavailable_pyratite_allows_startup_and_returns_503() {
    let root = tempdir().unwrap();
    let addr = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let app = remote(root.path(), addr).await;
    send(&app, request("/api/session", COOKIE, None), 503).await;
    assert!(!root.path().join("data/auth.db").exists());
}

#[test]
fn invalid_remote_settings_stop_startup_without_disclosing_secrets() {
    let url = Some("http://surge:3000");
    let token = Some(SERVICE);
    for (url, token) in [
        (url, None),
        (None, token),
        (Some(""), token),
        (url, Some("")),
        (url, Some(" ")),
        (url, Some("aeg_svc_bad\nheader")),
        (url, Some("wrong")),
        (Some("ftp://host"), token),
        (Some("http:///"), token),
        (Some("https://user:private@host"), token),
        (Some("http://@host"), token),
        (Some("http://host?query"), token),
        (Some("https://host#fragment"), token),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_akaito-server"));
        command
            .env_clear()
            .env("AKAITO_BIND", "127.0.0.1:0")
            .env("AKAITO_PEPPER", "long-enough-for-embedded-mode-test")
            .env("AKAITO_WEB_DIR", "missing");
        if let Some(url) = url {
            command.env("AKAITO_PYRATITE_URL", url);
        }
        if let Some(token) = token {
            command.env("AKAITO_PYRATITE_TOKEN", token);
        }
        let result = command.output().unwrap();
        assert!(!result.status.success());
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(
            stderr.contains("AKAITO_PYRATITE_")
                && (stderr.contains("지정") || stderr.contains("잘못"))
        );
        assert!(!stderr.contains("aeg_svc_") && !stderr.contains("private"));
        assert!(result.stdout.is_empty());
    }
}
