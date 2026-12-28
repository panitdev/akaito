#[path = "daemon_link/frames.rs"]
mod frames;
#[path = "daemon_link/full.rs"]
mod full;
#[path = "daemon_link/owner.rs"]
mod owner;
#[path = "daemon_link/owners.rs"]
mod owners;
#[path = "daemon_link/reconnect.rs"]
mod reconnect;
#[path = "daemon_link/relay.rs"]
mod relay;
#[path = "daemon_link/runs.rs"]
mod runs;
pub mod support;

use std::{fs, net::SocketAddr, time::Duration};

use akaito_protocol::{Client, ErrorCode as Code, Job, LINK_PATH, Runtime, Secret, Server};
use akaito_server::{open_database, router};
use futures_util::{SinkExt, StreamExt};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use support::TestWorkspace;
use tempfile::{TempDir, tempdir};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};
use uuid::Uuid;

type Socket = WebSocketStream<TcpStream>;

struct Instance {
    addr: SocketAddr,
    http: axum::Router,
    pool: SqlitePool,
    server: JoinHandle<()>,
    _root: TempDir,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Instance {
    async fn start() -> Self {
        let root = tempdir().unwrap();
        let data = root.path().join("data");
        let web = root.path().join("web");
        fs::create_dir_all(web.join("assets")).unwrap();
        fs::write(web.join("index.html"), "test").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(
            addr,
            &format!("http://{addr}"),
            &data,
            &web,
            akaito_server::AuthConfig::Embedded("test-only-key-for-daemon-link-server".into()),
        )
        .await
        .unwrap();
        let pool = open_database(data.join("app.db")).await.unwrap();
        let http = app.clone();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        Self {
            addr,
            http,
            pool,
            server,
            _root: root,
        }
    }

    async fn connect(&self) -> Socket {
        let url = format!("ws://{}{LINK_PATH}", self.addr);
        let tcp = TcpStream::connect(self.addr).await.unwrap();
        let (socket, response) = client_async(url, tcp).await.unwrap();
        assert_eq!(response.headers()["cache-control"], "no-store");
        socket
    }

    async fn pair(&self, code: &str) -> Machine {
        let ws = TestWorkspace::create(&self.pool, IdentityId::new()).await;
        sqlx::query(
            "INSERT INTO pairing_code (workspace_id, code_hash, created_by, created_at, expires_at)
             VALUES (?, ?, ?, 1, ?)",
        )
        .bind(ws.workspace_id.to_string())
        .bind(Sha256::digest(code.as_bytes()).as_slice())
        .bind(ws.actor_id.to_string())
        .bind(i64::MAX)
        .execute(&self.pool)
        .await
        .unwrap();
        let mut socket = self.connect().await;
        let Server::Paired {
            workspace_id,
            daemon_id,
            token,
        } = request(&mut socket, pair(code)).await
        else {
            panic!("expected pairing response");
        };
        assert_eq!(workspace_id, ws.workspace_id);
        closed(&mut socket).await;
        Machine {
            ws,
            token,
            daemon_id,
        }
    }

    async fn login(&self, machine: &Machine) -> Socket {
        let mut socket = self.connect().await;
        let reply = request(&mut socket, login(&machine.token)).await;
        assert!(
            reply
                == Server::Welcome {
                    workspace_id: machine.ws.workspace_id,
                    daemon_id: machine.daemon_id,
                }
        );
        socket
    }

    async fn ready(&self, machine: &Machine) -> Socket {
        let mut socket = self.login(machine).await;
        assert!(matches!(
            request(&mut socket, sync(None)).await,
            Server::Synced { next: None, .. }
        ));
        socket
    }
}

struct Machine {
    ws: TestWorkspace,
    token: Secret,
    daemon_id: Uuid,
}

fn login(token: &Secret) -> Client {
    Client::Login {
        token: token.clone(),
        runtimes: vec![Runtime::Fake],
    }
}

fn pair(code: &str) -> Client {
    Client::Pair {
        code: code.into(),
        name: "개발 기기".into(),
    }
}

fn sync(after: Option<Uuid>) -> Client {
    Client::Sync {
        local: vec![],
        after,
    }
}

fn register(id: Uuid) -> Client {
    Client::Register {
        repository_id: id,
        name: "project".into(),
        default_branch: Some("main".into()),
    }
}

fn poll() -> Client {
    Client::Poll {
        can_start: true,
        can_steer: vec![],
    }
}

async fn read(socket: &mut Socket) -> Server {
    let Some(Ok(Message::Text(text))) = timeout(Duration::from_secs(5), socket.next())
        .await
        .unwrap()
    else {
        panic!("expected one text reply")
    };
    Server::decode(&text).unwrap()
}

async fn request(socket: &mut Socket, request: Client) -> Server {
    socket
        .send(Message::text(request.encode().unwrap()))
        .await
        .unwrap();
    read(socket).await
}

async fn denied(socket: &mut Socket, message: Client, code: Code) {
    assert!(request(socket, message).await == Server::Error { code });
}

async fn closed(socket: &mut Socket) {
    assert!(matches!(
        timeout(Duration::from_secs(5), socket.next())
            .await
            .unwrap(),
        Some(Ok(Message::Close(_))) | None | Some(Err(_))
    ));
}

#[tokio::test]
async fn pairing_is_single_use_and_operations_require_login_then_sync() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    for untrusted in [
        pair("AAAA-BBBB"),
        login(&Secret([0; 32])),
        poll(),
        sync(None),
    ] {
        let mut socket = app.connect().await;
        denied(&mut socket, untrusted, Code::Unauthorized).await;
        closed(&mut socket).await;
    }
    for early in [poll(), register(Uuid::new_v4()), sync(Some(Uuid::new_v4()))] {
        let mut socket = app.login(&machine).await;
        denied(&mut socket, early, Code::InvalidInput).await;
        closed(&mut socket).await;
    }
    for repeated in [login(&machine.token), pair("AAAA-BBBB")] {
        let mut socket = app.ready(&machine).await;
        denied(&mut socket, repeated, Code::InvalidInput).await;
        closed(&mut socket).await;
    }
    let online: bool =
        sqlx::query_scalar("SELECT connection_id IS NOT NULL FROM daemon WHERE id = ?")
            .bind(machine.daemon_id.to_string())
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert!(!online);
}

