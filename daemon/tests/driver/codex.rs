//! Exercise the CLI and both sides of the real stdio relay with local peers.
//! No installed Codex, login, model, or user configuration is used.
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Stdio,
};

use akaito_daemon::runtime::mcp::{SECRET_ENV, SOCKET_ENV};
use akaito_protocol::{IssueContext, Role, Runtime, Start};
use serde_json::Value;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    process::{Child, Command},
};

use super::*;

const DAEMON: &str = env!("CARGO_BIN_EXE_akaito");

async fn unavailable(peer: &mut Peer, start: &Start) {
    peer.launch(start).await;
    assert!(matches!(
        peer.event(start.run_id, 1).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Failed,
            native_stop_reason: Some(reason), ..
        } if reason == "runtime_unavailable"
    ));
}

#[tokio::test]
async fn a_remote_start_cannot_enable_an_external_program() {
    let f = Fixture::new().await;
    let mut start = f.register("project").await;
    let bin = f.store.dir().parent().unwrap().join("mock");
    fs::write(&bin, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    start.runtime = Runtime::Codex;
    start.prompt = format!("AKAITO_CODEX_BIN={}", bin.display());
    let task = f.run(json!({}));
    let mut peer = f.open(&start, None).await;
    unavailable(&mut peer, &start).await;
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    assert!(!f.store.dir().join("worktrees").exists());
}

pub(super) async fn read(reader: &mut (impl AsyncBufRead + Unpin)) -> Value {
    let mut line = String::new();
    assert!(reader.read_line(&mut line).await.unwrap() > 0);
    serde_json::from_str(&line).unwrap()
}

pub(super) async fn send(writer: &mut (impl AsyncWrite + Unpin), message: Value) {
    writer
        .write_all(format!("{message}\n").as_bytes())
        .await
        .unwrap();
}

// Run the real relay with exactly the settings the adapter sent to the peer.
async fn inventory(settings: &Value, role: Role) -> (Child, Value) {
    assert_eq!(settings["command"], DAEMON);
    assert_eq!(settings["args"], json!(["mcp"]));
    let mut child = Command::new(DAEMON)
        .arg("mcp")
        .env_clear()
        .env(SOCKET_ENV, settings["env"][SOCKET_ENV].as_str().unwrap())
        .env(SECRET_ENV, settings["env"][SECRET_ENV].as_str().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdin = child.stdin.as_mut().unwrap();
    let mut stdout = BufReader::new(child.stdout.as_mut().unwrap());
    send(
        stdin,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},
            "clientInfo":{"name":"mock","version":"1"}
        }}),
    )
    .await;
    assert!(read(&mut stdout).await["result"]["capabilities"]["tools"].is_object());
    send(
        stdin,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    send(stdin, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await;
    let listed = read(&mut stdout).await;
    let mut tools = json!({});
    for tool in listed["result"]["tools"].as_array().unwrap() {
        tools[tool["name"].as_str().unwrap()] = tool.clone();
    }
    match role {
        Role::Coordinator => {
            assert_eq!(tools.as_object().unwrap().len(), 8);
            assert_eq!(tools["message_worker"]["name"], "message_worker");
            assert_eq!(tools["list_issues"]["name"], "list_issues");
        }
        Role::Worker => {
            assert_eq!(tools.as_object().unwrap().len(), 4);
            assert_eq!(tools["ask_coordinator"]["name"], "ask_coordinator");
            assert!(tools.get("message_worker").is_none());
            assert_eq!(tools["request_review"]["name"], "request_review");
        }
    }
    (child, tools)
}

pub(super) async fn app_server(
    socket: &UnixListener,
    cwd: &Path,
    thread: Uuid,
    role: Role,
) -> (BufReader<UnixStream>, Child) {
    let mut peer = BufReader::new(socket.accept().await.unwrap().0);
    let mut nonce = [0; 64];
    peer.read_exact(&mut nonce).await.unwrap();
    assert!(nonce == [b'0'; 64]);
    peer.get_mut().write_u8(1).await.unwrap();
    assert_eq!(read(&mut peer).await["method"], "initialize");
    send(
        peer.get_mut(),
        json!({"id":1,"result":{"userAgent":"mock","platformFamily":"unix"}}),
    )
    .await;
    assert_eq!(read(&mut peer).await["method"], "initialized");
    assert_eq!(read(&mut peer).await["method"], "mcpServerStatus/list");
    // Initial discovery can exceed the active operation timeout.
    if role == Role::Coordinator {
        sleep(Duration::from_millis(5200)).await;
    }
    send(peer.get_mut(), json!({"id":2,"result":{"data":[]}})).await;
    let request = read(&mut peer).await;
    assert_eq!(request["method"], "thread/start");
    assert_eq!(request["params"]["cwd"], json!(cwd));
    let (relay, tools) =
        inventory(&request["params"]["config"]["mcp_servers"]["akaito"], role).await;
    send(
        peer.get_mut(),
        json!({"id":3,"result":{
            "cwd":cwd, "thread":{"id":thread,"cwd":cwd,"ephemeral":false,"status":{"type":"idle"}},
            "approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":{
                "type":"workspaceWrite","writableRoots":[],"networkAccess":false,
                "excludeTmpdirEnvVar":true,"excludeSlashTmp":true
            }
        }}),
    )
    .await;
    assert_eq!(read(&mut peer).await["method"], "mcpServerStatus/list");
    send(
        peer.get_mut(),
        json!({"id":4,"result":{"data":[
            {"name":"akaito","runtimeStatus":"connected","tools":tools}
        ]}}),
    )
    .await;
    let start = read(&mut peer).await;
    assert_eq!(start["method"], "turn/start");
    assert_eq!(start["params"]["threadId"], json!(thread));
    send(
        peer.get_mut(),
        json!({"id":5,"result":{"turn":{
            "id":"turn-1","status":"inProgress","items":[]
        }}}),
    )
    .await;
    (peer, relay)
}

pub(super) async fn login(f: &Fixture) -> Peer {
    let mut peer = f.accept_with(vec![Runtime::Fake, Runtime::Codex]).await;
    peer.send(Server::Welcome {
        workspace_id: f.pairing.workspace_id,
        daemon_id: f.pairing.daemon_id,
    })
    .await;
    peer
}

pub(super) async fn start_daemon(f: &Fixture, start: &Start) -> (Child, UnixListener, Peer) {
    let home = f.store.dir().parent().unwrap();
    fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
    let socket = UnixListener::bind(home.join("socket")).unwrap();
    fs::set_permissions(home.join("socket"), fs::Permissions::from_mode(0o600)).unwrap();
    let script = home.join("fake.json");
    fs::write(&script, json!({"coordinator":[[finish()]]}).to_string()).unwrap();
    let bin = home.join("installed codex");
    symlink(DAEMON, home.join("relay")).unwrap();
    symlink("peer", &bin).unwrap();
    fs::write(
        home.join("peer"),
        r#"#!/bin/sh
set -eu
test "$1" = app-server && test "$2" = --stdio
test -z "${AKAITO_CODEX_BIN+x}${AKAITO_DAEMON_DIR+x}${AKAITO_FAKE_SCRIPT+x}"
printf x >> "$HOME/launches"
export AKAITO_MCP_SOCKET="$HOME/socket"
export AKAITO_MCP_SECRET=0000000000000000000000000000000000000000000000000000000000000000
exec "$HOME/relay" mcp
"#,
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let daemon = Command::new(DAEMON)
        .arg("run")
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("AKAITO_DAEMON_DIR", f.store.dir())
        .env("AKAITO_CODEX_BIN", &bin)
        .env("AKAITO_FAKE_SCRIPT", script)
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut peer = login(f).await;
    assert!(peer.local(None).await.is_empty());
    peer.send(Server::Synced {
        runs: vec![],
        next: None,
    })
    .await;
    peer.registration(start, "project").await;
    (daemon, socket, peer)
}

pub(super) async fn worker(f: &Fixture) -> Start {
    let mut start = f.register("project").await;
    start.runtime = Runtime::Codex;
    start.role = Role::Worker;
    start.issue = Some(IssueContext {
        id: Uuid::new_v4(),
        worktree_id: Uuid::new_v4(),
        number: 1,
        title: "Fixture".into(),
        body: "Worker test".into(),
    });
    start
}

#[tokio::test]
async fn opt_in_selects_only_codex_jobs_and_never_confirms_stop_from_interrupt_or_exit() {
    timeout(Duration::from_secs(20), async {
        let f = Fixture::new().await;
        let mut start = f.register("project").await;
        let home = f.store.dir().parent().unwrap();
        let (daemon, socket, mut peer) = start_daemon(&f, &start).await;
        peer.launch(&start).await;
        assert!(matches!(
            peer.event(start.run_id, 1).await,
            RuntimeEvent::TurnStarted { .. }
        ));
        assert!(
            matches!(peer.event(start.run_id, 2).await, RuntimeEvent::TurnFinished {
            outcome: Outcome::Succeeded, result, ..
        } if result == "완료했습니다.")
        );
        start.runtime = Runtime::OpenCode;
        start.session_id = Uuid::new_v4();
        start.run_id = Uuid::new_v4();
        start.command_id = Uuid::new_v4();
        unavailable(&mut peer, &start).await;
        assert!(!home.join("launches").exists());

        start.runtime = Runtime::Codex;
        start.session_id = Uuid::new_v4();
        start.run_id = Uuid::new_v4();
        start.command_id = Uuid::new_v4();
        let run_id = start.run_id;
        let secret = peer.launch(&start).await;
        let cwd = f
            .store
            .dir()
            .join("worktrees")
            .join(start.session_id.to_string());
        let thread = Uuid::new_v4();
        let (mut native, mut relay) = app_server(&socket, &cwd, thread, start.role).await;
        assert!(matches!(peer.event(run_id, 1).await,
            RuntimeEvent::TurnStarted { native_ref: Some(id), can_steer: true, .. }
            if id == thread.to_string()));

        send(
            relay.stdin.as_mut().unwrap(),
            json!({"jsonrpc":"2.0","id":3,
                "method":"tools/call","params":{"name":"list_issues","arguments":{}}
            }),
        )
        .await;
        loop {
            match peer.read().await {
                Client::Poll { can_steer, .. } => {
                    assert_eq!(can_steer, [run_id]);
                    peer.send(Server::Work { job: Job::Idle {} }).await;
                }
                Client::Tool {
                    run_id: id,
                    secret: actual,
                    payload,
                    ..
                } => {
                    assert!(id == run_id && actual == secret);
                    assert_eq!(
                        serde_json::from_str::<Value>(&payload).unwrap(),
                        json!({"tool":"list_issues"})
                    );
                    peer.send(Server::ToolReply { json: "{}".into() }).await;
                    break;
                }
                _ => panic!("unexpected frame before tool call"),
            }
        }
        let reply = read(&mut BufReader::new(relay.stdout.as_mut().unwrap())).await;
        assert_eq!(reply["result"]["isError"], false);
        assert!(
            matches!(peer.read().await, Client::Poll { can_steer, .. } if can_steer == [run_id])
        );
        let command_id = Uuid::new_v4();
        peer.send(Server::Work {
            job: Job::Stop { run_id, command_id },
        })
        .await;
        assert!(peer.read().await == Client::StopAck { run_id, command_id });
        peer.send(Server::Ack {}).await;
        assert_eq!(read(&mut native).await["method"], "turn/interrupt");
        send(native.get_mut(), json!({"id":6,"result":{}})).await;
        assert!(relay.wait().await.unwrap().success());
        let state = journal::state(&f.store, run_id).await.unwrap().unwrap();
        assert!(state.stopping && state.phase == Phase::Launched);
        drop(native);
        assert!(matches!(
            peer.event(run_id, 2).await,
            RuntimeEvent::RuntimeDisconnected {
                proven_stopped: false,
                ..
            }
        ));
        peer.offer(Job::Start(Box::new(start))).await;
        peer.revoke().await;
        let output = daemon.wait_with_output().await.unwrap();
        assert!(!output.status.success());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim(),
            Error::Revoked.to_string()
        );
        assert_eq!(fs::read(home.join("launches")).unwrap(), b"x");
        assert_eq!(
            journal::state(&f.store, run_id)
                .await
                .unwrap()
                .unwrap()
                .phase,
            Phase::Unknown
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn withdrawal_replays_then_the_worker_finishes_without_a_receipt() {
    timeout(Duration::from_secs(12), async {
        let f = Fixture::new().await;
        let start = worker(&f).await;
        let run_id = start.run_id;
        let (mut daemon, socket, mut peer) = start_daemon(&f, &start).await;
        peer.launch(&start).await;
        let thread = Uuid::new_v4();
        let cwd = f.store.dir().join("worktrees").join(start.issue.as_ref().unwrap().worktree_id.to_string());
        let (mut native, mut relay) = app_server(&socket, &cwd, thread, start.role).await;
        assert!(matches!(peer.event(run_id, 1).await, RuntimeEvent::TurnStarted { .. }));
        send(native.get_mut(),json!({"id":11,"method":"item/commandExecution/requestApproval",
             "params":{"threadId":thread,"turnId":"turn-1","itemId":"cmd","startedAtMs":akaito_daemon::now_ms(),
             "cwd":cwd,"command":"printf test"}})).await;
        async fn next(peer: &mut Peer) -> (i64, RuntimeEvent) {
            loop {
                match peer.read().await {
                    Client::Poll {..} => peer.send(Server::Work{job:Job::Idle{}}).await,
                    Client::Event {seq,event,..} => return (seq,event),
                    _ => panic!("unexpected delivery receipt"),
                }
            }
        }
        let (2,RuntimeEvent::RequestPending{approval_id,..}) = next(&mut peer).await else {panic!("missing approval")};
        peer.send(Server::EventAck{run_id,cursor:2,turn_continues:false}).await;
        send(native.get_mut(),json!({"method":"serverRequest/resolved","params":{"threadId":thread,"requestId":11}})).await;
        send(native.get_mut(),json!({"method":"turn/completed","params":{
            "threadId":thread,"turn":{"id":"turn-1","status":"completed","items":[]}
        }})).await;
        let (3,event) = next(&mut peer).await else {panic!("sequence")};
        let expected = json!({"type":"request_withdrawn","approval_id":approval_id});
        assert_eq!(serde_json::to_value(event).unwrap(),expected);
        drop(peer);
        let mut peer = login(&f).await;
        peer.local(None).await;
        peer.send(Server::Synced{runs:vec![RemoteCursor{run_id,status:RunStatus::WaitingApproval,cursor:2,turn_continues:false}],next:None}).await;
        peer.registration(&start,"project").await;
        let (3,replayed) = next(&mut peer).await else { panic!("missing replay") };
        assert_eq!(serde_json::to_value(replayed).unwrap(),expected);
        // The server commits the replay, but the reply is lost this time.
        drop(peer);
        let mut peer = login(&f).await;
        peer.local(None).await;
        peer.send(Server::Synced{runs:vec![RemoteCursor{run_id,status:RunStatus::Running,cursor:3,turn_continues:false}],next:None}).await;
        peer.registration(&start,"project").await;
        assert!(matches!(peer.event(run_id,4).await,RuntimeEvent::TurnFinished{outcome:Outcome::Succeeded,..}));
        peer.revoke().await;
        assert!(!daemon.wait().await.unwrap().success());
        assert!(relay.wait().await.unwrap().success());
        assert_eq!(journal::state(&f.store,run_id).await.unwrap().unwrap().phase, Phase::Terminal);
    }).await.unwrap();
}
