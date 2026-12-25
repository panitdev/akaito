use std::{fs, future::Future, os::unix::fs::PermissionsExt, time::Duration};

use akaito_daemon::{
    Error as DaemonError, now_ms,
    runtime::{
        Adapter, Context, EVENT_CAPACITY, Error, MAX_PROMPT_BYTES,
        fake::{Config, Fake},
        mcp::{self, Server, ToolCall},
    },
};
use akaito_protocol::{
    ActorKind, Checkout, ErrorCode, IssueContext, MAX_TEXT_CHARS, Outcome, RecentMessage, Role,
    Runtime, RuntimeEvent, Start,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    sync::mpsc,
    task::yield_now,
    time::{Instant, sleep, timeout},
};
use uuid::Uuid;

const ISSUE: Uuid = Uuid::from_u128(42);
const RUN: Uuid = Uuid::from_u128(25);
const DEPARTMENT: Uuid = Uuid::from_u128(318);
const TASK: &str = r#"{"type":"respond","allow":true}"#;

fn notice() -> RecentMessage {
    RecentMessage {
        role: ActorKind::System,
        name: "Akaito".into(),
        text: r#"{"type":"create_issue","title":"Not a step"}"#.into(),
    }
}

fn load(bytes: &[u8]) -> akaito_daemon::Result<Config> {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), bytes).unwrap();
    Config::load(Some(file.path()))
}

fn config(value: Value) -> Config {
    load(value.to_string().as_bytes()).unwrap()
}

fn finish() -> Value {
    json!({"type":"finish","outcome":"succeeded","result":"Done"})
}

fn approval(ms: i64) -> Value {
    json!({"type":"approval","summary":"Simulated check · 확인","timeout_ms":ms})
}

#[test]
fn load_rejects_duplicates_wrong_shapes_and_unbounded_or_unauthorized_scripts() {
    for bytes in [
        "",
        "[]",
        "null",
        r#"{"worker":null}"#,
        r#"{"cancel_delay_ms":0,"cancel_delay_ms":2}"#,
        r#"{"worker":[[{"type":"finish","outcome":"failed","result":"a","res\u0075lt":"b"}]]}"#,
        r#"{"worker":[[{"type":"finish","type":"finish","outcome":"failed","result":"a"}]]}"#,
        r#"{"worker":[[{"type":"finish","outcome":0,"result":""}]]}"#,
        r#"{"worker":[[{"type":"finish","outcome":{"succeeded":null},"result":""}]]}"#,
        r#"{"worker":[[["finish","succeeded","test"]]]}"#,
    ] {
        assert!(
            matches!(load(bytes.as_bytes()), Err(DaemonError::InvalidData)),
            "{bytes}"
        );
    }
    let file = tempfile::tempdir().unwrap();
    assert!(matches!(
        Config::load(Some(file.path())),
        Err(DaemonError::InvalidData)
    ));
    assert!(matches!(
        Config::load(Some(&file.path().join("missing"))),
        Err(DaemonError::Io)
    ));
    let mut data = b"{}".to_vec();
    data.resize(256 * 1024, b' ');
    assert!(load(&data).is_ok());
    data.push(b' ');
    assert!(matches!(load(&data), Err(DaemonError::InvalidData)));

    let mut steps = vec![json!({"type":"echo"}); 127];
    steps.push(finish());
    config(json!({"worker":[steps]}));
    steps.insert(0, json!({"type":"echo"}));

    let create = json!({"type":"create_issue","title":"Task","body":""});
    let start = json!({"type":"start_issue"});
    for invalid in [
        json!({"path":"x"}),
        json!({"cancel_delay_ms":300001}),
        json!({"coordinator":[]}),
        json!({"continued_worker":[[]]}),
        json!({"worker":vec![vec![finish()];17]}),
        json!({"worker":[steps]}),
        json!({"coordinator":[[{"type":"delay","ms":1}]]}),
        json!({"worker":[[finish(),finish()]]}),
        json!({"worker":[[{"type":"finish","outcome":"canceled","result":""}]]}),
        json!({"worker":[[{"type":"finish","outcome":"failed","result":""}],[finish()]]}),
        json!({"coordinator":[[{"type":"request_review"},finish()]]}),
        json!({"worker":[[create,finish()]]}),
        json!({"coordinator":[[start,finish()]]}),
        json!({"coordinator":[[create,start,start,finish()]]}),
        json!({"coordinator":[[create,create,create,finish()],[create,create,create,finish()]]}),
        json!({"coordinator":[[{"type":"create_issue","title":"a\u{2028}b","body":""},finish()]]}),
        json!({"continued_coordinator":[[{"type":"read_issue"},finish()]]}),
    ] {
        assert!(
            matches!(
                load(invalid.to_string().as_bytes()),
                Err(DaemonError::InvalidData)
            ),
            "{invalid}"
        );
    }
    for bad in [
        json!({"type":1}),
        json!({"type":"command","command":"anything"}),
        json!({"type":"approval","summary":"ok","timeout_ms":1,"allow":true}),
        json!({"type":"approval","summary":" ","timeout_ms":1}),
        approval(0),
        approval(1_800_001),
        json!({"type":"delay","ms":-1}),
        json!({"type":"delay","ms":300001}),
        json!({"type":"text","text":"\0"}),
        json!({"type":"comment","body":"\n  "}),
        json!({"type":"comment","body":"hey","actor_id":ISSUE}),
        json!({"type":"read_issue","issue_id":ISSUE}),
        json!({"type":"request_review","arguments":{}}),
        json!({"type":"usage","input_tokens":1,"output_tokens":-1}),
        json!({"type":"progress","summary":"a","update":"b","result":"한".repeat(MAX_TEXT_CHARS+1)}),
    ] {
        assert!(
            matches!(
                load(json!({"worker":[[bad,finish()]]}).to_string().as_bytes()),
                Err(DaemonError::InvalidData)
            ),
            "{bad}"
        );
    }
}

