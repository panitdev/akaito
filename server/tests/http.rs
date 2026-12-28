#[path = "http/approvals.rs"]
mod approvals;
#[path = "http/machines.rs"]
mod machines;
#[path = "http/product.rs"]
mod product;
#[path = "http/remote.rs"]
mod remote;
pub mod support;

use akaito_server::{open_database, router};
use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, Request, header},
};
use cookie::{Cookie, SameSite};
use serde_json::{Value, json};
use std::{
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::tempdir;
use tower::ServiceExt;
use uuid::Uuid;

const HOST: &str = "localhost:3210";
const ORIGIN: &str = "http://localhost:3210";
const CSRF: &str = "x-pyratite-csrf";
const EXPECTED: &str = "x-akaito-expected-identity";
const PASSWORD: &str = "fixture-password-for-this-test";

fn web_build(root: &Path) -> PathBuf {
    let web = root.join("web");
    fs::create_dir_all(web.join("assets")).unwrap();
    fs::write(web.join("index.html"), "<title>Akaito</title>").unwrap();
    fs::write(web.join("assets/main.js"), "test()").unwrap();
    fs::write(web.join("outside.txt"), "outside assets").unwrap();
    web
}

async fn start(data: &Path, web: &Path) -> Result<Router, &'static str> {
    router(
        "127.0.0.1:3210".parse().unwrap(),
        ORIGIN,
        data,
        web,
        akaito_server::AuthConfig::Embedded("local-fixture-pepper-for-reopening-tests".into()),
    )
    .await
}

async fn app(root: &Path) -> Router {
    start(&root.join("data"), &web_build(root)).await.unwrap()
}

fn request(path: &str, cookie: &str, body: Option<Value>) -> Request<Body> {
    let peer: SocketAddr = "127.0.0.1:54321".parse().unwrap();
    let mut req = Request::builder()
        .uri(path)
        .extension(ConnectInfo(peer))
        .header(header::HOST, HOST)
        .header(header::ACCEPT, "application/json");
    if !cookie.is_empty() {
        req = req.header(header::COOKIE, cookie);
    }
    if let Some(body) = body {
        req.method("POST")
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json")
            .header(CSRF, "1")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        req.body(Body::empty()).unwrap()
    }
}

async fn send(app: &Router, request: Request<Body>, status: u16) -> (HeaderMap, Bytes) {
    let path = request.uri().path().to_owned();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), status, "{path}");
    let (parts, body) = response.into_parts();
    if path.starts_with("/api/") || path.starts_with("/auth/") {
        assert_eq!(parts.headers[header::CACHE_CONTROL], "no-store", "{path}");
    }
    (parts.headers, to_bytes(body, 64 * 1024).await.unwrap())
}

async fn get(app: &Router, path: &str, cookie: &str) -> Value {
    let (_, body) = send(app, request(path, cookie, None), 200).await;
    serde_json::from_slice(&body).unwrap()
}

fn session_cookie(headers: &HeaderMap, cleared: bool) -> String {
    let raw = headers[header::SET_COOKIE].to_str().unwrap();
    let cookie = Cookie::parse(raw).unwrap();
    assert_eq!(cookie.name(), "pyratite_session");
    assert_eq!(cookie.domain(), None);
    assert_eq!(cookie.path(), Some("/"));
    assert_eq!(cookie.secure(), Some(true));
    assert_eq!(cookie.http_only(), Some(true));
    assert_eq!(cookie.same_site(), Some(SameSite::Lax));
    assert_eq!(cookie.max_age().unwrap().is_zero(), cleared);
    assert_eq!(cookie.value().is_empty(), cleared);
    format!("{}={}", cookie.name(), cookie.value())
}

async fn flow(app: &Router, username: &str) -> (String, Value) {
    let flow = get(app, "/auth/v1/login", "").await;
    let path = format!("/auth/v1/flows/{}", flow["flow_id"].as_str().unwrap());
    let csrf = &flow["csrf_token"];
    let identify = json!({"identifier": username, "csrf_token": csrf});
    send(
        app,
        request(&format!("{path}/identify"), "", Some(identify)),
        200,
    )
    .await;
    (path, json!({"password": PASSWORD, "csrf_token": csrf}))
}

