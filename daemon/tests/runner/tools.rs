use super::*;

async fn call(rx: &mut mpsc::Receiver<ToolCall>) -> ToolCall {
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .unwrap()
        .unwrap()
}

fn read_reply(f: &Fixture, call: ToolCall) {
    let issue = f.start.issue.as_ref().unwrap().id;
    let department = f.start.department_id;
    call.reply
        .send(Ok(
            json!({"issue":{"id":issue,"department_id":department}}).to_string()
        ))
        .unwrap();
}

#[tokio::test]
async fn actual_mcp_calls_after_allow_and_prompt_wait_for_their_durable_receipts() {
    let f = Fixture::new(Role::Worker).await;
    let (handle, mut calls) = f
        .run(json!({"worker":[
            [approval(60_000), {"type":"read_issue"}, success()],
            [{"type":"comment","body":"확인했습니다."}, success()]
        ]}))
        .await;
    let id = f.start.run_id;
    let issue = f.start.issue.as_ref().unwrap().id;
    let approval_id = f.request().await;
    assert_eq!(f.ack(&handle, 3, false).await, Ack::Stored);
    assert!(handle.try_job(Job::Respond {
        run_id: id,
        approval_id,
        allow: true
    }));
    let first = call(&mut calls).await;
    assert_eq!(first.run_id, id);
    assert_eq!(
        serde_json::from_str::<Value>(&first.payload).unwrap(),
        json!({"tool":"read_issue","issue_id":issue})
    );
    assert!(journal::tool_secret(&f.store, id).await.is_ok());
    let receipt = f.next().await;
    assert!(
        receipt
            == Client::ResponseAck {
                run_id: id,
                approval_id,
                allowed: true
            }
    );
    journal::confirmed(&f.store, &receipt).await.unwrap();
    let first_id = first.request_id;
    read_reply(&f, first);
    assert_eq!(f.finish().await, 7);
    assert_eq!(f.ack(&handle, 7, true).await, Ack::Continue);
    assert!(journal::tool_secret(&f.store, id).await.is_err());
    let job = input(id, InputMode::Prompt);
    let Job::Input { message_id, .. } = job else {
        unreachable!()
    };
    assert!(handle.try_job(job));
    let second = call(&mut calls).await;
    assert_ne!(second.request_id, first_id);
    assert!(journal::tool_secret(&f.store, id).await.is_ok());
    assert_eq!(
        serde_json::from_str::<Value>(&second.payload).unwrap(),
        json!({"tool":"comment","issue_id":issue,"body":"확인했습니다."})
    );
    assert!(
        f.next().await
            == Client::InputAck {
                run_id: id,
                message_id
            }
    );
    assert!(matches!(
        f.events().await[0],
        RuntimeEvent::TurnStarted { .. }
    ));
    second
        .reply
        .send(Ok(json!({
            "department_id":f.start.department_id,"issue_id":issue,"message_id":Uuid::new_v4()
        })
        .to_string()))
        .unwrap();
    assert_eq!(f.finish().await, 11);
    assert_eq!(f.ack(&handle, 11, false).await, Ack::Closed);
    join(handle).await;
    assert_eq!(f.relay_count(), 0);
}

#[tokio::test]
async fn revocation_closes_an_inflight_tool_and_waits_for_a_delayed_interrupt() {
    let f = Fixture::new(Role::Worker).await;
    let (handle, mut calls) = f
        .run(json!({
            "cancel_delay_ms":250,
            "worker":[[{"type":"read_issue"}, {"type":"request_review"}, success()]]
        }))
        .await;
    let mut pending = call(&mut calls).await;
    assert_eq!(f.relay_count(), 1);
    let before_revoke = std::time::Instant::now();
    handle.revoke();
    timeout(Duration::from_secs(3), pending.reply.closed())
        .await
        .unwrap();
    f.wait(|s| s.stopping).await;
    assert_eq!(f.relay_count(), 0);
    join(handle).await;
    assert!(before_revoke.elapsed() >= Duration::from_millis(250));
    assert!(matches!(
        f.events().await.last(),
        Some(RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            ..
        })
    ));
    assert!(calls.try_recv().is_err());
    assert!(
        journal::tool_secret(&f.store, f.start.run_id)
            .await
            .is_err()
    );
}

async fn fill(f: &Fixture, target: i64) {
    let start = f.wait(|s| s.through >= 2).await.through;
    for expected in (start + 1)..=target {
        let event = RuntimeEvent::Usage {
            input_tokens: expected,
            output_tokens: 0,
        };
        assert_eq!(
            journal::append(&f.store, f.start.run_id, event)
                .await
                .unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn a_full_spool_holds_the_same_event_while_servicing_stop_then_drains_in_order() {
    let f = Fixture::new(Role::Worker).await;
    let (handle, mut calls) = f
        .run(json!({
            "cancel_delay_ms": 0,
            "worker":[[{"type":"read_issue"},{"type":"delay","ms":60_000},success()]]
        }))
        .await;
    let read = call(&mut calls).await;
    fill(&f, journal::MAX_EVENTS - 1).await;
    read_reply(&f, read);
    // The tool finish must wait for a slot. A full spool cannot block Stop.
    sleep(Duration::from_millis(75)).await;
    f.stop(&handle).await;
    timeout(Duration::from_secs(3), async {
        while f.relay_count() != 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(!handle.is_finished());
    let blocked = journal::state(&f.store, f.start.run_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(blocked.through, journal::MAX_EVENTS - 1);
    assert_eq!(blocked.phase, Phase::Launched);
    assert_eq!(f.ack(&handle, 10, false).await, Ack::Stored);
    join(handle).await;
    assert_eq!(f.finish().await, journal::MAX_EVENTS + 1);
    let events = f.events().await;
    assert!(matches!(
        &events[events.len() - 2..],
        [
            RuntimeEvent::ToolFinished { .. },
            RuntimeEvent::TurnFinished {
                outcome: Outcome::Canceled,
                ..
            }
        ]
    ));
}

#[tokio::test]
async fn expiry_of_an_unjournalable_request_uses_reserved_terminal_space_and_cannot_succeed() {
    for free in [0, 2] {
        let f = Fixture::new(Role::Worker).await;
        let (handle, mut calls) = f
            .run(json!({
                "worker":[[{"type":"read_issue"},approval(80),success()]]
            }))
            .await;
        let read = call(&mut calls).await;
        // Either the approval itself or both preceding events are blocked.
        fill(&f, journal::MAX_EVENTS - 1 - free).await;
        read_reply(&f, read);
        join(handle).await;
        assert_eq!(f.finish().await, journal::MAX_EVENTS);
        assert!(
            matches!(f.events().await.last(), Some(RuntimeEvent::RuntimeDisconnected {
        proven_stopped:true, reason
    }) if *reason == Error::JournalFull.to_string())
        );
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM command WHERE kind='respond'")
            .fetch_one(f.store.pool())
            .await
            .unwrap();
        assert_eq!(receipts, 0);
    }
}