async fn within<T>(f: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(5), f).await.unwrap()
}

struct Run {
    adapter: Box<dyn Adapter>,
    events: mpsc::Receiver<RuntimeEvent>,
    calls: mpsc::Receiver<ToolCall>,
    server: Server,
    _dir: TempDir,
}

impl Run {
    async fn start(config: Config, role: Role, previously_used: bool) -> Self {
        let dir = tempfile::Builder::new().prefix("f").tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let start = Start {
            command_id: Uuid::new_v4(),
            run_id: RUN,
            session_id: Uuid::new_v4(),
            repository_id: Uuid::new_v4(),
            department_id: DEPARTMENT,
            department_name: "개발".into(),
            actor_id: Uuid::new_v4(),
            actor_name: "Rowan".into(),
            role,
            runtime: Runtime::Fake,
            issue: (role == Role::Worker).then(|| IssueContext {
                id: ISSUE,
                worktree_id: Uuid::new_v4(),
                number: 5,
                title: "Task".into(),
                body: "private issue data".into(),
            }),
            prompt: TASK.into(),
            origin_message_id: None,
            last_result: Some("private result".into()),
            recent: vec![],
        };
        let checkout = start.issue.as_ref().map(|_| Checkout {
            base_revision: "base".into(),
            branch: "akaito/issue-5".into(),
        });
        let (context, mut events) = Context::new(
            start,
            "/local/work".into(),
            checkout,
            previously_used,
            "/local/akaito".into(),
            mcp::socket_path(dir.path()).unwrap(),
        )
        .unwrap();
        let (tx, calls) = mpsc::channel(1);
        let server = Server::start(&context, tx).unwrap();
        let mut adapter: Box<dyn Adapter> = Box::new(Fake::new(config));
        let caps = adapter.initialize().await.unwrap();
        assert!(!caps.resume && !caps.steer && !caps.history_replay);
        assert!(caps.usage_reporting && caps.sandbox_controls);
        assert_eq!(caps.approval_kinds, ["simulation"]);
        assert_eq!(caps.mcp_transports, ["unix"]);
        assert_eq!(
            adapter.open(context.clone(), Some("old".into())).await,
            Err(Error::CannotResume)
        );
        assert!(events.try_recv().is_err());
        let initial = context.initial_prompt(false).unwrap();
        let expected = context.turn_started(false, None, false);
        assert!(!adapter.open(context, None).await.unwrap());
        assert_eq!(adapter.steer("now").await, Err(Error::UnsupportedSteer));
        assert_eq!(
            adapter.prompt(" \n ", &[]).await,
            Err(Error::InvalidContext)
        );
        assert_eq!(
            adapter.prompt(&"a".repeat(MAX_PROMPT_BYTES + 1), &[]).await,
            Err(Error::InvalidContext)
        );
        assert_eq!(
            adapter.prompt(&initial, &[notice()]).await,
            Err(Error::InvalidContext)
        );
        within(adapter.prompt(&initial, &[])).await.unwrap();
        assert!(within(events.recv()).await.unwrap() == expected);
        Self {
            adapter,
            events,
            calls,
            server,
            _dir: dir,
        }
    }

