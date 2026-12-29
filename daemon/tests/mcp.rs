use std::{
    collections::HashSet,
    fs,
    future::Future,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt, symlink},
    path::Path,
    process::Stdio,
    time::Duration,
};

use akaito_daemon::{
    Error,
    runtime::{
        Context, Mcp,
        mcp::{self, Server, ToolCall},
    },
};
use akaito_protocol::{
    Checkout, ErrorCode, IssueContext, MAX_TEXT_CHARS, MAX_TITLE_CHARS, MAX_TOOL_BYTES,
    MAX_TOOL_REPLY_BYTES, Role, Runtime, Start,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    process::Command,
    sync::mpsc,
    time::timeout,
};
use uuid::Uuid;

const ISSUE: Uuid = Uuid::from_u128(82);
const PROMPT: &str = "sensitive test prompt";
const INIT: &str = "2025-11-25";

async fn within<T>(task: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(5), task).await.unwrap()
}

fn private_dir() -> TempDir {
    let dir = tempfile::Builder::new().prefix("m").tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn context(dir: &Path, role: Role) -> Context {
    let issue = (role == Role::Worker).then(|| IssueContext {
        id: ISSUE,
        worktree_id: Uuid::new_v4(),
        number: 13,
        title: "검토".into(),
        body: String::new(),
    });
    let checkout = issue.as_ref().map(|_| Checkout {
        base_revision: "abcdef".into(),
        branch: "akaito/work".into(),
    });
    let start = Start {
        command_id: Uuid::new_v4(),
        run_id: Uuid::new_v4(),
        repository_id: Uuid::new_v4(),
        session_id: Uuid::new_v4(),
        department_id: Uuid::new_v4(),
        department_name: "Team".into(),
        actor_id: Uuid::new_v4(),
        actor_name: "Rowan".into(),
        runtime: Runtime::Fake,
        role,
        issue,
        origin_message_id: None,
        prompt: PROMPT.into(),
        recent: vec![],
        last_result: None,
    };
    Context::new(
        start,
        "/local/checkout".into(),
        checkout,
        false,
        "/local/akaito".into(),
        mcp::socket_path(dir).unwrap(),
    )
    .unwrap()
    .0
}

struct Run {
    context: Context,
    server: Server,
    calls: mpsc::Receiver<ToolCall>,
    _dir: TempDir,
}

impl Run {
    fn new(role: Role) -> Self {
        let dir = private_dir();
        let context = context(dir.path(), role);
        let (tx, calls) = mpsc::channel(1);
        let server = Server::start(&context, tx).unwrap();
        Self {
            context,
            server,
            calls,
            _dir: dir,
        }
    }

    fn mcp(&self) -> &Mcp {
        self.context.mcp()
    }

    async fn accepted(&mut self) -> ToolCall {
        within(self.calls.recv()).await.unwrap()
    }
}

fn request(id: i64, method: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method})
}

fn initialize(version: &str) -> Value {
    json!({"jsonrpc":"2.0","id":"init","method":"initialize",
        "params":{"protocolVersion":version,"clientInfo":{"name":"local","version":"1"},"capabilities":{}}})
}

fn invoke(id: i64, name: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
}

