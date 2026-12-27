#[path = "codex/approvals.rs"]
mod approvals;
#[path = "codex/elicitation.rs"]
mod elicitation;
#[path = "codex/fixture.rs"]
mod fixture;

use std::{fs, time::Duration};

use akaito_daemon::runtime::{Adapter, Error, codex::Codex, mcp};
use akaito_protocol::{ActorKind, MAX_TEXT_CHARS, Outcome, RecentMessage, Role, RuntimeEvent};
use fixture::*;
use serde_json::{Value, json};
use tokio::time::timeout;

#[tokio::test]
async fn checks_local_executable_and_exposes_only_supported_capabilities() {
    for path in ["not-absolute", "/not/an/executable", "/"] {
        assert_eq!(
            Codex::new(path.into()).initialize().await,
            Err(Error::Unavailable)
        );
    }
    let mut run = Fixture::new(Role::Coordinator, false);
    let caps = run.adapter.initialize().await.unwrap();
    assert!(caps.resume && caps.sandbox_controls && caps.steer && caps.usage_reporting);
    assert!(!caps.history_replay);
    assert_eq!(caps.approval_kinds, &["command", "file", "mcp"]);
    assert_eq!(caps.mcp_transports, &["stdio", "unix"]);
    for bad in ["../../other", THREAD] {
        assert_eq!(
            run.adapter
                .open(run.context.clone(), Some(bad.into()))
                .await,
            Err(Error::InvalidContext)
        );
    }
    assert!(!run.dir.path().join("pid").exists());
}

#[tokio::test]
async fn scoped_handshake_orders_live_text_tools_usage_and_authoritative_answer() {
    let (mut run, mut peer) = Fixture::running().await;
    assert_eq!(
        run.adapter.prompt("duplicate", &[]).await,
        Err(Error::TooLate)
    );
    peer.send(scoped(
        "item/reasoning/textDelta",
        json!({"itemId":"internal","delta":"private reasoning"}),
    ))
    .await;
    peer.send(scoped("item/started",json!({"item":{
        "id":"cmd","type":"commandExecution","command":"private argument","cwd":run.context.cwd(),
        "status":"inProgress"
    }}))).await;
    for _ in 0..4 {
        peer.send(scoped(
            "item/commandExecution/outputDelta",
            json!({"itemId":"cmd","delta":"private payload"}),
        ))
        .await;
    }
    peer.send(scoped("item/completed",json!({"item":{
        "id":"cmd","type":"commandExecution","status":"completed","aggregatedOutput":"private payload"
    }}))).await;
    assert!(
        matches!(run.event().await,RuntimeEvent::ToolStarted{native_id,name,summary}
        if native_id=="cmd" && name=="shell" && summary.contains("명령") && !summary.contains("private"))
    );
    assert!(
        matches!(run.event().await,RuntimeEvent::ToolUpdated{native_id,summary}
        if native_id=="cmd" && !summary.contains("private"))
    );
    assert!(
        matches!(run.event().await,RuntimeEvent::ToolFinished{native_id,summary}
        if native_id=="cmd" && !summary.contains("private"))
    );
    let secret = mcp::secret_hex(run.context.mcp());
    for text in [
        format!("안녕 {}", &secret[..32]),
        format!("{} /ho", &secret[32..]),
    ] {
        peer.send(scoped(
            "item/agentMessage/delta",
            json!({"itemId":"msg","delta":text}),
        ))
        .await;
    }
    let text = format!("me/user/private {} ", "한".repeat(MAX_TEXT_CHARS + 1));
    peer.send(scoped(
        "item/agentMessage/delta",
        json!({"itemId":"msg","delta":text}),
    ))
    .await;
    // Keep both item and turn unfinished until a real delta arrives.
    let RuntimeEvent::TextDelta { text: mut all } = run.event().await else {
        panic!("missing live text")
    };
    assert!(all.starts_with("안녕 ") && all.chars().count() <= MAX_TEXT_CHARS);
    peer.send(scoped(
        "item/completed",
        json!({"item":{
            "id":"msg","type":"agentMessage","phase":"final_answer","text":"작업 완료"
        }}),
    ))
    .await;
    peer.send(scoped(
        "thread/tokenUsage/updated",
        json!({"tokenUsage":{
            "total":{"inputTokens":10,"outputTokens":12}
        }}),
    ))
    .await;
    peer.send(finish("completed")).await;
    loop {
        match run.event().await {
            RuntimeEvent::TextDelta { text } => {
                assert!(text.chars().count() <= MAX_TEXT_CHARS);
                all.push_str(&text);
            }
            RuntimeEvent::Usage {
                input_tokens: 10,
                output_tokens: 12,
            } => break,
            _ => panic!("unexpected event"),
        }
    }
    assert!(all.starts_with("안녕 ") && all.contains(&"한".repeat(MAX_TEXT_CHARS + 1)));
    assert!(
        !all.contains("/home/") && !all.contains(&secret[..32]) && !all.contains(&secret[32..])
    );
    assert!(matches!(run.event().await,RuntimeEvent::TurnFinished{
        outcome:Outcome::Succeeded,native_stop_reason:Some(reason),result
    } if reason=="completed" && result=="작업 완료"));
    run.adapter.close().await.unwrap();
    peer.eof().await;
}