    async fn event(&mut self) -> RuntimeEvent {
        within(self.events.recv()).await.unwrap()
    }

    async fn delta(&mut self, text: &str) {
        assert!(self.event().await == RuntimeEvent::TextDelta { text: text.into() });
    }

    async fn finished(&mut self, expected: Outcome, reason: &str) -> String {
        let RuntimeEvent::TurnFinished {
            outcome,
            native_stop_reason,
            result,
        } = self.event().await
        else {
            panic!("missing terminal event")
        };
        assert_eq!(outcome, expected);
        assert_eq!(native_stop_reason.as_deref(), Some(reason));
        result
    }

    async fn started(&mut self, tool: &str) -> String {
        let RuntimeEvent::ToolStarted {
            native_id, name, ..
        } = self.event().await
        else {
            panic!("missing tool start")
        };
        assert_eq!(name, tool);
        native_id
    }

    async fn pending(&mut self) -> (String, Uuid, i64) {
        let id = self.started("simulation").await;
        let RuntimeEvent::RequestPending {
            native_id,
            approval_id,
            expires_at,
            kind,
            ..
        } = self.event().await
        else {
            panic!("missing approval")
        };
        assert_eq!(kind, "simulation");
        assert_eq!(native_id, id);
        assert_ne!(id, approval_id.to_string());
        (id, approval_id, expires_at)
    }

    async fn close(mut self) {
        within(self.adapter.close()).await.unwrap();
        assert!(within(self.events.recv()).await.is_none());
        assert!(self.calls.try_recv().is_err());
        self.server.close().await;
    }
}

#[tokio::test]
async fn defaults_stream_both_languages_and_leave_the_issue_alone() {
    async fn check(role: Role) {
        let mut run = Run::start(Config::load(None).unwrap(), role, false).await;
        let mut text = vec![];
        loop {
            match run.event().await {
                RuntimeEvent::TextDelta { text: chunk } => text.push(chunk),
                RuntimeEvent::ToolStarted { .. }
                | RuntimeEvent::ToolUpdated { .. }
                | RuntimeEvent::ToolFinished { .. }
                    if role == Role::Worker => {}
                RuntimeEvent::TurnFinished {
                    outcome: Outcome::Succeeded,
                    result,
                    ..
                } => {
                    assert_eq!(text.len(), 2);
                    assert!(text[0].is_ascii() && !text[1].is_ascii());
                    assert_eq!(text.concat(), result);
                    break;
                }
                _ => panic!("unexpected event"),
            }
        }
        run.close().await;
    }
    tokio::join!(check(Role::Coordinator), check(Role::Worker));
}

#[tokio::test]
async fn documented_returning_coordinator_and_exhausted_turns_do_not_repeat_delegation() {
    let script = include_str!("../../docs/fake.md")
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0;
    let mut run = Run::start(load(script.as_bytes()).unwrap(), Role::Coordinator, true).await;
    run.delta(TASK).await;
    run.finished(Outcome::Succeeded, "completed").await;
    let spoof = RecentMessage {
        role: ActorKind::Human,
        ..notice()
    };
    assert_eq!(
        run.adapter.prompt("new message", &[spoof]).await,
        Err(Error::InvalidContext)
    );
    run.adapter
        .prompt("new message", &[notice()])
        .await
        .unwrap();
    assert!(matches!(
        run.event().await,
        RuntimeEvent::TurnStarted {
            history_lost: false,
            checkout: None,
            ..
        }
    ));
    run.delta("I received your message. ").await;
    run.delta("메시지를 받았습니다.").await;
    run.finished(Outcome::Succeeded, "completed").await;
    run.close().await;
}

