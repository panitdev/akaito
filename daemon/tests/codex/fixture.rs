//! Mock Codex only. A local relay connected to the adapter's two real
//! pipes lets tests script and inspect both sides without another language,
//! credential, installed CLI or network connection.
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    time::Duration,
};

use akaito_daemon::runtime::{Adapter, Context, Error, codex::Codex, mcp};
use akaito_protocol::{
    Checkout, IssueContext, MAX_FRAME_BYTES, Role, Runtime, RuntimeEvent, Start,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::mpsc,
    time::timeout,
};
use uuid::Uuid;

pub const THREAD: &str = "01922222-1111-7111-8111-111111111111";
pub const TURN: &str = "01933333-2222-7222-8222-222222222222";
pub const LOST: Error = Error::Disconnected {
    proven_stopped: false,
};

pub async fn within<T>(future: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(7), future)
        .await
        .expect("mock peer timed out")
}

pub fn policy() -> Value {
    json!({"type":"workspaceWrite","writableRoots":[],"networkAccess":false,
        "excludeTmpdirEnvVar":true,"excludeSlashTmp":true})
}

pub fn scoped(method: &str, mut data: Value) -> Value {
    data["threadId"] = THREAD.into();
    data["turnId"] = TURN.into();
    json!({"method":method,"params":data})
}

pub fn finish(status: &str) -> Value {
    json!({"method":"turn/completed","params":{"threadId":THREAD,
        "turn":{"id":TURN,"status":status,"items":[]}}})
}

pub struct Fixture {
    pub context: Context,
    pub adapter: Codex,
    pub events: mpsc::Receiver<RuntimeEvent>,
    pub dir: TempDir,
    pub listener: UnixListener,
}

pub struct Setup {
    pub names: Value,
    pub thread: Value,
    pub inventory: Value,
}

pub struct Peer(pub BufReader<UnixStream>);

impl Fixture {
    pub fn new(role: Role, used: bool) -> Self {
        let worker = role == Role::Worker;
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().canonicalize().unwrap();
        fs::set_permissions(&cwd, fs::Permissions::from_mode(0o700)).unwrap();
        let listener = UnixListener::bind(cwd.join("mock")).unwrap();
        fs::set_permissions(cwd.join("mock"), fs::Permissions::from_mode(0o600)).unwrap();
        let relay = env!("CARGO_BIN_EXE_akaito");
        symlink(relay, cwd.join("relay")).unwrap();
        let executable = cwd.join("mock codex");
        // The fixed zeroes authenticate only this local test pipe. The
        // genuine run-scoped random capability must arrive in JSON, never
        // via app-server argv, process environment or user/model input.
        fs::write(&executable,r#"#!/bin/sh
set -eu
test "$*" = 'app-server --stdio --disable apps --disable plugins --disable hooks --disable multi_agent'
test -n "$HOME" && test -n "$PATH"
test -z "${AKAITO_MCP_SECRET+x}${AKAITO_MCP_SOCKET+x}${AKAITO_SERVER+x}${AKAITO_CODEX_BIN+x}"
test -z "${CARGO_HOME+x}${GIT_CONFIG_NOSYSTEM+x}${OPENAI_API_KEY+x}${RUSTUP_HOME+x}"
echo "$$" > pid
echo 'private diagnostic' >&2
export AKAITO_MCP_SOCKET="$PWD/mock"
export AKAITO_MCP_SECRET=0000000000000000000000000000000000000000000000000000000000000000
exec ./relay mcp
"#).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let start = Start {
            command_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            repository_id: Uuid::new_v4(),
            session_id: Uuid::new_v4(),
            department_id: Uuid::new_v4(),
            department_name: "Research".into(),
            actor_id: Uuid::new_v4(),
            actor_name: "윤".into(),
            runtime: Runtime::Codex,
            role,
            issue: worker.then(|| IssueContext {
                id: Uuid::new_v4(),
                worktree_id: Uuid::new_v4(),
                number: 1,
                title: "Sample".into(),
                body: "Original context".into(),
            }),
            origin_message_id: None,
            prompt: "Initial task".into(),
            recent: Vec::new(),
            last_result: Some("prior result".into()),
        };
        let checkout = worker.then(|| Checkout {
            base_revision: "a".repeat(40),
            branch: "akaito/1".into(),
        });
        let (context, events) = Context::new(
            start,
            cwd.clone(),
            checkout,
            used,
            relay.into(),
            mcp::socket_path(&cwd).unwrap(),
        )
        .unwrap();
        Self {
            context,
            events,
            adapter: Codex::new(executable),
            dir,
            listener,
        }
    }