async fn register(app: &Router, username: &str, name: &str) -> String {
    let (path, mut body) = flow(app, username).await;
    body["display_name"] = json!(name);
    let (headers, _) = send(
        app,
        request(&format!("{path}/register"), "", Some(body)),
        201,
    )
    .await;
    session_cookie(&headers, false)
}

fn workspace_request(cookie: &str, expected: &str, body: Value) -> Request<Body> {
    let mut req = request("/api/workspaces", cookie, Some(body));
    req.headers_mut()
        .insert(EXPECTED, expected.parse().unwrap());
    req
}

async fn create(app: &Router, cookie: &str, name: &str) -> Value {
    let user = get(app, "/api/session", cookie).await;
    let req = workspace_request(
        cookie,
        user["identity_id"].as_str().unwrap(),
        json!({"name": name}),
    );
    let (_, body) = send(app, req, 201).await;
    let workspace: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(workspace.as_object().unwrap().len(), 3);
    assert_eq!(workspace["name"], name.trim());
    for field in ["actor_id", "id"] {
        Uuid::parse_str(workspace[field].as_str().unwrap()).unwrap();
    }
    workspace
}

fn location(workspace: &Value) -> String {
    format!("/api/workspaces/{}", workspace["id"].as_str().unwrap())
}

#[tokio::test]
async fn sqlite_login_and_workspace_survive_reopening_but_a_revoked_cookie_does_not() {
    let root = tempdir().unwrap();
    let first = app(root.path()).await;
    let cookie = register(&first, "mina", "미나").await;
    let user = get(&first, "/auth/v1/whoami", &cookie).await;
    let identity = &user["identity"]["id"];
    Uuid::parse_str(identity.as_str().unwrap()).unwrap();
    let empty = json!({"identity_id": identity, "name": "미나", "workspaces": []});
    assert_eq!(get(&first, "/api/session", &cookie).await, empty);
    let workspace = create(&first, &cookie, "  스튜디오\u{3000}").await;

    let mut logout = request("/auth/v1/logout", &cookie, Some(json!({})));
    logout.headers_mut().remove(CSRF);
    send(&first, logout, 401).await;
    let logout = request("/auth/v1/logout", &cookie, Some(json!({})));
    let (headers, _) = send(&first, logout, 204).await;
    session_cookie(&headers, true);
    send(&first, request("/api/session", &cookie, None), 401).await;
    drop(first);

    let second = app(root.path()).await;
    for path in ["/auth/v1/whoami", "/api/session", &location(&workspace)] {
        send(&second, request(path, &cookie, None), 401).await;
    }
    let new_workspace = request("/api/workspaces", &cookie, Some(json!({"name":"forged"})));
    send(&second, new_workspace, 401).await;
    let (path, mut body) = flow(&second, "mina").await;
    let password = format!("{path}/password");
    body["password"] = json!("incorrect-fixture-password");
    let (headers, _) = send(&second, request(&password, "", Some(body)), 401).await;
    assert!(!headers.contains_key(header::SET_COOKIE));

    let (path, body) = flow(&second, "mina").await;
    let login = request(&format!("{path}/password"), "", Some(body));
    let (headers, _) = send(&second, login, 200).await;
    let fresh = session_cookie(&headers, false);
    let restored = json!({"identity_id": identity, "name":"미나", "workspaces": [workspace]});
    assert_eq!(get(&second, "/api/session", &fresh).await, restored);
    assert_eq!(get(&second, &location(&workspace), &fresh).await, workspace);
    send(&second, request("/api/session", &cookie, None), 401).await;
}

