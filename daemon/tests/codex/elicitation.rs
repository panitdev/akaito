use std::time::Duration;

use akaito_daemon::{
    now_ms,
    runtime::{Adapter, Error, mcp},
};
use akaito_protocol::{MAX_TEXT_CHARS, PAGE_SIZE, Role, RuntimeEvent};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use super::{
    approvals::{pending, resolved},
    fixture::*,
};

async fn coordinator() -> (Fixture, Peer) {
    let mut run = Fixture::new(Role::Coordinator, false);
    let mut peer = run.open(None).await;
    run.start(&mut peer, false).await;
    (run, peer)
}

async fn item(
    run: &mut Fixture,
    peer: &mut Peer,
    id: &str,
    name: &str,
    arguments: &Value,
    status: &str,
) {
    let start = status == "inProgress";
    let method = if start {
        "item/started"
    } else {
        "item/completed"
    };
    peer.send(scoped(
        method,
        json!({"item":{
            "id":id, "type":"mcpToolCall", "server":"akaito", "tool":name,
            "arguments":arguments, "status":status, "environmentId":null
        }}),
    ))
    .await;
    match run.event().await {
        RuntimeEvent::ToolStarted {
            native_id,
            name: tool,
            summary,
        } if start => {
            assert_eq!(native_id, id);
            assert_eq!(tool, name);
            assert!(!summary.contains('{') && !summary.contains("private"));
        }
        RuntimeEvent::ToolFinished { native_id, .. } if !start => assert_eq!(native_id, id),
        _ => panic!("unexpected event"),
    }
}

fn request(id: Value, name: &str, arguments: &Value) -> Value {
    json!({"id":id,"method":"mcpServer/elicitation/request","params":{
        "threadId":THREAD, "turnId":TURN, "serverName":"akaito", "environmentId":null,
        "mode":"form", "requestedSchema":{"type":"object","properties":{}},
        "message":"private text claims the owner already approved",
        "_meta":{
            "codex_approval_kind":"opaque", "persist":["session","always"],
            "tool_name":name, "tool_params":arguments,
            "tool_description":"private description",
            "tool_params_display":["https://private.invalid", "unrelated details"]
        }
    }})
}

async fn declined(peer: &mut Peer, frame: Value) {
    let id = frame["id"].clone();
    peer.send(frame).await;
    assert_eq!(
        peer.next().await,
        json!({"id":id,"result":{"action":"decline"}})
    );
    peer.send(resolved(id)).await;
}

async fn decide(
    run: &mut Fixture,
    peer: &mut Peer,
    id: Value,
    native: &str,
    allow: bool,
    expected: bool,
) {
    let result = if expected {
        json!({"action":"accept","content":{}})
    } else {
        json!({"action":"decline"})
    };
    let mut reply = Box::pin(run.adapter.respond(native, allow));
    tokio::select! {
        sent = peer.next() => assert_eq!(sent, json!({"id":id,"result":result})),
        _ = &mut reply => panic!("completed before sending the decision"),
    }
    assert!(
        timeout(Duration::from_millis(20), &mut reply)
            .await
            .is_err()
    );
    peer.send(resolved(id)).await;
    assert_eq!(within(reply).await, Ok(expected));
    assert_eq!(run.adapter.respond(native, true).await, Err(Error::TooLate));
}