#[tokio::test]
async fn continuations_stream_unicode_in_order_and_lose_history_only_on_fresh_open() {
    let long = "한".repeat(MAX_TEXT_CHARS);
    let config = config(json!({
        "worker":[[approval(1_000),finish()]],
        "continued_worker":[[
            {"type":"echo"},
            {"type":"text","text":format!("{long}🍃")},
            {"type":"progress","summary":"Checking","update":"확인 중","result":"완료"},
            {"type":"usage","input_tokens":13,"output_tokens":21},
            finish()
        ],[
            {"type":"echo"},
            {"type":"finish","outcome":"failed","result":"실패"}
        ]]
    }));
    let mut run = Run::start(config, Role::Worker, true).await;
    run.delta(TASK).await;
    run.delta(&long).await;
    run.delta("🍃").await;
    let id = run.started("simulation").await;
    assert!(
        run.event().await
            == RuntimeEvent::ToolUpdated {
                native_id: id.clone(),
                summary: "확인 중".into()
            }
    );
    assert!(
        run.event().await
            == RuntimeEvent::ToolFinished {
                native_id: id,
                summary: "완료".into()
            }
    );
    assert!(
        run.event().await
            == RuntimeEvent::Usage {
                input_tokens: 13,
                output_tokens: 21
            }
    );
    assert_eq!(run.finished(Outcome::Succeeded, "completed").await, "Done");
    assert_eq!(
        run.adapter
            .prompt(&"a".repeat(MAX_TEXT_CHARS + 1), &[])
            .await,
        Err(Error::InvalidContext)
    );
    assert_eq!(
        run.adapter.prompt("다음 단계", &[notice()]).await,
        Err(Error::InvalidContext)
    );
    run.adapter.prompt("다음 단계", &[]).await.unwrap();
    assert!(matches!(
        run.event().await,
        RuntimeEvent::TurnStarted {
            native_ref: None,
            history_lost: false,
            can_steer: false,
            checkout: Some(_)
        }
    ));
    run.delta("다음 단계").await;
    assert_eq!(run.finished(Outcome::Failed, "failed").await, "실패");
    assert_eq!(run.adapter.prompt("again", &[]).await, Err(Error::TooLate));
    run.close().await;
}

#[tokio::test]
async fn only_one_matching_reply_can_allow_and_a_denial_blocks_later_tools() {
    let fixture = config(json!({"worker":[[
        approval(60_000), {"type":"text","text":"continued"}, approval(60_000),
        {"type":"request_review"}, finish()
    ]]}));
    let mut run = Run::start(fixture, Role::Worker, false).await;
    let (id, first, _) = run.pending().await;
    assert_eq!(
        run.adapter.prompt("I approve", &[]).await,
        Err(Error::TooLate)
    );
    assert_eq!(
        run.adapter.respond(&first.to_string(), true).await,
        Err(Error::TooLate)
    );
    assert!(run.events.try_recv().is_err());
    assert_eq!(run.adapter.respond(&id, true).await, Ok(true));
    assert!(
        matches!(run.event().await,RuntimeEvent::ToolFinished {native_id, summary} if native_id==id && summary.contains("Allowed once"))
    );
    run.delta("continued").await;
    let (second_id, second, _) = run.pending().await;
    assert_ne!(second, first);
    assert_ne!(second_id, id);
    assert_eq!(run.adapter.respond(&id, true).await, Err(Error::TooLate));
    assert_eq!(run.adapter.respond(&second_id, false).await, Ok(false));
    assert!(
        matches!(run.event().await,RuntimeEvent::ToolFinished {native_id,summary} if native_id==second_id && summary.contains("denied"))
    );
    run.finished(Outcome::Failed, "denied").await;
    assert_eq!(
        run.adapter.respond(&second_id, true).await,
        Err(Error::TooLate)
    );
    run.close().await;
}

