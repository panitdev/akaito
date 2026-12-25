//! Browser requests to the same application that handles the loopback link.
use super::Instance;
use axum::{
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, HeaderValue, Request, header},
};
use cookie::Cookie;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

#[derive(Clone)]
pub(super) struct Owner<'a> {
    app: &'a Instance,
    session: HeaderMap,
    pub workspace: Uuid,
    pub actor: Uuid,
}

impl Instance {
    fn browser(&self, path: &str, body: Option<Value>) -> Request<Body> {
        let req = Request::builder()
            .uri(path)
            .extension(ConnectInfo(self.addr))
            .header(header::HOST, self.addr.to_string())
            .header(header::ACCEPT, "application/json");
        match body {
            Some(body) => req
                .method("POST")
                .header(header::ORIGIN, format!("http://{}", self.addr))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-pyratite-csrf", "1")
                .body(Body::from(body.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap()
    }

    pub(super) async fn send(&self, request: Request<Body>) -> (u16, HeaderMap, Value) {
        let response = self.http.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        assert_eq!(parts.headers[header::CACHE_CONTROL], "no-store");
        let body = to_bytes(body, 64 * 1024).await.unwrap();
        (
            parts.status.as_u16(),
            parts.headers,
            serde_json::from_slice(&body).unwrap(),
        )
    }

    pub(super) async fn expect(&self, req: Request<Body>, expected: u16) -> Value {
        let endpoint = req.uri().path().rsplit('/').next().unwrap().to_owned();
        let (status, _, body) = self.send(req).await;
        assert_eq!(status, expected, "{endpoint}");
        body
    }

    pub(super) async fn not_found(&self, req: Request<Body>) {
        assert!(self.expect(req, 404).await == json!({"code":"not_found"}));
    }
}

impl<'a> Owner<'a> {
    pub async fn new(app: &'a Instance, name: &str) -> Self {
        let flow = app.expect(app.browser("/auth/v1/login", None), 200).await;
        let path = format!("/auth/v1/flows/{}", flow["flow_id"].as_str().unwrap());
        let csrf = &flow["csrf_token"];
        let identify = json!({"identifier":name, "csrf_token":csrf});
        app.expect(
            app.browser(&format!("{path}/identify"), Some(identify)),
            200,
        )
        .await;
        let register = json!({"display_name":name, "csrf_token":csrf, "password":"only-for-test-registration"});
        let (status, headers, _) = app
            .send(app.browser(&format!("{path}/register"), Some(register)))
            .await;
        assert_eq!(status, 201);
        let session = Cookie::parse(headers[header::SET_COOKIE].to_str().unwrap()).unwrap();
        assert_eq!(session.name(), "pyratite_session");
        let mut cookie: HeaderValue = format!("{}={}", session.name(), session.value())
            .parse()
            .unwrap();
        cookie.set_sensitive(true);
        let mut session = HeaderMap::new();
        session.insert(header::COOKIE, cookie);

        let mut req = app.browser("/api/session", None);
        req.headers_mut().extend(session.clone());
        let user = app.expect(req, 200).await;
        let identity = user["identity_id"].as_str().unwrap();
        session.insert("x-akaito-expected-identity", identity.parse().unwrap());
        let mut req = app.browser("/api/workspaces", Some(json!({"name":"Studio"})));
        req.headers_mut().extend(session.clone());
        let workspace = app.expect(req, 201).await;
        Self {
            app,
            session,
            workspace: workspace["id"].as_str().unwrap().parse().unwrap(),
            actor: workspace["actor_id"].as_str().unwrap().parse().unwrap(),
        }
    }

    pub fn request(&self, path: &str, body: Option<Value>) -> Request<Body> {
        let path = format!("/api/workspaces/{}/{path}", self.workspace);
        let mut req = self.app.browser(&path, body);
        req.headers_mut().extend(self.session.clone());
        req
    }

    pub fn action(&self, key: Uuid, body: &Value) -> Request<Body> {
        let mut req = self.request("actions", Some(body.clone()));
        req.headers_mut()
            .insert("idempotency-key", key.to_string().parse().unwrap());
        req
    }

    pub async fn get(&self, path: &str) -> Value {
        self.app.expect(self.request(path, None), 200).await
    }
}