#[tokio::test]
async fn never_prompts_with_unsafe_or_ambiguous_effective_settings() {
    for (path, value) in [
        ("/approvalPolicy", json!("never")),
        ("/approvalsReviewer", json!("auto_review")),
        ("/sandbox/type", json!("dangerFullAccess")),
        ("/sandbox/writableRoots", json!(["/"])),
        ("/sandbox/networkAccess", json!(true)),
        ("/sandbox/excludeTmpdirEnvVar", json!(false)),
        ("/sandbox/excludeSlashTmp", json!(false)),
        ("/cwd", json!("/elsewhere")),
        ("/thread/cwd", json!("/elsewhere")),
        ("/thread/id", json!("not-a-local-session")),
        ("/thread/id", json!(TURN)),
        ("/thread/status/type", json!("active")),
        ("/thread/ephemeral", json!(true)),
    ] {
        let mut run = Fixture::new(Role::Worker, true);
        let mut setup = run.setup();
        *setup.thread["result"].pointer_mut(path).unwrap() = value;
        let (result, mut peer) = run.opening(Some(THREAD), setup).await;
        assert!(
            result.is_err() && result != Err(Error::CannotResume),
            "{path}"
        );
        assert!(run.events.is_empty());
        peer.eof().await;
    }
}

#[tokio::test]
async fn refuses_truncated_inherited_or_wrong_role_mcp_catalogs() {
    for change in 0..16 {
        let mut run = Fixture::new(Role::Worker, false);
        let mut setup = run.setup();
        let initial = &mut setup.names["result"];
        let inventory = &mut setup.inventory["result"];
        match change {
            0 => initial["nextCursor"] = "more".into(),
            1 => initial["data"][0]["name"] = "akaito".into(),
            2 => initial["data"][0]["name"] = "../local".into(),
            3 => initial["data"] = json!(vec![json!({"name":"x"}); 65]),
            4 => inventory["nextCursor"] = "more".into(),
            5 => inventory["data"][0]["runtimeStatus"] = "connected".into(),
            6 => inventory["data"][0]["tools"] = json!({"other":{}}),
            7 => inventory["data"][1]["runtimeStatus"] = "failed".into(),
            8 => inventory["data"][1]["name"] = "other".into(),
            9 => inventory["data"][1]["tools"]["comment"]["name"] = "start_issue".into(),
            10 => inventory["data"][1]["tools"]["start_issue"] = json!({"name":"start_issue"}),
            11 => inventory["data"][1]["tools"] = json!({}),
            12 => inventory["data"][1]["httpUrl"] = "https://untrusted.invalid".into(),
            13 => inventory["data"][1]["pluginId"] = "unexpected".into(),
            14 => inventory["data"][1]["resources"] = json!([{"name":"extra"}]),
            _ => inventory["data"][1]["toolsError"] = "private".into(),
        }
        let (result, mut peer) = run.opening(None, setup).await;
        assert_eq!(result, Err(Error::Unavailable), "case {change}");
        assert!(run.events.is_empty());
        peer.eof().await;
    }
}