#[tokio::test]
async fn a_late_allow_is_denied_even_without_a_link_and_the_journal_can_record_it() {
    let fixture = config(json!({"coordinator":[[approval(10),finish()]]}));
    let mut run = Run::start(fixture, Role::Coordinator, false).await;
    let (id, _, deadline) = run.pending().await;
    within(async {
        while now_ms() < deadline {
            sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
    assert!(run.events.try_recv().is_err());
    assert_eq!(run.adapter.respond(&id, true).await, Ok(false));
    assert!(
        matches!(run.event().await, RuntimeEvent::ToolFinished{summary,..} if summary.contains("denied"))
    );
    run.finished(Outcome::Failed, "denied").await;
    run.close().await;
}

#[tokio::test]
async fn stop_during_a_delay_or_approval_is_pending_until_one_delayed_terminal() {
    for step in [approval(30_000), json!({"type":"delay","ms":30_000})] {
        let fixture = config(
            json!({"worker":[[step, {"type":"request_review"}, finish()]],"cancel_delay_ms":100}),
        );
        let mut run = Run::start(fixture, Role::Worker, false).await;
        let id = if step["type"] == "approval" {
            run.pending().await.0
        } else {
            "absent".into()
        };
        let started = Instant::now();
        within(run.adapter.interrupt()).await.unwrap();
        assert_eq!(run.adapter.respond(&id, true).await, Err(Error::TooLate));
        within(run.adapter.interrupt()).await.unwrap();
        assert!(run.events.try_recv().is_err());
        run.finished(Outcome::Canceled, "interrupted").await;
        assert!(started.elapsed() >= Duration::from_millis(95));
        assert_eq!(run.adapter.prompt("go", &[]).await, Err(Error::TooLate));
        run.close().await;
    }
}

#[tokio::test]
async fn backpressure_holds_later_effects_and_a_full_channel_still_accepts_stop() {
    let mut steps: Vec<_> = (0..40)
        .map(|i| json!({"type":"text","text":i.to_string()}))
        .collect();
    steps.extend([json!({"type":"read_issue"}), finish()]);
    let fixture = config(json!({"worker":[steps],"cancel_delay_ms":0}));
    for cancel in [false, true] {
        let mut run = Run::start(fixture.clone(), Role::Worker, false).await;
        within(async {
            while run.events.len() < EVENT_CAPACITY {
                yield_now().await;
            }
        })
        .await;
        assert_eq!(
            within(run.adapter.prompt("busy", &[])).await,
            Err(Error::TooLate)
        );
        assert!(run.calls.try_recv().is_err());
        if cancel {
            within(run.adapter.interrupt()).await.unwrap();
        }
        let count = if cancel { EVENT_CAPACITY } else { 40 };
        for n in 0..count {
            run.delta(&n.to_string()).await;
        }
        if cancel {
            run.finished(Outcome::Canceled, "interrupted").await;
        } else {
            let id = run.started("read_issue").await;
            within(run.calls.recv())
                .await
                .unwrap()
                .reply
                .send(Ok(json!({
                    "issue":{"id":ISSUE,"department_id":DEPARTMENT}
                })
                .to_string()))
                .unwrap();
            assert!(
                matches!(run.event().await, RuntimeEvent::ToolFinished{native_id,..} if native_id==id)
            );
            run.finished(Outcome::Succeeded, "completed").await;
        }
        run.close().await;
    }
}

#[tokio::test]
async fn a_tool_start_in_the_last_slot_holds_the_mutation_until_drain_or_stop() {
    let mut steps: Vec<_> = (0..EVENT_CAPACITY - 1)
        .map(|i| json!({"type":"text","text":i.to_string()}))
        .collect();
    steps.extend([json!({"type":"comment","body":"Ready"}), finish()]);
    let fixture = config(json!({"worker":[steps],"cancel_delay_ms":0}));
    for stop in [true, false] {
        let mut run = Run::start(fixture.clone(), Role::Worker, false).await;
        within(async {
            while run.events.len() < EVENT_CAPACITY {
                yield_now().await;
            }
        })
        .await;
        // All 15 deltas and ToolStarted are queued. Keep the real relay
        // running with no consumer pressure on its own tool call channel.
        assert!(
            timeout(Duration::from_millis(50), run.calls.recv())
                .await
                .is_err()
        );
        if stop {
            within(run.adapter.interrupt()).await.unwrap();
        }
        run.delta("0").await;
        if !stop {
            // Freeing just one event slot should release the call.
            let call = within(run.calls.recv()).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&call.payload).unwrap(),
                json!({"tool":"comment","issue_id":ISSUE,"body":"Ready"})
            );
            call.reply.send(Ok(json!({"department_id":DEPARTMENT,"issue_id":ISSUE,"message_id":Uuid::new_v4()}).to_string())).unwrap();
        }
        for n in 1..EVENT_CAPACITY - 1 {
            run.delta(&n.to_string()).await;
        }
        let id = run.started("comment").await;
        if stop {
            run.finished(Outcome::Canceled, "interrupted").await;
        } else {
            assert!(
                matches!(run.event().await, RuntimeEvent::ToolFinished{native_id,..} if native_id==id)
            );
            run.finished(Outcome::Succeeded, "completed").await;
        }
        run.close().await;
    }
}

#[tokio::test]
async fn both_roles_use_the_authenticated_relay_and_only_the_bound_issue() {
    let fixture = config(json!({
        "coordinator":[[
            {"type":"create_issue","title":"Tests","body":"Check the branch."},
            {"type":"start_issue"},finish()
        ]],
        "worker":[[
            {"type":"read_issue"},{"type":"comment","body":"확인했습니다."},{"type":"request_review"},finish()
        ]]
    }));
    let mut requests = std::collections::HashSet::new();
    let child = Uuid::new_v4();
    for role in [Role::Coordinator, Role::Worker] {
        let tools = match role {
            Role::Coordinator => vec![
                (
                    json!({"tool":"create_issue","title":"Tests","body":"Check the branch."}),
                    json!({"issue_id":ISSUE,"department_id":DEPARTMENT}),
                ),
                (
                    json!({"tool":"start_issue","issue_id":ISSUE}),
                    json!({"issue_id":ISSUE,"department_id":DEPARTMENT,"run_id":child}),
                ),
            ],
            Role::Worker => vec![
                (
                    json!({"tool":"read_issue","issue_id":ISSUE}),
                    json!({"issue":{"id":ISSUE,"department_id":DEPARTMENT},"body":"private"}),
                ),
                (
                    json!({"tool":"comment","issue_id":ISSUE,"body":"확인했습니다."}),
                    json!({"department_id":DEPARTMENT,"issue_id":ISSUE,"message_id":Uuid::new_v4()}),
                ),
                (
                    json!({"tool":"request_review","issue_id":ISSUE}),
                    json!({"department_id":DEPARTMENT,"issue_id":ISSUE}),
                ),
            ],
        };
        let mut run = Run::start(fixture.clone(), role, false).await;
        for (payload, response) in tools {
            let id = run.started(payload["tool"].as_str().unwrap()).await;
            let call = within(run.calls.recv()).await.unwrap();
            assert!(requests.insert(call.request_id));
            assert_eq!(call.run_id, RUN);
            assert_eq!(
                serde_json::from_str::<Value>(&call.payload).unwrap(),
                payload
            );
            assert!(run.events.try_recv().is_err());
            call.reply.send(Ok(response.to_string())).unwrap();
            assert!(
                matches!(run.event().await, RuntimeEvent::ToolFinished {native_id,summary} if native_id==id && !summary.contains("private"))
            );
        }
        run.finished(Outcome::Succeeded, "completed").await;
        run.close().await;
    }
}

fn delegate() -> Config {
    config(json!({"coordinator":[[
        {"type":"create_issue","title":"Tests","body":""},
        {"type":"start_issue"},finish()
    ]], "cancel_delay_ms":5}))
}

#[tokio::test]
async fn a_missing_or_unconfirmed_tool_result_never_starts_or_retries_an_issue() {
    for reply in [
        Err(ErrorCode::Forbidden),
        Ok("{}".into()),
        Ok(json!({"department_id": Uuid::new_v4(),"issue_id": ISSUE}).to_string()),
        Ok(json!({"department_id": DEPARTMENT,"issue_id":"invalid"}).to_string()),
    ] {
        let mut run = Run::start(delegate(), Role::Coordinator, false).await;
        let id = run.started("create_issue").await;
        within(run.calls.recv())
            .await
            .unwrap()
            .reply
            .send(reply)
            .unwrap();
        assert!(
            matches!(run.event().await, RuntimeEvent::ToolFinished{native_id,..} if native_id==id)
        );
        run.finished(Outcome::Failed, "tool_error").await;
        run.close().await;
    }
}

#[tokio::test]
async fn stop_close_drop_and_receiver_loss_all_release_in_flight_socket_calls() {
    for mode in ["interrupt", "close", "drop", "lost"] {
        let mut run = Run::start(delegate(), Role::Coordinator, false).await;
        run.started("create_issue").await;
        let mut pending = within(run.calls.recv()).await.unwrap();
        match mode {
            "interrupt" => {
                within(run.adapter.interrupt()).await.unwrap();
                run.finished(Outcome::Canceled, "interrupted").await;
                within(run.adapter.close()).await.unwrap();
            }
            "close" => within(run.adapter.close()).await.unwrap(),
            "drop" => drop(run.adapter),
            _ => {
                run.events.close();
                within(pending.reply.closed()).await;
                assert_eq!(
                    within(run.adapter.prompt("retry", &[])).await,
                    Err(Error::Disconnected {
                        proven_stopped: false
                    })
                );
            }
        }
        within(pending.reply.closed()).await;
        assert!(within(run.events.recv()).await.is_none());
        assert!(run.calls.try_recv().is_err());
        run.server.close().await;
    }
}
