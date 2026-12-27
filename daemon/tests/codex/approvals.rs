use std::time::Duration;

use akaito_daemon::{
    now_ms,
    runtime::{Adapter, Error, mcp},
};
use akaito_protocol::RuntimeEvent;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use super::fixture::*;

fn command(run: &Fixture, id: Value) -> Value {
    json!({"id":id,"method":"item/commandExecution/requestApproval","params":{
        "threadId":THREAD,"turnId":TURN,"itemId":"cmd","startedAtMs":now_ms(),
        "cwd":run.context.cwd(),"command":"/bin/sh -lc 'printf akaito-denial'",
        "reason":"Allow a check? 확인을 허용할까요?",
        "proposedExecpolicyAmendment":["printf"],
    }})
}

pub(super) fn resolved(id: Value) -> Value {
    json!({"method":"serverRequest/resolved","params":{"threadId":THREAD,"requestId":id}})
}

fn file(id: i64) -> Value {
    json!({"id":id,"method":"item/fileChange/requestApproval","params":{
        "threadId":THREAD,"turnId":TURN,"itemId":"patch","startedAtMs":now_ms(),
    }})
}

pub(super) async fn pending(run: &mut Fixture, kind: &str) -> (String, String) {
    let RuntimeEvent::RequestPending {
        native_id,
        approval_id,
        kind: actual,
        summary,
        expires_at,
    } = run.event().await
    else {
        panic!("missing approval")
    };
    assert!(!approval_id.is_nil() && expires_at > 0 && expires_at <= now_ms() + 1_800_000);
    assert_eq!(actual, kind);
    assert!(!summary.contains(run.context.cwd().to_str().unwrap()));
    assert!(!summary.contains(&mcp::secret_hex(run.context.mcp())));
    (native_id, summary)
}