    pub fn setup(&self) -> Setup {
        let context = &self.context;
        let tools = match context.start().role {
            Role::Worker => vec!["read_issue", "comment", "ask_coordinator", "request_review"],
            Role::Coordinator => vec![
                "list_issues",
                "read_issue",
                "create_issue",
                "start_issue",
                "message_worker",
                "comment",
                "set_status",
                "stop_run",
            ],
        }
        .into_iter()
        .map(|name| (name.into(), json!({"name":name,"inputSchema":{}})))
        .collect::<serde_json::Map<_, _>>();
        Setup {
            names: json!({"id":2,"result":{"data":[{"name":"other"}],"nextCursor":null}}),
            thread: json!({"id":3,"result":{
                "cwd":context.cwd(),"thread":{"id":THREAD,"cwd":context.cwd(),
                    "ephemeral":false,"status":{"type":"idle"},"turns":[]},
                "approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":policy(),
            }}),
            inventory: json!({"id":4,"result":{"data":[
                {"name":"other","runtimeStatus":"disabled","tools":{}},
                {"name":"akaito","runtimeStatus":"connected","tools":tools}
            ],"nextCursor":null}}),
        }
    }

    pub async fn accept(listener: &UnixListener) -> Peer {
        let (stream, _) = within(listener.accept()).await.unwrap();
        let mut peer = Peer(BufReader::new(stream));
        let mut nonce = [0; 64];
        within(peer.0.read_exact(&mut nonce)).await.unwrap();
        assert!(nonce == [b'0'; 64]);
        peer.raw(&[1]).await;
        peer
    }

    pub async fn opening(
        &mut self,
        resume: Option<&str>,
        setup: Setup,
    ) -> (Result<bool, Error>, Peer) {
        self.adapter.initialize().await.unwrap();
        within(async {
            tokio::join!(
                self.adapter
                    .open(self.context.clone(), resume.map(str::to_owned)),
                async {
                    let mut peer = Self::accept(&self.listener).await;
                    peer.setup(&self.context, resume, setup).await;
                    peer
                }
            )
        })
        .await
    }

    pub async fn open(&mut self, resume: Option<&str>) -> Peer {
        let (opened, peer) = self.opening(resume, self.setup()).await;
        assert_eq!(opened, Ok(resume.is_some()));
        peer
    }

    pub async fn event(&mut self) -> RuntimeEvent {
        within(self.events.recv())
            .await
            .expect("missing runtime event")
    }

    pub async fn start(&mut self, peer: &mut Peer, resumed: bool) {
        let text = self.context.initial_prompt(resumed).unwrap();
        let (started, ()) = tokio::join!(
            self.adapter.prompt(&text, &[]),
            peer.start(&self.context, &text, 5, TURN)
        );
        started.unwrap();
        assert!(
            self.event().await
                == self
                    .context
                    .turn_started(resumed, Some(THREAD.into()), true)
        );
    }

    pub async fn running() -> (Self, Peer) {
        let mut fixture = Self::new(Role::Worker, false);
        let mut peer = fixture.open(None).await;
        fixture.start(&mut peer, false).await;
        (fixture, peer)
    }
}

impl Peer {
    pub async fn raw(&mut self, data: &[u8]) {
        within(self.0.get_mut().write_all(data)).await.unwrap();
    }