#[tokio::test]
async fn workspace_and_actor_selection_are_scoped_to_the_verified_owner() {
    let root = tempdir().unwrap();
    let app = app(root.path()).await;
    let mina = register(&app, "mina", "Ｍina  Straße\u{3000}한").await;
    let jun = register(&app, "jun", "Jun").await;
    let a = create(&app, &mina, "A").await;
    let b = create(&app, &mina, "B").await;
    let c = create(&app, &jun, "A").await;
    assert_ne!(a["actor_id"], b["actor_id"]);
    assert_ne!(a["actor_id"], c["actor_id"]);
    let left = get(&app, "/api/session", &mina).await;
    let right = get(&app, "/api/session", &jun).await;
    assert_ne!(left["identity_id"], right["identity_id"]);
    assert_eq!(left["workspaces"], json!([a, b]));
    assert_eq!(right["workspaces"], json!([c]));

    for (workspace, owner, other) in [(&a, &mina, &jun), (&b, &mina, &jun), (&c, &jun, &mina)] {
        let path = location(workspace);
        assert_eq!(get(&app, &path, owner).await, *workspace);
        let missing = format!("/api/workspaces/{}", Uuid::new_v4());
        let expected = send(&app, request(&missing, other, None), 404).await;
        let mut spoofed = request(&path, other, None);
        spoofed.headers_mut().insert(
            "x-actor-id",
            workspace["actor_id"].as_str().unwrap().parse().unwrap(),
        );
        let actual = send(&app, spoofed, 404).await;
        assert_eq!(actual, expected);
    }

    let db = open_database(root.path().join("data/app.db"))
        .await
        .unwrap();
    let actors: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, kind, name_key FROM actor WHERE workspace_id = ? ORDER BY kind")
            .bind(a["id"].as_str().unwrap())
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(actors.len(), 2);
    assert_eq!(actors[0].0, a["actor_id"]);
    assert_eq!(actors[0].1, "human");
    assert_eq!(actors[0].2, "mina strasse 한");
    assert_eq!(actors[1].1, "system");
    Uuid::parse_str(&actors[1].0).unwrap();
}

#[tokio::test]
async fn no_workspace_access_without_credentials_and_no_forged_writes() {
    let root = tempdir().unwrap();
    let app = app(root.path()).await;
    let cookie = register(&app, "mina", "Mina").await;
    let user = get(&app, "/api/session", &cookie).await;
    let expected = user["identity_id"].as_str().unwrap();
    let create = |cookie| workspace_request(cookie, expected, json!({"name":"Studio"}));
    for path in ["/api/session", "/api/workspaces/unknown", "/api/unknown"] {
        let mut unauthenticated = request(path, "", None);
        unauthenticated
            .headers_mut()
            .insert("x-identity-id", "mina".parse().unwrap());
        send(&app, unauthenticated, 401).await;
    }
    send(&app, create(""), 401).await;
    send(&app, create("pyratite_session=forged"), 401).await;
    let mut selector = create(&cookie);
    selector.headers_mut().insert(
        "x-pyratite-account",
        Uuid::new_v4().to_string().parse().unwrap(),
    );
    send(&app, selector, 401).await;

    for values in [&[][..], &["0"], &["1", "0"]] {
        let mut req = create(&cookie);
        req.headers_mut().remove(CSRF);
        for value in values {
            req.headers_mut().append(CSRF, value.parse().unwrap());
        }
        send(&app, req, 401).await;
    }
    let mut text = create(&cookie);
    text.headers_mut()
        .insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
    send(&app, text, 415).await;
    for field in [
        "actor_id",
        "identity_id",
        "owner_identity_id",
        "system_actor_id",
        "workspace_id",
        "kind",
    ] {
        let body = json!({"name":"Studio", (field):Uuid::new_v4().to_string()});
        send(&app, workspace_request(&cookie, expected, body), 422).await;
    }
    for name in ["\u{3000}", "inline\ncontrol", &"가".repeat(121)] {
        let body = json!({"name":name});
        send(&app, workspace_request(&cookie, expected, body), 422).await;
    }
    assert_eq!(
        get(&app, "/api/session", &cookie).await["workspaces"],
        json!([])
    );
}