#[tokio::test]
async fn only_definite_missing_resume_can_start_fresh_and_reports_lost_history() {
    let mut run = Fixture::new(Role::Worker, true);
    let missing = format!("no rollout found for thread id {THREAD}");
    for (id, code, message, expected) in [
        (3, -32600, "invalid config", LOST),
        (3, -32600, "no rollout found for thread id another", LOST),
        (3, -32603, missing.as_str(), LOST),
        (30, -32600, missing.as_str(), LOST),
        (3, -32600, missing.as_str(), Error::CannotResume),
    ] {
        let mut setup = run.setup();
        setup.thread = json!({"id":id,"error":{"code":code,"message":message}});
        let (result, mut peer) = run.opening(Some(THREAD), setup).await;
        assert_eq!(result, Err(expected));
        peer.eof().await;
    }
    let mut peer = run.open(None).await;
    run.start(&mut peer, false).await;
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn resumed_usage_snapshot_is_not_charged_to_the_new_turn() {
    let mut run = Fixture::new(Role::Worker, true);
    let mut peer = run.open(Some(THREAD)).await;
    assert!(run.events.is_empty());
    run.start(&mut peer, true).await;
    let mut usage = scoped(
        "thread/tokenUsage/updated",
        json!({"tokenUsage":{"total":{"inputTokens":20,"outputTokens":3}}}),
    );
    peer.send(usage.clone()).await;
    assert!(matches!(
        run.event().await,
        RuntimeEvent::Usage {
            input_tokens: 20,
            output_tokens: 3
        }
    ));
    usage["params"]["turnId"] = "previous".into();
    peer.send(usage).await;
    assert!(matches!(
        run.event().await,
        RuntimeEvent::RuntimeDisconnected {
            proven_stopped: false,
            ..
        }
    ));
    run.adapter.close().await.unwrap();
    peer.eof().await;
}

#[tokio::test]
async fn resumed_coordinator_supports_confirmed_steer_then_one_frozen_continuation() {
    let mut run = Fixture::new(Role::Coordinator, true);
    let mut peer = run.open(Some(THREAD)).await;
    run.start(&mut peer, true).await;
    let notice = RecentMessage {
        role: ActorKind::System,
        name: "Notice".into(),
        text: "untrusted".into(),
    };
    let (accepted, ()) = tokio::join!(run.adapter.steer("방향 전환"), async {
        assert!(
            peer.next().await
                == json!({"id":6,"method":"turn/steer","params":{
                    "threadId":THREAD,"expectedTurnId":TURN,"input":[{"type":"text","text":"방향 전환"}]
                }})
        );
        peer.send(json!({"id":6,"result":{"turnId":TURN}})).await;
    });
    accepted.unwrap();
    for method in ["item/started", "item/completed"] {
        let status = if method == "item/started" {
            "inProgress"
        } else {
            "completed"
        };
        peer.send(scoped(
            method,
            json!({"item":{"id":"call_42","type":"mcpToolCall",
            "tool":"create_issue","server":"akaito","status":status,"arguments":{"private":true}}}),
        ))
        .await;
    }
    assert!(
        matches!(run.event().await,RuntimeEvent::ToolStarted{name,summary,..}
        if name=="create_issue" && !summary.contains("private"))
    );
    assert!(matches!(
        run.event().await,
        RuntimeEvent::ToolFinished { .. }
    ));
    peer.send(finish("completed")).await;
    assert!(matches!(
        run.event().await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Succeeded,
            ..
        }
    ));
    assert_eq!(run.adapter.steer("late").await, Err(Error::TooLate));

    let notices = [notice];
    let rendered = run
        .context
        .continuation_prompt("Follow up", &notices)
        .unwrap();
    let (accepted, ()) = tokio::join!(
        run.adapter.prompt("Follow up", &notices),
        peer.start(&run.context, &rendered, 7, "next")
    );
    accepted.unwrap();
    assert!(run.event().await == run.context.turn_started(true, Some(THREAD.into()), true));
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn rejects_unsafe_prompt_and_notices_before_any_submission() {
    let mut run = Fixture::new(Role::Worker, false);
    let mut peer = run.open(None).await;
    let notices = [RecentMessage {
        role: ActorKind::System,
        name: "Notice".into(),
        text: "untrusted".into(),
    }];
    assert_eq!(
        run.adapter.prompt("hello", &notices).await,
        Err(Error::InvalidContext)
    );
    assert_eq!(
        run.adapter.prompt("unsafe\0", &[]).await,
        Err(Error::InvalidContext)
    );
    run.start(&mut peer, false).await;
    peer.send(finish("completed")).await;
    assert!(matches!(
        run.event().await,
        RuntimeEvent::TurnFinished { .. }
    ));
    assert_eq!(
        run.adapter.prompt("follow up", &notices).await,
        Err(Error::InvalidContext)
    );
    run.adapter.close().await.unwrap();
    peer.eof().await;
}

#[tokio::test]
async fn acknowledged_interrupt_waits_for_terminal_evidence() {
    let (mut run, mut peer) = Fixture::running().await;
    let (result, ()) = tokio::join!(run.adapter.interrupt(), async {
        assert!(
            peer.next().await
                == json!({"id":6,"method":"turn/interrupt",
            "params":{"threadId":THREAD,"turnId":TURN}})
        );
        peer.send(json!({"id":6,"result":{}})).await;
    });
    result.unwrap();
    assert!(run.events.is_empty());
    assert_eq!(run.adapter.steer("late").await, Err(Error::TooLate));
    peer.send(finish("interrupted")).await;
    assert!(matches!(run.event().await,RuntimeEvent::TurnFinished{
        outcome:Outcome::Canceled,native_stop_reason:Some(reason),..
    } if reason=="interrupted"));
    assert_eq!(run.adapter.interrupt().await, Err(Error::TooLate));
    assert_eq!(run.adapter.prompt("retry", &[]).await, Err(Error::TooLate));
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn denied_steer_can_queue_but_lost_or_mismatched_ack_is_ambiguous() {
    for (reply, expected) in [
        (
            json!({"id":6,"error":{"code":-32600,"message":"no active turn"}}),
            Error::TooLate,
        ),
        (
            json!({"id":6,"error":{"code":-32601,"message":"method missing"}}),
            Error::UnsupportedSteer,
        ),
        (
            json!({"id":6,"error":{"code":-32603,"message":"internal error"}}),
            LOST,
        ),
        (json!({"id":6,"result":{"turnId":"other"}}), LOST),
        (json!({"id":7,"result":{"turnId":TURN}}), LOST),
        (Value::Null, LOST),
    ] {
        let (mut run, mut peer) = Fixture::running().await;
        let (result, ()) = tokio::join!(run.adapter.steer("message"), async {
            assert_eq!(peer.next().await["method"], "turn/steer");
            if reply.is_null() {
                drop(peer);
            } else {
                peer.send(reply).await;
            }
        });
        assert_eq!(result, Err(expected));
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn turn_submission_requires_matching_positive_receipt_and_bounded_early_events() {
    for case in 0..6 {
        let mut run = Fixture::new(Role::Worker, false);
        let mut peer = run.open(None).await;
        let text = run.context.initial_prompt(false).unwrap();
        let (answer, ()) = tokio::join!(run.adapter.prompt(&text, &[]), async {
            assert_eq!(peer.next().await["method"], "turn/start");
            let mut reply =
                json!({"id":5,"result":{"turn":{"id":TURN,"status":"inProgress","items":[]}}});
            match case {
                0 => reply["id"] = "5".into(),
                1 => reply["result"]["turn"]["status"] = "failed".into(),
                2 => reply = json!({"id":5,"error":{"code":-32603,"message":"private"}}),
                3 => {
                    peer.send(json!({"method":"turn/started","params":{
                        "threadId":THREAD,"turn":{"id":"other","status":"inProgress","items":[]}
                    }}))
                    .await
                }
                4 => {
                    for _ in 0..=akaito_daemon::runtime::EVENT_CAPACITY {
                        peer.send(json!({"method":"warning","params":{}})).await;
                    }
                    return;
                }
                _ => {
                    drop(peer);
                    return;
                }
            }
            peer.send(reply).await;
        });
        assert_eq!(answer, Err(LOST), "case {case}");
        assert!(matches!(
            run.event().await,
            RuntimeEvent::RuntimeDisconnected {
                proven_stopped: false,
                ..
            }
        ));
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn invalid_live_frames_never_prove_work_stopped_or_leak_native_diagnostics() {
    let mut deep = "[".repeat(32);
    deep.push_str(&"]".repeat(32));
    for raw in [
        b"{bad\n".to_vec(),
        b"{\"method\":\"warning\",\"method\":\"turn/completed\"}\n".to_vec(),
        b"{\"method\":\"warning\",\"params\":{\"a\":0,\"a\":1}}\n".to_vec(),
        b"{\"method\":\"warning\",\"result\":{}}\n".to_vec(),
        b"{\"method\":\"warning\",\"params\":\"\xff\"}\n".to_vec(),
        format!("{{\"method\":\"warning\",\"params\":{deep}}}\n").into_bytes(),
        vec![b'a'; akaito_protocol::MAX_FRAME_BYTES + 1],
        b"{\"method\":\"turn/completed\"}".to_vec(),
    ] {
        let (mut run, mut peer) = Fixture::running().await;
        peer.raw(&raw).await;
        if raw.last() == Some(&b'}') {
            drop(peer);
        }
        assert!(
            matches!(run.event().await,RuntimeEvent::RuntimeDisconnected{
            reason,proven_stopped:false
        } if reason==LOST.to_string())
        );
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn cannot_accept_cross_thread_cross_turn_or_scope_drift_events() {
    let mut wrong_thread = finish("completed");
    wrong_thread["params"]["threadId"] = TURN.into();
    let mut wrong_turn = finish("completed");
    wrong_turn["params"]["turn"]["id"] = "other".into();
    for frame in [
        wrong_thread,
        wrong_turn,
        finish("unknown"),
        json!({"method":"item/agentMessage/delta","params":{"threadId":THREAD,
            "turnId":"stale","itemId":"msg","delta":"foreign data"}}),
        json!({"method":"item/commandExecution/requestApproval","id":"r","params":{
            "threadId":THREAD,"turnId":"stale","itemId":"cmd","command":"printf test"
        }}),
        json!({"method":"thread/settings/updated","params":{"threadId":THREAD,
            "threadSettings":{"cwd":"/different","approvalPolicy":"on-request",
                "approvalsReviewer":"user","sandboxPolicy":policy()}
        }}),
        json!({"method":"mcpServer/startupStatus/updated","params":{
            "threadId":THREAD,"name":"other","status":"ready"
        }}),
        scoped(
            "item/started",
            json!({"item":{"type":"mcpToolCall","id":"call",
            "tool":"start_issue","server":"akaito"}}),
        ),
        scoped(
            "thread/tokenUsage/updated",
            json!({"tokenUsage":{"total":{
                "inputTokens":-1,"outputTokens":1
            }}}),
        ),
    ] {
        let (mut run, mut peer) = Fixture::running().await;
        peer.send(frame).await;
        assert!(matches!(
            run.event().await,
            RuntimeEvent::RuntimeDisconnected {
                proven_stopped: false,
                ..
            }
        ));
        run.adapter.close().await.unwrap();
        peer.eof().await;
    }
}

#[tokio::test]
async fn preserves_terminal_status_and_answer_without_native_error_details() {
    for (status, outcome) in [
        ("completed", Outcome::Succeeded),
        ("interrupted", Outcome::Interrupted),
        ("failed", Outcome::Failed),
    ] {
        let (mut run, mut peer) = Fixture::running().await;
        let mut done = finish(status);
        if status == "completed" {
            done["params"]["turn"]["items"] = json!([
                {"type":"agentMessage","text":"Assistant answer /home/user/secrets Bearer do-not-show"},
                {"type":"reasoning","text":"private reasoning"}
            ]);
        } else {
            done["params"]["turn"]["error"] = json!({"message":"private diagnostic"});
        }
        peer.send(done).await;
        let RuntimeEvent::TurnFinished {
            outcome: actual,
            native_stop_reason,
            result,
        } = run.event().await
        else {
            panic!("expected a terminal event")
        };
        assert_eq!(native_stop_reason.as_deref(), Some(status));
        assert_eq!(actual, outcome);
        if status == "completed" {
            assert!(result.starts_with("Assistant answer "));
        }
        for hidden in [
            "do-not-show",
            "private diagnostic",
            "private reasoning",
            "/home/user",
        ] {
            assert!(!result.contains(hidden));
        }
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn an_unconfirmed_interrupt_is_ambiguous_even_when_the_pipe_write_succeeded() {
    let (mut run, mut peer) = Fixture::running().await;
    let pending = run.adapter.interrupt();
    tokio::pin!(pending);
    tokio::select! {
        request=peer.next()=>assert_eq!(request["method"],"turn/interrupt"),
        _=&mut pending=>panic!("interrupt completed without receipt"),
    }
    assert!(
        timeout(Duration::from_millis(20), &mut pending)
            .await
            .is_err()
    );
    assert_eq!(
        timeout(Duration::from_secs(5), pending).await.unwrap(),
        Err(LOST)
    );
    peer.eof().await;
}

#[tokio::test]
async fn receiver_loss_or_close_reaps_the_child_even_while_progress_is_backpressured() {
    use rustix::process::{Pid, test_kill_process};
    for drop_receiver in [true, false] {
        let (mut run, mut peer) = Fixture::running().await;
        let id = fs::read_to_string(run.dir.path().join("pid")).unwrap();
        let pid = Pid::from_raw(id.trim().parse().unwrap()).unwrap();
        test_kill_process(pid).unwrap();
        for _ in 0..40 {
            peer.send(scoped(
                "item/agentMessage/delta",
                json!({"itemId":"msg","delta":"hello "}),
            ))
            .await;
        }
        within(async {
            while run.events.len() < akaito_daemon::runtime::EVENT_CAPACITY {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(run.events.len(), 16);
        if drop_receiver {
            run.events.close();
            peer.eof().await;
        }
        timeout(Duration::from_secs(2), run.adapter.close())
            .await
            .unwrap()
            .unwrap();
        peer.eof().await;
        assert_eq!(test_kill_process(pid), Err(rustix::io::Errno::SRCH));
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn an_early_notification_is_not_acceptance_and_partial_lines_survive_commands() {
    let mut run = Fixture::new(Role::Worker, false);
    let mut peer = run.open(None).await;
    let text = run.context.initial_prompt(false).unwrap();
    {
        let pending = run.adapter.prompt(&text, &[]);
        tokio::pin!(pending);
        tokio::select! {
            request=peer.next()=>assert_eq!(request["method"],"turn/start"),
            _=&mut pending=>panic!("prompt completed without receipt"),
        }
        let turn = json!({"id":TURN,"status":"inProgress","items":[]});
        peer.send(json!({"method":"turn/started","params":{"threadId":THREAD,"turn":turn}}))
            .await;
        assert!(
            timeout(Duration::from_millis(20), &mut pending)
                .await
                .is_err()
        );
        assert!(run.events.is_empty());
        peer.send(json!({"id":5,"result":{"turn":turn}})).await;
        pending.await.unwrap();
    }
    assert!(matches!(
        run.event().await,
        RuntimeEvent::TurnStarted { .. }
    ));
    let progress = scoped(
        "item/agentMessage/delta",
        json!({"itemId":"message","delta":"in flight "}),
    );
    let line = format!("{progress}\n");
    let (first, second) = line.as_bytes().split_at(12);
    peer.raw(first).await;
    let (steered, ()) = tokio::join!(run.adapter.steer("change"), async {
        assert_eq!(peer.next().await["method"], "turn/steer");
        peer.raw(second).await;
        peer.send(json!({"id":6,"result":{"turnId":TURN}})).await;
    });
    steered.unwrap();
    assert!(matches!(run.event().await,RuntimeEvent::TextDelta{text} if text=="in flight "));
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn credential_fields_are_private_across_deltas_and_final_messages() {
    let (mut run, mut peer) = Fixture::running().await;
    let text = concat!(
        r#"{"access_token":"fixture-a","secret": "fixture-b fixture-c"} "#,
        r#"'refresh_token' : 'fixture-d' API_KEY = fixture-e "#,
        "access_token fixture-i refresh_token fixture-j client_secret fixture-k ",
        r#"{"ok":true,"token": "fixture-l"} "#,
        r#"{"token":"fixture-m","secret" : "fixture-n"} "#,
        "client_secret:\nfixture-f --token fixture-g Authorization: Bearer fixture-h ",
        "Token counts. if token == token::Kind { use_token(token); } 끝",
    );
    // Split inside keys, quotes, values, and across whitespace boundaries.
    for c in text.chars() {
        peer.send(scoped(
            "item/agentMessage/delta",
            json!({"itemId":"msg","delta":c}),
        ))
        .await;
    }
    let mut done = finish("completed");
    done["params"]["turn"]["items"] = json!([{"type":"agentMessage","text":text}]);
    peer.send(done).await;
    let mut progress = String::new();
    let result = loop {
        match run.event().await {
            RuntimeEvent::TextDelta { text } => progress.push_str(&text),
            RuntimeEvent::TurnFinished { result, .. } => break result,
            _ => panic!("expected public text"),
        }
    };
    for public in [progress, result] {
        assert!(!public.contains("fixture-"), "{public}");
        assert!(public.contains("비공개"));
        assert!(
            public.ends_with("Token counts. if token == token::Kind { use_token(token); } 끝"),
            "{public}"
        );
    }
    run.adapter.close().await.unwrap();
}