async fn verify_decision(
    run: &mut Fixture,
    peer: &mut Peer,
    native: &str,
    id: Value,
    allow: bool,
    expected: bool,
) {
    let mut reply = Box::pin(run.adapter.respond(native, allow));
    let decision = if expected { "accept" } else { "decline" };
    tokio::select! {
        sent=peer.next()=>assert!(sent==json!({"id":id,"result":{"decision":decision}})),
        _=&mut reply=>panic!("completed without native response"),
    }
    // The pipe write alone cannot acknowledge an Akaito decision.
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
async fn human_decisions_apply_once_and_only_to_the_exact_typed_request_id() {
    let (mut run, mut peer) = Fixture::running().await;
    peer.send(command(&run, json!(7))).await;
    peer.send(command(&run, json!("7"))).await;
    let (first, summary) = pending(&mut run, "command").await;
    let (second, _) = pending(&mut run, "command").await;
    assert_ne!(first, second);
    assert!(
        summary.contains("printf akaito-denial")
            && summary.contains("샌드박스")
            && summary.contains("Allow a check?")
    );
    assert!(!summary.contains("/bin"));
    assert_eq!(
        run.adapter.respond("unrelated", true).await,
        Err(Error::TooLate)
    );
    verify_decision(&mut run, &mut peer, &second, json!("7"), false, false).await;
    verify_decision(&mut run, &mut peer, &first, json!(7), true, true).await;
    // Reusing a native request ID must not issue a second capability.
    peer.send(command(&run, json!(7))).await;
    assert!(matches!(
        run.event().await,
        RuntimeEvent::RuntimeDisconnected {
            proven_stopped: false,
            ..
        }
    ));
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn file_review_uses_only_scoped_target_names_and_never_follows_changed_patch() {
    for changed in [false, true] {
        let (mut run, mut peer) = Fixture::running().await;
        let changes = json!([
            {"kind":{"type":"add"},"path":run.context.cwd().join("src/main.rs"),"diff":"private patch"},
            {"kind":{"type":"update","move_path":"new.txt"},"path":"old.txt","diff":"private patch"},
        ]);
        peer.send(scoped(
            "item/started",
            json!({"item":{
                "type":"fileChange","id":"patch","status":"inProgress","changes":changes
            }}),
        ))
        .await;
        assert!(
            matches!(run.event().await,RuntimeEvent::ToolStarted{name,..} if name=="apply_patch")
        );
        peer.send(file(11)).await;
        let (id, summary) = pending(&mut run, "file").await;
        assert!(summary.contains("src/main.rs") && summary.contains("old.txt → new.txt"));
        assert!(!summary.contains("private patch"));
        if changed {
            peer.send(scoped(
                "item/fileChange/patchUpdated",
                json!({"itemId":"patch","changes":changes}),
            ))
            .await;
            assert!(matches!(
                run.event().await,
                RuntimeEvent::ToolUpdated { .. }
            ));
        }
        verify_decision(&mut run, &mut peer, &id, json!(11), true, !changed).await;
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn declines_expired_hidden_unscoped_incomplete_and_unsupported_actions() {
    let (mut run, mut peer) = Fixture::running().await;
    let secret = mcp::secret_hex(run.context.mcp());
    for (index, (field, value)) in [
        ("command", Value::Null),
        ("command", json!(secret)),
        ("command", json!("printf /home/user/private")),
        ("command", json!("x\nnext")),
        ("command", json!("a".repeat(17000))),
        ("command", json!("hidden\u{202e}txt")),
        ("kind", json!("writeStdin")),
        ("cwd", json!("/elsewhere")),
        ("networkApprovalContext", json!({"host":"example.invalid"})),
        ("startedAtMs", json!(now_ms() - 1_800_000)),
        ("startedAtMs", Value::Null),
    ]
    .into_iter()
    .enumerate()
    {
        let mut request = command(&run, json!(index));
        request["params"][field] = value;
        peer.send(request).await;
        assert!(peer.next().await == json!({"id":index,"result":{"decision":"decline"}}));
        peer.send(resolved(json!(index))).await;
    }
    // Missing targets and grants covering a whole root are both unsafe.
    for id in 50..52 {
        let mut request = file(id);
        if id == 51 {
            request["params"]["grantRoot"] = json!("/");
        }
        peer.send(request).await;
        assert!(peer.next().await == json!({"id":id,"result":{"decision":"decline"}}));
    }
    for (method, result) in [
        (
            "item/permissions/requestApproval",
            json!({"permissions":{},"scope":"turn"}),
        ),
        ("mcpServer/elicitation/request", json!({"action":"decline"})),
        ("item/tool/requestUserInput", json!({"answers":{}})),
        ("execCommandApproval", json!({"decision":"abort"})),
    ] {
        let id = method.replace('/', "-");
        peer.send(json!({"id":id,"method":method,"params":{}}))
            .await;
        assert!(peer.next().await == json!({"id":id,"result":result}));
    }
    peer.send(json!({"id":77,"method":"account/chatgptAuthTokens/refresh","params":{}}))
        .await;
    let unavailable = peer.next().await;
    assert!(unavailable["id"] == 77 && unavailable["error"]["code"] == -32601);
    assert!(run.events.is_empty());
    run.adapter.close().await.unwrap();
}

#[tokio::test]
async fn downgrades_a_grant_on_expiry_or_after_stop() {
    for stop in [true, false] {
        let (mut run, mut peer) = Fixture::running().await;
        let mut request = command(&run, json!(11));
        if !stop {
            request["params"]["startedAtMs"] = json!(now_ms() - 1_800_000 + 400);
        }
        peer.send(request).await;
        let (id, _) = pending(&mut run, "command").await;
        if stop {
            let (result, ()) = tokio::join!(run.adapter.interrupt(), async {
                assert_eq!(peer.next().await["method"], "turn/interrupt");
                peer.send(json!({"id":6,"result":{}})).await;
            });
            result.unwrap();
        } else {
            sleep(Duration::from_millis(410)).await;
        }
        verify_decision(&mut run, &mut peer, &id, json!(11), true, false).await;
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn wrong_or_missing_resolution_never_confirms_delivery() {
    for mode in 0..4 {
        let (mut run, mut peer) = Fixture::running().await;
        peer.send(command(&run, json!(37))).await;
        let (native, _) = pending(&mut run, "command").await;
        let (answer, ()) = tokio::join!(run.adapter.respond(&native, false), async {
            assert!(peer.next().await == json!({"id":37,"result":{"decision":"decline"}}));
            match mode {
                0 => drop(peer),
                1 => peer.send(resolved(json!("37"))).await,
                2 => {
                    let mut other = resolved(json!(37));
                    other["params"]["threadId"] = TURN.into();
                    peer.send(other).await;
                }
                _ => peer.send(finish("interrupted")).await,
            }
        });
        assert_eq!(answer, Err(if mode == 3 { Error::TooLate } else { LOST }));
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn withdrawn_approval_cannot_be_answered() {
    let (mut run, mut peer) = Fixture::running().await;
    peer.send(command(&run, json!(27))).await;
    let (native, _) = pending(&mut run, "command").await;
    peer.send(resolved(json!(27))).await;
    assert!(matches!(
        run.event().await,
        RuntimeEvent::RequestWithdrawn { .. }
    ));
    // A later event proves the withdrawal has been processed.
    peer.send(scoped(
        "item/agentMessage/delta",
        json!({"itemId":"msg","delta":"done "}),
    ))
    .await;
    assert!(matches!(run.event().await, RuntimeEvent::TextDelta { .. }));
    assert_eq!(
        run.adapter.respond(&native, true).await,
        Err(Error::TooLate)
    );
    run.adapter.close().await.unwrap();
    peer.eof().await;
}

#[tokio::test]
async fn stop_fences_an_enqueued_grant_but_preserves_a_written_one() {
    for before_write in [true, false] {
        let (mut run, mut peer) = Fixture::running().await;
        peer.send(command(&run, json!(31))).await;
        let (native, _) = pending(&mut run, "command").await;
        {
            // Hold the adapter on a full event channel. The current-thread
            // executor cannot run it during the single poll that enqueues Allow.
            for _ in 0..=akaito_daemon::runtime::EVENT_CAPACITY {
                peer.send(scoped(
                    "item/agentMessage/delta",
                    json!({"itemId":"msg","delta":"ok "}),
                ))
                .await;
            }
            within(async {
                while run.events.len() < akaito_daemon::runtime::EVENT_CAPACITY {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            let mut answer = run.adapter.respond(&native, true);
            std::future::poll_fn(|cx| {
                assert!(answer.as_mut().poll(cx).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            if before_write {
                run.context.fence_approvals();
            }
            run.events.recv().await.unwrap();
            let sent = peer.next().await;
            assert_eq!(
                sent["result"]["decision"],
                if before_write { "decline" } else { "accept" }
            );
            if !before_write {
                run.context.fence_approvals();
            }
            peer.send(resolved(json!(31))).await;
            assert_eq!(within(answer).await, Ok(!before_write));
        }
        run.adapter.close().await.unwrap();
    }
}

#[tokio::test]
async fn credential_fields_decline_commands_and_never_appear_in_review_reasons() {
    let (mut run, mut peer) = Fixture::running().await;
    let mut request = command(&run, json!(1));
    request["params"]["command"] = json!(r#"printf '{"access_token":"fixture-cmd"}'"#);
    peer.send(request).await;
    tokio::select! {
        reply = peer.next() => assert_eq!(reply,json!({"id":1,"result":{"decision":"decline"}})),
        _ = run.event() => panic!("unsafe command reached the human reviewer"),
    }
    let mut request = command(&run, json!(2));
    request["params"]["reason"] = json!(r#"{"client_secret" : "fixture-reason"}"#);
    peer.send(request).await;
    let (_, summary) = pending(&mut run, "command").await;
    assert!(
        summary.ends_with("sh -lc 'printf akaito-denial'"),
        "{summary}"
    );
    run.adapter.close().await.unwrap();
}