#[tokio::test]
async fn a_workspace_form_cannot_be_submitted_after_an_account_switch() {
    let root = tempdir().unwrap();
    let app = app(root.path()).await;
    let mina = register(&app, "mina", "Mina").await;
    let form = get(&app, "/api/session", &mina).await;
    let old = form["identity_id"].as_str().unwrap();
    let jun = register(&app, "jun", "Jun").await;
    let active = get(&app, "/api/session", &jun).await;
    let current = active["identity_id"].as_str().unwrap();
    assert_ne!(old, current);

    let body = json!({"name":"Studio"});
    let mut no_csrf = workspace_request(&jun, old, body.clone());
    no_csrf.headers_mut().remove(CSRF);
    send(&app, no_csrf, 401).await;
    send(&app, workspace_request("", old, body.clone()), 401).await;
    send(
        &app,
        request("/api/workspaces", &jun, Some(body.clone())),
        412,
    )
    .await;
    for invalid in [old, "", "not-a-uuid", &format!("{current}, {current}")] {
        send(&app, workspace_request(&jun, invalid, body.clone()), 412).await;
    }
    for duplicate in [old, current] {
        let mut req = workspace_request(&jun, current, body.clone());
        req.headers_mut()
            .append(EXPECTED, duplicate.parse().unwrap());
        send(&app, req, 412).await;
    }
    let pool = open_database(root.path().join("data/app.db"))
        .await
        .unwrap();
    assert_no_writes(&pool).await;

    send(&app, workspace_request(&jun, current, body), 201).await;
    assert_eq!(get(&app, "/api/session", &mina).await, form);
    assert_eq!(
        get(&app, "/api/session", &jun).await["workspaces"][0]["name"],
        "Studio"
    );
}