#[tokio::test]
async fn old_links_cannot_register_or_clear_presence_and_revocation_blocks_reconnect() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut old = app.ready(&machine).await;
    let mut live = app.ready(&machine).await;
    let repo = Uuid::new_v4();
    let id = machine.daemon_id.to_string();
    denied(&mut old, register(repo), Code::Revoked).await;
    closed(&mut old).await;
    let stale: i64 = sqlx::query_scalar("SELECT count(*) FROM repository WHERE id = ?")
        .bind(repo.to_string())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stale, 0);

    sqlx::query("UPDATE daemon SET last_seen_at = 1 WHERE id = ?")
        .bind(&id)
        .execute(&app.pool)
        .await
        .unwrap();
    assert!(request(&mut live, poll()).await == Server::Work { job: Job::Idle {} });
    let online: bool = sqlx::query_scalar(
        "SELECT last_seen_at > 1 AND connection_id IS NOT NULL FROM daemon WHERE id = ?",
    )
    .bind(&id)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert!(online);
    assert!(matches!(
        request(&mut live, register(repo)).await,
        Server::Ack {}
    ));

    sqlx::query("UPDATE daemon SET credential_hash = NULL, connection_id = NULL, revoked_at = 2 WHERE id = ?")
        .bind(&id).execute(&app.pool).await.unwrap();
    denied(&mut live, poll(), Code::Revoked).await;
    closed(&mut live).await;
    let mut socket = app.connect().await;
    denied(&mut socket, login(&machine.token), Code::Unauthorized).await;
    closed(&mut socket).await;
}

#[tokio::test]
async fn database_failures_return_only_the_stable_protocol_error() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut socket = app.ready(&machine).await;
    sqlx::query(
        "CREATE TRIGGER refuse BEFORE INSERT ON repository
         BEGIN SELECT RAISE(ABORT, 'private database details'); END",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    denied(&mut socket, register(Uuid::new_v4()), Code::Internal).await;
}

#[tokio::test]
async fn failed_presence_after_commit_drops_the_reply_and_preserves_safe_replay() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut socket = app.ready(&machine).await;
    sqlx::query(
        "CREATE TRIGGER fail_heartbeat BEFORE UPDATE OF last_seen_at ON daemon
         WHEN NEW.connection_id = OLD.connection_id
         BEGIN SELECT RAISE(ABORT, 'heartbeat failure'); END",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let repo = Uuid::new_v4();
    socket
        .send(Message::text(register(repo).encode().unwrap()))
        .await
        .unwrap();
    closed(&mut socket).await;
    let stored: String = sqlx::query_scalar("SELECT daemon_id FROM repository WHERE id = ?")
        .bind(repo.to_string())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stored, machine.daemon_id.to_string());
    sqlx::query("DROP TRIGGER fail_heartbeat")
        .execute(&app.pool)
        .await
        .unwrap();
    let mut retry = app.ready(&machine).await;
    assert!(request(&mut retry, register(repo)).await == Server::Ack {});
}

#[tokio::test]
async fn generation_change_at_registration_commit_withholds_ack_and_preserves_the_successor() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut socket = app.ready(&machine).await;
    let successor = Uuid::new_v4().to_string();
    sqlx::query(&format!(
        "CREATE TRIGGER replace_link AFTER INSERT ON repository
         BEGIN
           UPDATE daemon SET connection_id = '{successor}', last_seen_at = 1
           WHERE workspace_id = NEW.workspace_id AND id = NEW.daemon_id;
         END"
    ))
    .execute(&app.pool)
    .await
    .unwrap();
    let repo = Uuid::new_v4();
    denied(&mut socket, register(repo), Code::Revoked).await;
    closed(&mut socket).await;
    let live: (String, i64) = sqlx::query_as(
        "SELECT d.connection_id, d.last_seen_at FROM daemon d JOIN repository r
         ON d.workspace_id = r.workspace_id AND d.id = r.daemon_id
         WHERE d.id = ? AND r.id = ?",
    )
    .bind(machine.daemon_id.to_string())
    .bind(repo.to_string())
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(live, (successor, 1));
}

#[tokio::test]
async fn overlapping_startup_cannot_reset_a_live_machine() {
    let app = Instance::start().await;
    let machine = app.pair("AAAA-BBBB").await;
    let mut live = app.ready(&machine).await;
    let root = app._root.path();
    for bind in [app.addr, "127.0.0.1:0".parse().unwrap()] {
        let mut second = tokio::process::Command::new(env!("CARGO_BIN_EXE_akaito-server"))
            .env_clear()
            .env("AKAITO_BIND", bind.to_string())
            .env("AKAITO_ORIGIN", format!("http://{}", app.addr))
            .env("AKAITO_DATA_DIR", root.join("data"))
            .env("AKAITO_WEB_DIR", root.join("web"))
            .env("AKAITO_PEPPER", "test-only-key-for-daemon-link-server")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let exit = timeout(Duration::from_secs(5), second.wait())
            .await
            .expect("second server started")
            .unwrap();
        assert!(!exit.success());
        assert!(
            request(&mut live, poll()).await == Server::Work { job: Job::Idle {} },
            "second startup invalidated live daemon"
        );
    }
}