    pub async fn send(&mut self, frame: Value) {
        let mut data = serde_json::to_vec(&frame).unwrap();
        data.push(b'\n');
        self.raw(&data).await;
    }

    async fn read(&mut self) -> Option<Value> {
        let mut data = Vec::new();
        let n = within(
            (&mut self.0)
                .take(MAX_FRAME_BYTES as u64 + 1)
                .read_until(b'\n', &mut data),
        )
        .await
        .unwrap();
        if n == 0 {
            return None;
        }
        assert_eq!(data.last(), Some(&b'\n'));
        Some(serde_json::from_slice(&data).unwrap())
    }

    pub async fn next(&mut self) -> Value {
        self.read().await.expect("missing app-server request")
    }

    pub async fn eof(&mut self) {
        // SIGKILL with data still in the peer's receive buffer may reset
        // the socket instead of producing EOF. Neither permits more bytes.
        match within(self.0.read(&mut [0])).await {
            Ok(0) => {}
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
            _ => panic!("expected closed transport"),
        }
    }

    async fn setup(&mut self, context: &Context, resume: Option<&str>, setup: Setup) {
        let init = self.next().await;
        assert!(
            init["id"] == 1
                && init["method"] == "initialize"
                && init["params"]["capabilities"]["experimentalApi"] == false
        );
        self.send(json!({"id":1,"result":{"userAgent":"mock/0.180.0","platformFamily":"unix"}}))
            .await;
        assert!(self.next().await == json!({"method":"initialized"}));
        assert!(
            self.next().await
                == json!({"id":2,"method":"mcpServerStatus/list",
            "params":{"limit":65,"connectorId":"akaito-none","detail":"toolsAndAuthOnly"}})
        );
        self.send(setup.names).await;
        let Some(thread) = self.read().await else {
            return;
        };
        let mut params = json!({
            "cwd":context.cwd(),"sandbox":"workspace-write","approvalPolicy":"on-request","approvalsReviewer":"user",
            "config":{"web_search":"disabled",
                "sandbox_workspace_write":{"writable_roots":[],"network_access":false,
                    "exclude_tmpdir_env_var":true,"exclude_slash_tmp":true},
                "mcp_servers":{"other":{"enabled":false},"akaito":{
                    "command":context.mcp().executable,"args":["mcp"],"required":true,"env":{
                        "AKAITO_MCP_SOCKET":context.mcp().socket,"AKAITO_MCP_SECRET":mcp::secret_hex(context.mcp())
                    }
                }}
            }
        });
        let method = if let Some(id) = resume {
            params["threadId"] = id.into();
            params["excludeTurns"] = true.into();
            "thread/resume"
        } else {
            "thread/start"
        };
        assert!(thread == json!({"id":3,"method":method,"params":params}));
        self.send(setup.thread).await;
        let Some(status) = self.read().await else {
            return;
        };
        assert!(
            status
                == json!({"id":4,"method":"mcpServerStatus/list","params":{"threadId":THREAD,"limit":66}})
        );
        if resume.is_some() {
            self.send(json!({"method":"thread/tokenUsage/updated","params":{
                "threadId":THREAD,"turnId":"previous","tokenUsage":{
                    "total":{"inputTokens":301,"outputTokens":51}
                }
            }}))
            .await;
        }
        self.send(setup.inventory).await;
    }

    pub async fn start(&mut self, context: &Context, text: &str, id: i64, turn: &str) {
        let request = self.next().await;
        assert!(
            request
                == json!({"id":id,"method":"turn/start","params":{
                    "threadId":THREAD,"approvalPolicy":"on-request","approvalsReviewer":"user",
                    "cwd":context.cwd(),"sandboxPolicy":policy(),
                    "input":[{"type":"text","text":text}]
                }})
        );
        let turn = json!({"id":turn,"status":"inProgress","items":[]});
        self.send(json!({"method":"turn/started","params":{"threadId":THREAD,"turn":turn}}))
            .await;
        self.send(json!({"id":id,"result":{"turn":turn}})).await;
    }
}