#[tokio::test]
async fn a_failed_actor_insert_rolls_back_the_entire_workspace() {
    let root = tempdir().unwrap();
    let app = app(root.path()).await;
    let cookie = register(&app, "mina", "Mina").await;
    let pool = open_database(root.path().join("data/app.db"))
        .await
        .unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_actor BEFORE INSERT ON actor WHEN NEW.kind = 'system'
         BEGIN SELECT RAISE(ABORT, 'internal database details'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    let user = get(&app, "/api/session", &cookie).await;
    let req = workspace_request(
        &cookie,
        user["identity_id"].as_str().unwrap(),
        json!({"name": "Studio"}),
    );
    let (_, body) = send(&app, req, 500).await;
    assert!(body.is_empty());
    assert_no_writes(&pool).await;
}

async fn assert_no_writes(pool: &sqlx::SqlitePool) {
    for table in ["workspace", "actor"] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[tokio::test]
async fn static_shell_and_authentication_share_only_the_configured_origin() {
    let root = tempdir().unwrap();
    let app = app(root.path()).await;
    let (_, index) = send(&app, request("/", "", None), 200).await;
    assert_eq!(index, "<title>Akaito</title>");
    let (_, js) = send(&app, request("/assets/main.js", "", None), 200).await;
    assert_eq!(js, "test()");
    for path in [
        "/data/auth.db",
        "/app.db",
        "/assets/%2e%2e%2foutside.txt",
        "/assets/%2e%2e/outside.txt",
    ] {
        send(&app, request(path, "", None), 404).await;
    }
    let cookie = register(&app, "mina", "Mina").await;
    for path in ["/auth/v1/login", "/api/session", "/"] {
        for (key, value) in [
            (header::ORIGIN, "null"),
            (header::ORIGIN, "https://untrusted.example"),
            (header::HOST, "other.localhost:3210"),
        ] {
            let mut req = request(path, &cookie, None);
            req.headers_mut().insert(key, value.parse().unwrap());
            let (headers, _) = send(&app, req, 403).await;
            assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
        }
    }
    let mut write = request("/api/workspaces", &cookie, Some(json!({"name":"bad"})));
    write
        .headers_mut()
        .append(header::ORIGIN, "https://untrusted.example".parse().unwrap());
    send(&app, write, 403).await;
    assert_eq!(
        get(&app, "/api/session", &cookie).await["workspaces"],
        json!([])
    );
}

#[tokio::test]
async fn embedded_rate_limit_uses_the_peer_even_with_forged_forwarding_headers() {
    let root = tempdir().unwrap();
    let app = app(root.path()).await;
    let flow = get(&app, "/auth/v1/login", "").await;
    let path = format!(
        "/auth/v1/flows/{}/identify",
        flow["flow_id"].as_str().unwrap()
    );
    let identify = || {
        request(
            &path,
            "",
            Some(json!({
                "identifier":"test-user", "csrf_token":flow["csrf_token"]
            })),
        )
    };
    let mut invalid = identify();
    invalid
        .headers_mut()
        .insert("x-pyratite-client-ip", "192.0.2.1".parse().unwrap());
    send(&app, invalid, 401).await;
    // Allow for one fixed-window boundary during the test.
    for n in 1..=41 {
        let mut req = identify();
        req.headers_mut()
            .insert("x-forwarded-for", format!("192.0.2.{n}").parse().unwrap());
        let response = app.clone().oneshot(req).await.unwrap();
        if response.status() == 429 {
            assert!(n > 20);
            let body = to_bytes(response.into_body(), 4096).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap()["error"],
                "rate_limited"
            );
            let mut other = identify();
            let peer: SocketAddr = "127.0.0.2:54321".parse().unwrap();
            other.extensions_mut().insert(ConnectInfo(peer));
            send(&app, other, 200).await;
            return;
        }
        assert_eq!(response.status(), 200);
    }
    panic!("Pyratite did not rate-limit repeated attempts");
}

#[test]
fn command_line_rejects_missing_or_short_peppers_without_disclosing_them() {
    for secret in [None, Some("private-weak-test-value")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_akaito-server"));
        command.env_clear();
        if let Some(secret) = secret {
            command.env("AKAITO_PEPPER", secret);
        }
        let result = command.output().unwrap();
        assert!(!result.status.success());
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(stderr.contains("AKAITO_PEPPER"));
        assert!(stderr.contains("비밀"));
        assert!(!stderr.contains("private-weak-test-value"));
        assert!(result.stdout.is_empty());
    }
}

#[tokio::test]
async fn data_must_stay_outside_the_public_web_build() {
    let root = tempdir().unwrap();
    let web = web_build(root.path());
    for data in [web.clone(), web.join("assets/private")] {
        assert!(start(&data, &web).await.is_err());
        assert!(!data.join("auth.db").exists());
        assert!(!data.join("app.db").exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn the_web_build_rejects_symlinked_files_and_directories() {
    use std::os::unix::fs::symlink;

    for path in [
        ".",
        "index.html",
        "assets",
        "assets/directory",
        "assets/nested/file.txt",
    ] {
        let root = tempdir().unwrap();
        let web = web_build(root.path());
        let data = root.path().join("data");
        let harmless = root.path().join("outside");
        fs::create_dir(&harmless).unwrap();
        fs::write(harmless.join("private.txt"), "fixture").unwrap();
        let link = web.join(path);
        if path == "." {
            let alias = root.path().join("alias");
            symlink(&web, &alias).unwrap();
            assert!(start(&data, &alias).await.is_err());
            continue;
        }
        if link.exists() {
            fs::rename(&link, root.path().join("original")).unwrap();
        }
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        if link.extension().is_some() {
            symlink(harmless.join("private.txt"), &link).unwrap();
        } else {
            symlink(&harmless, &link).unwrap();
        }
        assert!(start(&data, &web).await.is_err(), "{path}");
        assert!(!data.exists());
    }
}

#[test]
fn malformed_master_secret_stops_startup_without_disclosure() {
    let result = Command::new(env!("CARGO_BIN_EXE_akaito-server"))
        .env_clear()
        .env("AKAITO_BIND", "127.0.0.1:0")
        .env("AKAITO_SECRET_KEY", "private-test-value")
        .output()
        .unwrap();
    assert!(!result.status.success());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains("AKAITO_SECRET_KEY"));
    assert!(!error.contains("private-test-value"));
    assert!(result.stdout.is_empty());
}