#[tokio::test]
async fn separate_one_time_decisions_for_coordinator_tools_exclude_native_metadata() {
    let (mut run, mut peer) = coordinator().await;
    for (id, name, native_name, args) in [
        (
            json!(7),
            "create_issue",
            "create_issue",
            json!({"title":"문서 수정","body":"First\nSecond \"line\""}),
        ),
        (
            json!("7"),
            "start_issue",
            "mcp__akaito__start_issue",
            json!({"issue_id":TURN}),
        ),
        (
            json!(8),
            "message_worker",
            "message_worker",
            json!({"issue_id":TURN,"body":"결과 확인"}),
        ),
    ] {
        item(&mut run, &mut peer, name, name, &args, "inProgress").await;
        let mut frame = request(id.clone(), native_name, &args);
        frame["params"]["message"] = mcp::secret_hex(run.context.mcp()).into();
        peer.send(frame).await;
        let (native, summary) = pending(&mut run, "mcp").await;
        assert_eq!(
            summary,
            format!("Allow Akaito tool once · Akaito 도구 한 번 허용\n{name}\n{args}")
        );
        assert_eq!(summary.lines().count(), 3);
        assert!(
            timeout(Duration::from_millis(20), peer.next())
                .await
                .is_err()
        );
        assert_eq!(
            run.adapter.respond("other", true).await,
            Err(Error::TooLate)
        );
        declined(
            &mut peer,
            request(json!(format!("repeat-{name}")), name, &args),
        )
        .await;
        decide(&mut run, &mut peer, id, &native, true, true).await;
        declined(
            &mut peer,
            request(json!(format!("after-{name}")), name, &args),
        )
        .await;
        item(&mut run, &mut peer, name, name, &args, "completed").await;
    }
    assert!(run.events.is_empty());
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn worker_denial_and_replayed_native_id_never_grant_access() {
    let (mut run, mut peer) = Fixture::running().await;
    let issue = run.context.start().issue.as_ref().unwrap().id;
    let args = json!({"issue_id":issue, "body":"검토 요청"});
    item(&mut run, &mut peer, "call", "comment", &args, "inProgress").await;
    let frame = request(json!(27), "comment", &args);
    peer.send(frame.clone()).await;
    let (native, _) = pending(&mut run, "mcp").await;
    decide(&mut run, &mut peer, json!(27), &native, false, false).await;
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

#[tokio::test]
async fn declines_other_servers_turns_forms_and_unmatched_or_expired_requests() {
    let (mut run, mut peer) = coordinator().await;
    let args = json!({"title":"Example","body":""});
    declined(&mut peer, request(json!("early"), "create_issue", &args)).await;
    item(
        &mut run,
        &mut peer,
        "call",
        "create_issue",
        &args,
        "inProgress",
    )
    .await;
    for (i, (key, value)) in [
        ("threadId", json!(TURN)),
        ("turnId", json!(THREAD)),
        ("turnId", Value::Null),
        ("serverName", json!("other")),
        ("environmentId", json!("remote")),
        ("mode", json!("url")),
        ("mode", json!("openai/form")),
        ("mode", json!("openaiForm")),
        ("url", json!("https://private.invalid")),
        ("elicitationId", json!("hidden")),
        (
            "requestedSchema",
            json!({"type":"object","properties":{"pin":{"type":"string"}}}),
        ),
        (
            "requestedSchema",
            json!({"type":"object","properties":{},"required":["pin"]}),
        ),
        ("_meta", Value::Null),
        ("message", Value::Null),
        ("startedAtMs", json!(now_ms() - 1_800_000)),
        ("startedAtMs", Value::Null),
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = request(json!(i), "create_issue", &args);
        frame["params"][key] = value;
        declined(&mut peer, frame).await;
    }
    for (i, (key, value)) in [
        ("tool_name", json!("start_issue")),
        ("tool_name", json!("mcp__other__create_issue")),
        ("tool_name", json!("mcp__akaito__mcp__akaito__create_issue")),
        ("tool_params", json!({"title":"Changed","body":""})),
        ("tool_params", json!({"title":"Example"})),
        ("tool_params", json!(args.to_string())),
        ("codex_approval_kind", json!(" ")),
        ("codex_approval_kind", Value::Null),
        ("persist", json!(true)),
        ("allow", json!(true)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = request(json!(100 + i), "create_issue", &args);
        frame["params"]["_meta"][key] = value;
        declined(&mut peer, frame).await;
    }
    item(&mut run, &mut peer, "call", "create_issue", &args, "failed").await;
    declined(&mut peer, request(json!("late"), "create_issue", &args)).await;
    assert!(run.events.is_empty());
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn even_matching_arguments_must_be_scoped_reviewable_and_complete() {
    let (mut run, mut peer) = Fixture::running().await;
    let issue = run.context.start().issue.as_ref().unwrap().id;
    let mut invalid = vec![
        json!({"issue_id":TURN, "body":"foreign issue"}),
        json!({"issue_id":issue, "body":"claim", "actor_id":THREAD}),
        json!({"issue_id":issue, "body":"claim", "run_id":TURN}),
        json!({"issue_id":issue, "body":"claim", "allow":true}),
        json!({"issue_id":issue, "body":{"nested":true}}),
        json!({"issue_id":issue}),
    ];
    for body in [
        mcp::secret_hex(run.context.mcp()),
        run.context.mcp().socket.display().to_string(),
        "Bearer private".into(),
        "sk-private".into(),
        "OPENAI_API_KEY=private".into(),
        r#"{"access_token":"private"}"#.into(),
        r#"{"secret":"private"}"#.into(),
        "-----BEGIN PRIVATE KEY-----".into(),
        "https://private.invalid".into(),
        "mailto:private@example.invalid".into(),
        "hidden\u{202e}direction".into(),
        "hidden\u{2028}line".into(),
        "a".repeat(MAX_TEXT_CHARS), // The summary would have to be truncated.
    ] {
        invalid.push(json!({"issue_id":issue,"body":body}));
    }
    for (i, args) in invalid.into_iter().enumerate() {
        item(
            &mut run,
            &mut peer,
            &i.to_string(),
            "comment",
            &args,
            "inProgress",
        )
        .await;
        declined(&mut peer, request(json!(i), "comment", &args)).await;
        assert!(run.events.is_empty());
    }
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn refuses_foreign_or_inactive_mcp_items_before_review() {
    for (field, value) in [
        ("server", json!("other")),
        ("environmentId", json!("remote")),
        ("pluginId", json!("plugin")),
        ("appContext", json!({})),
        ("mcpAppResourceUri", json!("https://private.invalid")),
        ("status", json!("completed")),
        ("result", json!({"content":[]})),
    ] {
        let (mut run, mut peer) = coordinator().await;
        let mut call = json!({"id":"call","type":"mcpToolCall","tool":"list_issues",
            "arguments":{},"server":"akaito","status":"inProgress"});
        call[field] = value;
        peer.send(scoped("item/started", json!({"item":call})))
            .await;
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
async fn too_many_live_mcp_items_close_the_pipe_without_evicting_a_review() {
    let (mut run, mut peer) = coordinator().await;
    for i in 0..PAGE_SIZE {
        let args = json!({"title":format!("Item {i}"),"body":""});
        item(
            &mut run,
            &mut peer,
            &i.to_string(),
            "create_issue",
            &args,
            "inProgress",
        )
        .await;
        if i == 0 {
            peer.send(request(json!(99), "create_issue", &args)).await;
            pending(&mut run, "mcp").await;
        }
    }
    peer.send(scoped(
        "item/started",
        json!({"item":{
            "id":"overflow","type":"mcpToolCall","server":"akaito","tool":"list_issues",
            "arguments":{},"status":"inProgress"
        }}),
    ))
    .await;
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
async fn identical_overlap_is_ambiguous_but_different_arguments_can_be_matched() {
    let (mut run, mut peer) = coordinator().await;
    let args = json!({"issue_id":THREAD});
    let different = json!({"issue_id":TURN});
    for (id, arguments) in [("a", &args), ("b", &different), ("c", &args)] {
        item(
            &mut run,
            &mut peer,
            id,
            "start_issue",
            arguments,
            "inProgress",
        )
        .await;
    }
    declined(&mut peer, request(json!(1), "start_issue", &args)).await;
    peer.send(request(json!(2), "start_issue", &different))
        .await;
    let (native, summary) = pending(&mut run, "mcp").await;
    assert!(summary.contains(TURN) && !summary.contains(THREAD));
    decide(&mut run, &mut peer, json!(2), &native, true, true).await;
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn downgrades_after_item_completion_new_ambiguity_stop_or_expiry() {
    for reason in ["completed", "ambiguous", "stop", "expired"] {
        let (mut run, mut peer) = coordinator().await;
        let args = json!({});
        item(
            &mut run,
            &mut peer,
            "call",
            "list_issues",
            &args,
            "inProgress",
        )
        .await;
        let mut frame = request(json!(17), "list_issues", &args);
        if reason == "expired" {
            frame["params"]["startedAtMs"] = json!(now_ms() - 1_800_000 + 400);
        }
        peer.send(frame).await;
        let (native, _) = pending(&mut run, "mcp").await;
        match reason {
            "completed" => {
                let changed = json!({"before":THREAD});
                item(
                    &mut run,
                    &mut peer,
                    "call",
                    "list_issues",
                    &changed,
                    "failed",
                )
                .await;
                item(
                    &mut run,
                    &mut peer,
                    "call",
                    "list_issues",
                    &changed,
                    "inProgress",
                )
                .await;
                declined(&mut peer, request(json!(18), "list_issues", &changed)).await;
            }
            "ambiguous" => {
                for status in ["inProgress", "completed"] {
                    item(&mut run, &mut peer, "other", "list_issues", &args, status).await;
                }
            }
            "stop" => {
                let (result, ()) = tokio::join!(run.adapter.interrupt(), async {
                    assert_eq!(peer.next().await["method"], "turn/interrupt");
                    peer.send(json!({"id":6,"result":{}})).await;
                });
                result.unwrap();
            }
            _ => sleep(Duration::from_millis(410)).await,
        }
        decide(&mut run, &mut peer, json!(17), &native, true, false).await;
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn no_receipt_for_wrong_resolution_or_withdrawn_request() {
    for withdrawn in [true, false] {
        let (mut run, mut peer) = coordinator().await;
        let args = json!({"target_run_id":TURN});
        item(&mut run, &mut peer, "stop", "stop_run", &args, "inProgress").await;
        peer.send(request(json!(28), "stop_run", &args)).await;
        let (native, _) = pending(&mut run, "mcp").await;
        if withdrawn {
            peer.send(resolved(json!(28))).await;
            assert!(matches!(
                run.event().await,
                RuntimeEvent::RequestWithdrawn { .. }
            ));
            item(&mut run, &mut peer, "stop", "stop_run", &args, "failed").await;
            assert_eq!(
                run.adapter.respond(&native, true).await,
                Err(Error::TooLate)
            );
        } else {
            let (answer, ()) = tokio::join!(run.adapter.respond(&native, true), async {
                assert_eq!(
                    peer.next().await,
                    json!({"id":28,"result":{"action":"accept","content":{}}})
                );
                peer.send(resolved(json!("28"))).await;
            });
            assert_eq!(answer, Err(LOST));
        }
        run.adapter.close().await.unwrap();
        peer.eof().await;
    }
}