fn contents(packet: &Value) -> Value {
    serde_json::from_str(packet["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

struct Peer(BufReader<UnixStream>);

impl Peer {
    async fn connect(mcp: &Mcp) -> Self {
        let mut stream = UnixStream::connect(&mcp.socket).await.unwrap();
        stream
            .write_all(mcp::secret_hex(mcp).as_bytes())
            .await
            .unwrap();
        assert_eq!(within(stream.read_u8()).await.unwrap(), 1);
        Self(BufReader::new(stream))
    }

    async fn ready(mcp: &Mcp) -> Self {
        let mut peer = Self::connect(mcp).await;
        assert_eq!(
            peer.ask(initialize(INIT)).await["result"]["protocolVersion"],
            INIT
        );
        peer.ack().await;
        peer
    }

    async fn send(&mut self, packet: Value) {
        self.raw(&packet.to_string()).await;
    }

    async fn raw(&mut self, packet: &str) {
        self.0
            .get_mut()
            .write_all(format!("{packet}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn ack(&mut self) {
        self.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
    }

    async fn read(&mut self) -> Value {
        let mut line = String::new();
        within(self.0.read_line(&mut line)).await.unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn ask(&mut self, packet: Value) -> Value {
        self.send(packet).await;
        self.read().await
    }

    async fn closed(&mut self) {
        assert!(matches!(
            within(self.0.read(&mut [0u8])).await,
            Ok(0) | Err(_)
        ));
    }
}

#[tokio::test]
async fn sockets_require_private_short_paths_and_cleanup_checks_ownership() {
    let dir = private_dir();
    let path = dir.path();
    assert_ne!(
        mcp::socket_path(path).unwrap(),
        mcp::socket_path(path).unwrap()
    );
    let alias = path.join("link");
    symlink(path, &alias).unwrap();
    assert_eq!(mcp::socket_path(&alias), Err(Error::UnsafeStorage));
    let long = path.join("a".repeat(110));
    fs::create_dir(&long).unwrap();
    fs::set_permissions(&long, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(mcp::socket_path(&long).is_err());

    let context = context(path, Role::Worker);
    let socket = &context.mcp().socket;
    let (tx, _rx) = mpsc::channel(1);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(mcp::socket_path(path), Err(Error::UnsafeStorage));
    assert!(matches!(
        Server::start(&context, tx.clone()),
        Err(Error::UnsafeStorage)
    ));
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();

    let server = Server::start(&context, tx.clone()).unwrap();
    let meta = socket.symlink_metadata().unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.mode() & 0o7777, 0o600);
    assert!(Server::start(&context, tx.clone()).is_err());
    assert_eq!(socket.symlink_metadata().unwrap().ino(), meta.ino());
    fs::rename(socket, path.join("old")).unwrap();
    let replacement = Server::start(&context, tx).unwrap();
    within(server.close()).await;
    assert!(socket.exists());
    within(replacement.close()).await;
    assert!(!socket.exists());
}

#[tokio::test]
async fn initialization_and_acknowledgement_precede_tools_for_each_supported_version() {
    let mut run = Run::new(Role::Coordinator);
    for version in ["2024-11-05", "2025-03-26", "2025-06-18", INIT, "future"] {
        let mut peer = Peer::connect(run.mcp()).await;
        peer.ack().await;
        assert_eq!(
            peer.ask(request(1, "tools/list")).await["error"]["code"],
            -32002
        );
        assert_eq!(
            peer.ask(request(2, "initialize")).await["error"]["code"],
            -32602
        );
        let initialized = peer.ask(initialize(version)).await;
        assert_eq!(initialized["id"], "init");
        assert_eq!(
            initialized["result"]["protocolVersion"],
            if version == "future" { INIT } else { version }
        );
        assert_eq!(
            initialized["result"]["capabilities"],
            json!({"tools":{"listChanged":false}})
        );
        assert_eq!(peer.ask(request(3, "ping")).await["result"], json!({}));
        assert_eq!(
            peer.ask(invoke(4, "list_issues", json!({}))).await["error"]["code"],
            -32002
        );
        peer.ack().await;
        assert_eq!(peer.ask(initialize(INIT)).await["error"]["code"], -32600);
        assert_eq!(
            peer.ask(request(5, "resources/list")).await["error"]["code"],
            -32601
        );
        let mut notification = invoke(6, "list_issues", json!({}));
        notification.as_object_mut().unwrap().remove("id");
        peer.send(notification).await;
        assert_eq!(peer.ask(request(7, "ping")).await["id"], 7);
    }
    assert!(run.calls.try_recv().is_err());
}

#[tokio::test]
async fn discovery_and_execution_agree_and_link_authority_never_comes_from_arguments() {
    for role in [Role::Coordinator, Role::Worker] {
        let mut run = Run::new(role);
        let mut peer = Peer::ready(run.mcp()).await;
        let response = peer.ask(request(1, "tools/list")).await;
        let schema = response["result"]["tools"].as_array().unwrap();
        let mut calls = vec![
            (
                "read_issue",
                json!({"issue_id":ISSUE,"stream":"comments","attempts_before":ISSUE,"messages_before":ISSUE,"activity_before":ISSUE}),
            ),
            (
                "comment",
                json!({"issue_id":ISSUE,"body":"안녕하세요\n@Example"}),
            ),
        ];
        match role {
            Role::Coordinator => calls.extend([
                ("list_issues", json!({"before":ISSUE})),
                ("create_issue", json!({"title":"제목","body":""})),
                ("start_issue", json!({"issue_id":ISSUE})),
                (
                    "message_worker",
                    json!({"issue_id":ISSUE,"body":"확인해 주세요"}),
                ),
                ("set_status", json!({"issue_id":ISSUE,"status":"done"})),
                ("stop_run", json!({"target_run_id":ISSUE})),
            ]),
            Role::Worker => calls.extend([
                ("request_review", json!({"issue_id":ISSUE})),
                ("ask_coordinator", json!({"body":"어느 브랜치인가요?"})),
            ]),
        }
        assert_eq!(schema.len(), calls.len());
        let mut seen = HashSet::new();
        for (index, (name, arguments)) in calls.into_iter().enumerate() {
            let definition = schema.iter().find(|s| s["name"] == name).unwrap();
            let input = &definition["inputSchema"];
            assert_eq!(input["type"], "object");
            assert_eq!(input["additionalProperties"], false);
            assert_eq!(
                input["properties"].as_object().unwrap().len(),
                arguments.as_object().unwrap().len()
            );
            for key in arguments.as_object().unwrap().keys() {
                assert!(input["properties"][key].is_object());
            }
            for required in input["required"].as_array().unwrap() {
                let mut missing = arguments.clone();
                missing
                    .as_object_mut()
                    .unwrap()
                    .remove(required.as_str().unwrap());
                assert_eq!(
                    peer.ask(invoke(20, name, missing)).await["error"]["code"],
                    -32602
                );
            }
            if name == "ask_coordinator" {
                assert_eq!(input["required"], json!(["body"]));
                assert_eq!(
                    peer.ask(invoke(21, name, json!({"body":"?","issue_id":ISSUE})))
                        .await["error"]["code"],
                    -32602
                );
            } else if role == Role::Worker {
                assert_eq!(input["properties"]["issue_id"]["enum"], json!([ISSUE]));
                let mut wrong = arguments.clone();
                wrong["issue_id"] = json!(Uuid::new_v4());
                assert_eq!(
                    peer.ask(invoke(21, name, wrong)).await["error"]["data"]["code"],
                    "not_found"
                );
            }
            let id = 30 + index as i64;
            peer.send(invoke(id, name, arguments.clone())).await;
            let call = run.accepted().await;
            assert_eq!(call.run_id, run.context.start().run_id);
            assert!(seen.insert(call.request_id));
            assert_ne!(call.request_id, call.run_id);
            let mut expected = arguments;
            expected["tool"] = json!(name);
            assert_eq!(
                serde_json::from_str::<Value>(&call.payload).unwrap(),
                expected
            );
            let receipt = json!({"issue_id":ISSUE});
            call.reply.send(Ok(receipt.to_string())).unwrap();
            let answer = peer.read().await;
            assert_eq!(answer["id"], id);
            assert_eq!(contents(&answer), receipt);
        }
        let listed = response.to_string();
        for private in [
            PROMPT.to_owned(),
            mcp::secret_hex(run.mcp()),
            run.mcp().socket.display().to_string(),
            run.context.start().actor_id.to_string(),
        ] {
            assert!(!listed.contains(&private));
        }
    }
}

#[tokio::test]
async fn reject_role_swaps_authority_claims_invalid_text_and_untyped_arguments_locally() {
    for role in [Role::Worker, Role::Coordinator] {
        let mut run = Run::new(role);
        let mut peer = Peer::ready(run.mcp()).await;
        let forbidden = match role {
            Role::Worker => vec![
                "start_issue",
                "message_worker",
                "create_issue",
                "stop_run",
                "list_issues",
                "set_status",
                "respond",
            ],
            Role::Coordinator => vec!["request_review", "ask_coordinator", "respond"],
        };
        for tool in forbidden {
            assert_eq!(
                peer.ask(invoke(1, tool, json!({"issue_id":ISSUE}))).await["error"]["data"]["code"],
                "forbidden"
            );
        }
        for claim in [
            "actor",
            "actor_id",
            "actor_name",
            "department_id",
            "run_id",
            "role",
            "workspace_id",
            "initiated_by",
            "tool",
            "approval",
            "path",
            "approved",
            "prompt",
            "origin_message_id",
            "request_id",
            "secret",
            "fresh",
        ] {
            let mut valid = invoke(2, "comment", json!({"issue_id":ISSUE,"body":"hello"}));
            valid["params"]["arguments"][claim] = json!(true);
            assert_eq!(peer.ask(valid.clone()).await["error"]["code"], -32602);
            valid["params"]["arguments"]
                .as_object_mut()
                .unwrap()
                .remove(claim);
            valid["params"][claim] = json!(true);
            assert_eq!(peer.ask(valid).await["error"]["code"], -32602);
        }
        for args in [
            json!([]),
            Value::Null,
            json!({"issue_id":[]}),
            json!({"issue_id":"not a UUID"}),
            json!({"issue_id":ISSUE,"activity_before":true}),
            json!({"issue_id":ISSUE,"stream":"other"}),
            json!({"issue_id":ISSUE,"stream":null}),
            json!({"issue_id":{"id":ISSUE}}),
        ] {
            assert_eq!(
                peer.ask(invoke(3, "read_issue", args)).await["error"]["code"],
                -32602
            );
        }
        for body in [
            " \t".into(),
            "a\u{7f}".into(),
            "한".repeat(MAX_TEXT_CHARS + 1),
        ] {
            assert_eq!(
                peer.ask(invoke(4, "comment", json!({"issue_id":ISSUE,"body":body})))
                    .await["error"]["code"],
                -32602
            );
        }
        if role == Role::Coordinator {
            for title in [
                " \t".into(),
                "a\u{2028}".into(),
                "한".repeat(MAX_TITLE_CHARS + 1),
            ] {
                assert_eq!(
                    peer.ask(invoke(5, "create_issue", json!({"title":title,"body":""})))
                        .await["error"]["code"],
                    -32602
                );
            }
            for status in [json!("review"), json!({"done":null}), json!(true)] {
                assert_eq!(
                    peer.ask(invoke(
                        5,
                        "set_status",
                        json!({"issue_id":ISSUE,"status":status})
                    ))
                    .await["error"]["code"],
                    -32602
                );
            }
            assert_eq!(
                peer.ask(invoke(
                    6,
                    "start_issue",
                    json!({"issue_id":ISSUE,"fresh":false})
                ))
                .await["error"]["code"],
                -32602
            );
        }
        assert!(run.calls.try_recv().is_err());
    }
}

#[tokio::test]
async fn raw_fields_survive_and_duplicates_malformed_packets_and_metadata_cannot_dispatch() {
    let mut run = Run::new(Role::Coordinator);
    let mut peer = Peer::ready(run.mcp()).await;
    for invalid in [
        r#"[]"#,
        r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","actor":"sensitive test prompt"}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"comment","name":"list_issues"}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_issues","arguments":{"before":null,"b\u0065fore":null}}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_issues","_meta":{"items":[{"role":1,"role":0}]}}}"#,
    ] {
        peer.raw(invalid).await;
        let packet = peer.read().await;
        assert_eq!(packet["error"]["code"], -32600);
        assert!(!packet.to_string().contains(PROMPT));
    }
    peer.raw(&format!("{{{PROMPT}")).await;
    let packet = peer.read().await;
    assert_eq!(packet["error"]["code"], -32700);
    assert!(!packet.to_string().contains(PROMPT));
    peer.raw(
        &json!({"jsonrpc":"2.0","id":10,"method":"ping","params":{"_meta":{"items":vec![0;1025]}}})
            .to_string(),
    )
    .await;
    assert_eq!(peer.read().await["error"]["code"], -32600);
    assert!(run.calls.try_recv().is_err());
    peer.raw(r#"{"jsonrpc":"2.0","id":"abc","method":"tools/call","params":{"name":"create_issue","_meta":{"from":"client"},"arguments":{ "title" : "A\u0020B", "body": "" }}}"#).await;
    let call = run.accepted().await;
    assert_eq!(
        call.payload,
        r#"{"tool":"create_issue", "title" : "A\u0020B", "body": "" }"#
    );
    drop(call.reply);
    let packet = peer.read().await;
    assert_eq!(packet["id"], "abc");
    assert_eq!(contents(&packet), json!({"code":"internal"}));
}

#[tokio::test]
async fn fake_uses_the_session_handshake_and_waits_for_a_result_even_after_a_temporary_denial() {
    let mut run = Run::new(Role::Coordinator);
    let other = Run::new(Role::Coordinator);
    let mut wrong = run.mcp().clone();
    wrong.secret = other.mcp().secret.clone();
    assert_eq!(
        within(mcp::call(&wrong, "list_issues", json!({}))).await,
        Err(ErrorCode::Unauthorized)
    );
    assert!(run.calls.try_recv().is_err());
    let mut ids = HashSet::new();
    for response in [
        Err(ErrorCode::Unauthorized),
        Ok(r#"{"items":[]}"#.to_owned()),
    ] {
        let mcp = run.mcp().clone();
        let client = tokio::spawn(async move { mcp::call(&mcp, "list_issues", json!({})).await });
        let call = run.accepted().await;
        assert!(!client.is_finished());
        assert_eq!(call.run_id, run.context.start().run_id);
        assert!(ids.insert(call.request_id));
        let expected = response
            .clone()
            .map(|text| serde_json::from_str::<Value>(&text).unwrap());
        call.reply.send(response).unwrap();
        assert_eq!(within(client).await.unwrap(), expected);
    }
    let local = run.mcp().clone();
    within(run.server.close()).await;
    assert_eq!(
        mcp::call(&local, "list_issues", json!({})).await,
        Err(ErrorCode::Unauthorized)
    );
}

async fn fake_read_reply(run: &mut Run, text: String) -> Result<Value, ErrorCode> {
    // These responses pass the link codec, where the whole tool result is
    // just a string. The fake must separately bound its decoded object.
    let wire = akaito_protocol::Server::ToolReply { json: text.clone() };
    assert!(wire.encode().is_ok());
    let mcp = run.mcp().clone();
    let (reply, ()) = tokio::join!(
        mcp::call(&mcp, "read_issue", json!({"issue_id":ISSUE})),
        async { run.accepted().await.reply.send(Ok(text)).unwrap() }
    );
    reply
}

#[tokio::test]
async fn fake_limits_the_inner_tool_object_during_decoding() {
    let mut run = Run::new(Role::Worker);
    // The root object and its array consume two of the 32,768 slots.
    let at_limit = json!({"items":vec![0;32_766]});
    let reply = fake_read_reply(&mut run, at_limit.to_string())
        .await
        .unwrap();
    assert_eq!(reply["items"].as_array().unwrap().len(), 32_766);
    for invalid in [
        json!({"items":vec![0;32_767]}).to_string(),
        format!(r#"{{"items":{}0{}}}"#, "[".repeat(32), "]".repeat(32)),
        r#"{"issue":{"id":1,"\u0069d":2}}"#.to_owned(),
    ] {
        assert!(matches!(
            fake_read_reply(&mut run, invalid).await,
            Err(ErrorCode::Internal)
        ));
    }
}

#[tokio::test]
async fn fake_accepts_full_thread_pages_with_all_mentions() {
    let mut run = Run::new(Role::Worker);
    let department = run.context.start().department_id;
    let actor = run.context.start().actor_id;
    let worker = json!({"id":actor,"kind":"worker","name":"Rowan","department_id":department});
    let human = json!({"id":Uuid::new_v4(),"kind":"human","name":"Kim","department_id":null});
    let mentions = (0..64)
        .map(|index| {
            json!({
                "start":index*7,"end":index*7+6,"kind":"worker","actor_id":actor,"name":"Rowan"
            })
        })
        .collect::<Vec<_>>();
    let mut messages = Vec::new();
    let mut attempts = Vec::new();
    let mut activity = Vec::new();
    for i in 0..50 {
        let run_id = Uuid::new_v4();
        let message = Uuid::new_v4();
        messages.push(json!({
            "id":message,"actor":human,"run_id":null,"initiated_by":human,"kind":"comment","stream":"log",
            "body":"@Rowan ".repeat(64),"linked_issue_id":null,"source_run_id":null,
            "delivery":"delivered","delivery_run_id":run_id,"mentions":mentions,"created_at":i
        }));
        attempts.push(json!({
            "id":run_id,"actor":worker,"initiated_by":human,"parent_run_id":null,
            "origin_message_id":message,"status":"succeeded","created_at":i,"started_at":i,"ended_at":i
        }));
        activity.push(json!({
            "id":Uuid::new_v4(),"issue_id":ISSUE,"actor":worker,"run_id":run_id,
            "initiated_by":human,"action":"set_status","before":"in_progress","after":"in_review","created_at":i
        }));
    }
    let page = json!({
        "issue":{"id":ISSUE,"department_id":department,"department_name":"Team","number":13,
            "title":"검토","status":"in_review","opened_by":human,"run_id":null,"initiated_by":human,
            "origin_message_id":null,"worker":worker,"latest_run":attempts.last(),"created_at":0,"updated_at":49},
        "body":"","branch":"akaito/work","repository":{"id":run.context.start().repository_id,
            "name":"example","daemon_id":Uuid::new_v4(),"daemon_name":"desktop"},
        "thread":{"messages":{"items":messages,"next_before":null},
            "attempts":{"items":attempts,"next_before":null},"activity":{"items":activity,"next_before":null}}
    });
    let reply = fake_read_reply(&mut run, page.to_string()).await.unwrap();
    assert!(reply == page);
}

#[tokio::test]
async fn revocation_or_close_cancels_waiters_and_prevents_later_dispatch() {
    for revoke in [true, false] {
        let mut run = Run::new(Role::Coordinator);
        let mut peer = Peer::ready(run.mcp()).await;
        let mut other = Peer::ready(run.mcp()).await;
        peer.send(invoke(1, "list_issues", json!({}))).await;
        let pending = run.accepted().await;
        let settings = run.mcp().clone();
        if revoke {
            other.send(invoke(2, "list_issues", json!({}))).await;
            let call = run.accepted().await;
            call.reply.send(Err(ErrorCode::Revoked)).unwrap();
            assert_eq!(contents(&other.read().await), json!({"code":"revoked"}));
        } else {
            within(run.server.close()).await;
        }
        peer.closed().await;
        other.closed().await;
        assert!(pending.reply.is_closed());
        assert!(within(run.calls.recv()).await.is_none());
        assert!(!settings.socket.exists());
        assert_eq!(
            mcp::call(&settings, "list_issues", json!({})).await,
            Err(ErrorCode::Unauthorized)
        );
    }
}

#[tokio::test]
async fn full_queue_and_cancellation_do_not_create_delayed_side_effects() {
    let mut run = Run::new(Role::Coordinator);
    let mut first = Peer::ready(run.mcp()).await;
    let mut second = Peer::ready(run.mcp()).await;
    first.send(invoke(1, "list_issues", json!({}))).await;
    // A ping proves the pending call entered the single-slot link queue.
    assert_eq!(first.ask(request(2, "ping")).await["id"], 2);
    for peer in [&mut first, &mut second] {
        let busy = peer.ask(invoke(3, "list_issues", json!({}))).await;
        assert_eq!(contents(&busy), json!({"code":"busy"}));
    }
    first
        .send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}))
        .await;
    assert_eq!(first.ask(request(4, "ping")).await["id"], 4);
    assert!(run.accepted().await.reply.is_closed());
    assert!(run.calls.try_recv().is_err());
    second.send(invoke(5, "list_issues", json!({}))).await;
    let mut pending = run.accepted().await;
    drop(second);
    within(pending.reply.closed()).await;
    drop(run.calls);
    first.closed().await;
}

#[tokio::test]
async fn connection_and_packet_bounds_fail_closed_and_never_truncate_tool_results() {
    let mut run = Run::new(Role::Coordinator);
    let mut peers = Vec::new();
    for _ in 0..4 {
        peers.push(Peer::ready(run.mcp()).await);
    }
    let mut excess = Peer(BufReader::new(
        UnixStream::connect(&run.mcp().socket).await.unwrap(),
    ));
    excess.closed().await;
    let mut oversized = peers.pop().unwrap();
    let _ = oversized
        .0
        .get_mut()
        .write_all(&vec![b'a'; MAX_TOOL_BYTES + 4097])
        .await;
    oversized.closed().await;
    let mut client = peers.pop().unwrap();
    for (reply, code) in [
        (
            format!(r#"{{"body":"{}"}}"#, "a".repeat(MAX_TOOL_REPLY_BYTES)),
            "too_large",
        ),
        (
            format!(r#"{{"body":"{}"}}"#, "\\\\".repeat(2_200_000)),
            "too_large",
        ),
        (format!("[{PROMPT}]"), "invalid_input"),
    ] {
        client.send(invoke(1, "list_issues", json!({}))).await;
        run.accepted().await.reply.send(Ok(reply)).unwrap();
        let packet = client.read().await;
        assert_eq!(contents(&packet), json!({"code":code}));
        assert!(!packet.to_string().contains(PROMPT));
    }
    assert_eq!(
        mcp::call(
            run.mcp(),
            "comment",
            json!({"body":"a".repeat(MAX_TOOL_BYTES+4096)})
        )
        .await,
        Err(ErrorCode::TooLarge)
    );
    assert!(run.calls.try_recv().is_err());
}

async fn start_stdio_call(
    mut input: impl tokio::io::AsyncWrite + Unpin,
    output: impl tokio::io::AsyncRead + Unpin,
) -> String {
    input
        .write_all(format!("{}\n", initialize(INIT)).as_bytes())
        .await
        .unwrap();
    // The test harness emits a short preamble before our relay takes over.
    let mut reader = BufReader::new(output);
    let mut stdout = String::new();
    let initialized = loop {
        assert!(reader.read_line(&mut stdout).await.unwrap() > 0);
        if let Some(start) = stdout.find('{') {
            break serde_json::from_str::<Value>(&stdout[start..]).unwrap();
        }
    };
    assert_eq!(initialized["jsonrpc"], "2.0");
    assert_eq!(initialized["id"], "init");
    assert_eq!(initialized["result"]["protocolVersion"], INIT);
    assert!(initialized["result"]["capabilities"]["tools"].is_object());
    let packets = format!(
        "{}\n{}\n",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        invoke(8, "list_issues", json!({}))
    );
    input.write_all(packets.as_bytes()).await.unwrap();
    stdout
}

// Re-enter this test executable as a dedicated relay child. No daemon CLI,
// credential store, external runtime or inherited environment is involved.
#[tokio::test]
async fn stdio_relay_closes_on_either_eof_and_rejects_bad_handshakes_without_leaks() {
    use std::os::fd::OwnedFd;
    const CHILD: &str = "AKAITO_TEST_STDIO_RELAY";
    if std::env::var_os(CHILD).is_some() {
        if let Err(error) = mcp::relay_stdio().await {
            eprintln!("{error}");
            std::process::exit(1);
        }
        std::process::exit(0);
    }

    for mode in ["pipes", "socket_pair", "bad_secret"] {
        let mut run = Run::new(Role::Coordinator);
        let mut secret = mcp::secret_hex(run.mcp());
        if mode == "bad_secret" {
            secret.replace_range(..1, if secret.starts_with('0') { "1" } else { "0" });
        }
        let socket = run.mcp().socket.clone();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .env_clear()
            .env(CHILD, "yes")
            .env(mcp::SECRET_ENV, &secret)
            .env(mcp::SOCKET_ENV, &socket)
            .args([
                "--exact",
                "stdio_relay_closes_on_either_eof_and_rejects_bad_handshakes_without_leaks",
                "--nocapture",
                "--quiet",
            ])
            .kill_on_drop(true)
            .stderr(Stdio::piped());
        let mut pair = None;
        if mode == "socket_pair" {
            let (parent, child) = std::os::unix::net::UnixStream::pair().unwrap();
            parent.set_nonblocking(true).unwrap();
            pair = Some(UnixStream::from_std(parent).unwrap());
            command
                .stdin(Stdio::from(OwnedFd::from(child.try_clone().unwrap())))
                .stdout(Stdio::from(OwnedFd::from(child)));
        } else {
            command.stdin(Stdio::piped()).stdout(Stdio::piped());
        }
        let mut child = command.spawn().unwrap();
        drop(command);
        // Keep the input alive during wait. Child::wait otherwise closes it.
        let mut input = child.stdin.take();
        let mut captured = String::new();
        if mode != "bad_secret" {
            captured = if let Some(parent) = &mut pair {
                let (read, write) = parent.split();
                within(start_stdio_call(write, read)).await
            } else {
                within(start_stdio_call(
                    input.as_mut().unwrap(),
                    child.stdout.as_mut().unwrap(),
                ))
                .await
            };
            let mut call = run.accepted().await;
            if let Some(parent) = &mut pair {
                parent.shutdown().await.unwrap();
            } else {
                within(run.server.close()).await;
            }
            within(call.reply.closed()).await;
        }
        let output = within(child.wait_with_output()).await.unwrap();
        assert_eq!(output.status.success(), mode != "bad_secret");
        let mut stdout = output.stdout;
        if let Some(mut parent) = pair {
            within(parent.read_to_end(&mut stdout)).await.unwrap();
        }
        captured.push_str(&String::from_utf8(stdout).unwrap());
        let stderr = String::from_utf8(output.stderr).unwrap();
        for text in [&captured, &stderr] {
            assert!(!text.contains(&secret));
            assert!(!text.contains(socket.to_str().unwrap()));
            assert!(!text.contains(PROMPT));
        }
        if mode == "bad_secret" {
            assert!(stderr.contains(&Error::Io.to_string()));
            assert!(run.calls.try_recv().is_err());
        } else {
            assert!(stderr.is_empty());
        }
    }
}

#[tokio::test]
async fn credential_fields_and_local_paths_get_actionable_rejections_before_dispatch() {
    let mut run = Run::new(Role::Worker);
    let mut peer = Peer::ready(run.mcp()).await;
    for body in [
        "See /home/fixture/src/main.rs",
        r#"{"access_token":"fixture-value"}"#,
        "api_key = fixture-value",
    ] {
        peer.send(invoke(1, "comment", json!({"issue_id":ISSUE,"body":body})))
            .await;
        let response = tokio::select! {
            reply = peer.read() => reply,
            _ = run.calls.recv() => panic!("unsafe comment reached dispatch"),
        };
        assert_eq!(response["error"]["code"], -32602);
        let hint = response["error"]["message"].as_str().unwrap();
        assert!(
            hint.contains("credentials")
                && hint.contains("relative paths")
                && hint.contains("상대 경로")
        );
        assert!(!response.to_string().contains("fixture"));
    }
    let body = "Token count. if token == token::Kind { read(token); } See src/main.rs";
    peer.send(invoke(2, "comment", json!({"issue_id":ISSUE,"body":body})))
        .await;
    let call = run.accepted().await;
    assert_eq!(
        serde_json::from_str::<Value>(&call.payload).unwrap()["body"],
        body
    );
}
