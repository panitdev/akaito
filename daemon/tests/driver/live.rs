use super::*;

fn approval(ms: i64) -> serde_json::Value {
    json!({"type":"approval","summary":"계속할까요?","timeout_ms":ms})
}

async fn request(peer: &mut Peer, id: Uuid) -> Uuid {
    assert!(matches!(
        peer.event(id, 1).await,
        RuntimeEvent::TurnStarted { .. }
    ));
    assert!(matches!(
        peer.event(id, 2).await,
        RuntimeEvent::ToolStarted { .. }
    ));
    let RuntimeEvent::RequestPending { approval_id, .. } = peer.event(id, 3).await else {
        panic!("expected pending approval");
    };
    approval_id
}

async fn next_tool(peer: &mut Peer, id: Uuid, cursor: &mut i64) -> Client {
    loop {
        match peer.data().await {
            frame @ Client::Tool { .. } => return frame,
            Client::Event {
                run_id,
                seq,
                event: RuntimeEvent::ToolStarted { .. } | RuntimeEvent::ToolFinished { .. },
            } => {
                *cursor += 1;
                assert_eq!((run_id, seq), (id, *cursor));
                peer.send(Server::EventAck {
                    run_id,
                    cursor: seq,
                    turn_continues: false,
                })
                .await;
            }
            _ => panic!("unexpected frame while waiting for a tool"),
        }
    }
}

#[tokio::test]
async fn response_replays_before_dependent_events_and_tool_retries_with_its_original_id() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"coordinator":[[
        approval(60_000), {"type":"create_issue","title":"Example","body":""},
        {"type":"start_issue"}, finish()
    ]]}));
    let mut peer = f.open(&start, None).await;
    let secret = peer.launch(&start).await;
    let approval_id = request(&mut peer, id).await;
    peer.offer(Job::Respond {
        run_id: id,
        approval_id,
        allow: true,
    })
    .await;
    let receipt = peer.data().await;
    assert!(
        receipt
            == Client::ResponseAck {
                run_id: id,
                approval_id,
                allowed: true
            }
    );
    drop(peer);
    // First the server hasn't committed it. Then the reply is lost after
    // commit. Both states replay the same actual response before events.
    let mut cursor = 3;
    let mut peer = f
        .open(&start, Some(remote(id, RunStatus::WaitingApproval, cursor)))
        .await;
    assert!(peer.data().await == receipt);
    drop(peer);
    let mut peer = f
        .open(&start, Some(remote(id, RunStatus::Running, cursor)))
        .await;
    assert!(peer.data().await == receipt);
    peer.send(Server::Ack {}).await;
    let tool = next_tool(&mut peer, id, &mut cursor).await;
    let Client::Tool {
        run_id,
        secret: received,
        payload,
        request_id,
    } = &tool
    else {
        unreachable!()
    };
    assert!(*run_id == id && received == &secret);
    let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(payload["tool"], "create_issue");
    drop(peer);
    let mut peer = f
        .open(&start, Some(remote(id, RunStatus::Running, cursor)))
        .await;
    assert!(next_tool(&mut peer, id, &mut cursor).await == tool);
    let issue = Uuid::new_v4();
    peer.send(Server::ToolReply {
        json: json!({"department_id":start.department_id,"issue_id":issue}).to_string(),
    })
    .await;
    let second = next_tool(&mut peer, id, &mut cursor).await;
    let Client::Tool {
        request_id: new_id,
        payload,
        ..
    } = second
    else {
        unreachable!()
    };
    assert_ne!(new_id, *request_id);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&payload).unwrap(),
        json!({"tool":"start_issue","issue_id":issue})
    );
    // This rejects just the call. The connection still delivers the failure.
    peer.send(Server::Error {
        code: ErrorCode::Unauthorized,
    })
    .await;
    for seq in cursor + 1..=8 {
        assert!(matches!(
            peer.event(id, seq).await,
            RuntimeEvent::ToolStarted { .. } | RuntimeEvent::ToolFinished { .. }
        ));
    }
    assert!(
        matches!(peer.event(id, 9).await, RuntimeEvent::TurnFinished {
        outcome:Outcome::Failed, native_stop_reason: Some(reason), ..
    } if reason == "tool_error")
    );
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn early_denial_waits_without_blocking_a_stop_on_another_run() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"coordinator":[[approval(50),finish()]]}));
    let mut peer = f.open(&start, None).await;
    peer.launch(&start).await;
    let approval_id = request(&mut peer, id).await;
    let denial = peer.data().await;
    assert!(
        denial
            == Client::ResponseAck {
                run_id: id,
                approval_id,
                allowed: false
            }
    );
    let before = Instant::now();
    peer.send(Server::Error {
        code: ErrorCode::InvalidInput,
    })
    .await;
    let other = Uuid::new_v4();
    let stop = Uuid::new_v4();
    peer.offer(Job::Stop {
        run_id: other,
        command_id: stop,
    })
    .await;
    assert!(
        peer.data().await
            == Client::StopAck {
                run_id: other,
                command_id: stop
            }
    );
    peer.send(Server::Ack {}).await;
    assert!(matches!(
        peer.event(other, 1).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            ..
        }
    ));
    assert!(peer.data().await == denial);
    assert!(before.elapsed() >= Duration::from_millis(450));
    peer.send(Server::Ack {}).await;
    assert!(matches!(
        peer.event(id, 4).await,
        RuntimeEvent::ToolFinished { .. }
    ));
    assert!(matches!(
        peer.event(id, 5).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Failed,
            ..
        }
    ));
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn stop_precedes_late_start_and_an_active_stop_waits_for_cancellation() {
    let f = Fixture::new().await;
    let mut start = f.register("project").await;
    let tombstone = start.run_id;
    let task = f.run(json!({"cancel_delay_ms":150, "coordinator":[[approval(60_000),finish()]]}));
    let mut peer = f.open(&start, None).await;
    let stop = Uuid::new_v4();
    peer.offer(Job::Stop {
        run_id: tombstone,
        command_id: stop,
    })
    .await;
    assert!(
        peer.data().await
            == Client::StopAck {
                run_id: tombstone,
                command_id: stop
            }
    );
    peer.send(Server::Ack {}).await;
    assert!(matches!(
        peer.event(tombstone, 1).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            ..
        }
    ));
    peer.offer(Job::Start(Box::new(start.clone()))).await;
    start.run_id = Uuid::new_v4();
    start.command_id = Uuid::new_v4();
    let id = start.run_id;
    peer.launch(&start).await;
    request(&mut peer, id).await;
    let command_id = Uuid::new_v4();
    let before = Instant::now();
    peer.offer(Job::Stop {
        run_id: id,
        command_id,
    })
    .await;
    assert!(
        peer.data().await
            == Client::StopAck {
                run_id: id,
                command_id
            }
    );
    assert!(
        journal::state(&f.store, id)
            .await
            .unwrap()
            .unwrap()
            .stopping
    );
    peer.send(Server::Ack {}).await;
    assert!(matches!(
        peer.event(id, 4).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            ..
        }
    ));
    assert!(before.elapsed() >= Duration::from_millis(150));
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    let starts: i64 = sqlx::query_scalar("SELECT count(*) FROM command WHERE kind='start'")
        .fetch_one(f.store.pool())
        .await
        .unwrap();
    assert_eq!(starts, 1);
}

#[tokio::test]
async fn live_revocation_drains_the_relay_and_owner_before_unlocking() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"cancel_delay_ms":250,"coordinator":[[
        {"type":"create_issue","title":"Example","body":""},finish()
    ]]}));
    let mut peer = f.open(&start, None).await;
    peer.launch(&start).await;
    assert!(matches!(
        peer.event(id, 1).await,
        RuntimeEvent::TurnStarted { .. }
    ));
    let mut cursor = 1;
    next_tool(&mut peer, id, &mut cursor).await;
    // Reserve idle connections so the owner's shutdown cannot commit
    // until the test observes that the revoked link has been dropped.
    let mut connections = Vec::new();
    for _ in 0..f.store.pool().options().get_max_connections() {
        connections.push(f.store.pool().acquire().await.unwrap());
    }
    let before = Instant::now();
    peer.send(Server::Error {
        code: ErrorCode::Revoked,
    })
    .await;
    peer.closed().await;
    assert!(!task.is_finished());
    assert!(matches!(f.store.try_lock(), Err(Error::Locked)));
    drop(connections);
    f.ends(task, Error::Revoked).await;
    assert!(before.elapsed() >= Duration::from_millis(250));
    assert!(journal::tool_secret(&f.store, id).await.is_err());
    let state = journal::state(&f.store, id).await.unwrap().unwrap();
    assert!(state.stopping);
    assert_eq!(state.phase, Phase::Finishing);
    assert_eq!(state.acked, cursor);
    assert!(state.through > cursor);
}

#[tokio::test]
async fn canceling_the_caller_preserves_ownership_until_shutdown() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"cancel_delay_ms":100, "coordinator":[[approval(60_000),finish()]]}));
    let mut peer = f.open(&start, None).await;
    peer.launch(&start).await;
    request(&mut peer, id).await;
    assert!(matches!(peer.read().await, Client::Poll { .. }));
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    peer.closed().await;
    timeout(Duration::from_secs(5), async {
        loop {
            match f.store.try_lock() {
                Ok(lock) => {
                    lock.unlock().unwrap();
                    break;
                }
                Err(Error::Locked) => sleep(Duration::from_millis(5)).await,
                Err(error) => panic!("{error}"),
            }
        }
    })
    .await
    .unwrap();
    let state = journal::state(&f.store, id).await.unwrap().unwrap();
    assert!(state.stopping);
    assert_eq!(state.phase, Phase::Finishing);
    assert!(matches!(
        journal::pending(&f.store, id).await.unwrap(),
        Some(Client::Event {
            event: RuntimeEvent::TurnFinished {
                outcome: Outcome::Canceled,
                ..
            },
            ..
        })
    ));
    // Local shutdown set stopping. No server Stop was issued, so the
    // server can still report the original pending approval.
    let task = f.run(json!({}));
    let mut peer = f
        .open(&start, Some(remote(id, RunStatus::WaitingApproval, 3)))
        .await;
    assert!(matches!(
        peer.event(id, 4).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            ..
        }
    ));
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn a_full_recovery_spool_yields_to_polls_and_another_runs_receipts() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    journal::start(&f.store, &start).await.unwrap();
    journal::launch(&f.store, id, start.command_id, true)
        .await
        .unwrap()
        .unwrap();
    for count in 1..journal::MAX_EVENTS {
        journal::append(
            &f.store,
            id,
            RuntimeEvent::Usage {
                input_tokens: count,
                output_tokens: 0,
            },
        )
        .await
        .unwrap();
    }
    let task = f.run(json!({}));
    let mut peer = f
        .open(&start, Some(remote(id, RunStatus::Running, 0)))
        .await;
    // Startup recovery used the last, reserved slot.
    assert_eq!(
        journal::state(&f.store, id).await.unwrap().unwrap().through,
        journal::MAX_EVENTS
    );
    peer.offer(Job::Idle {}).await;
    assert!(matches!(peer.read().await, Client::Event { run_id, seq:1, .. } if run_id==id));
    sleep(Duration::from_millis(300)).await;
    peer.send(Server::EventAck {
        run_id: id,
        cursor: 1,
        turn_continues: false,
    })
    .await;
    let run_id = Uuid::new_v4();
    let command_id = Uuid::new_v4();
    peer.offer(Job::Stop { run_id, command_id }).await;
    assert!(peer.read().await == Client::StopAck { run_id, command_id });
    peer.send(Server::Ack {}).await;
    // Cursor order is independent of which UUID sorts first.
    let mut seen = Vec::new();
    for _ in 0..2 {
        let Client::Event { run_id, seq, .. } = peer.data().await else {
            panic!("expected replay")
        };
        seen.push((run_id, seq));
        peer.send(Server::EventAck {
            run_id,
            cursor: seq,
            turn_continues: false,
        })
        .await;
    }
    assert!(seen.contains(&(id, 2)) && seen.contains(&(run_id, 1)));
    assert!(matches!(peer.data().await, Client::Event { seq: 3, .. }));
    peer.send(Server::Error {
        code: ErrorCode::Revoked,
    })
    .await;
    f.ends(task, Error::Revoked).await;
    assert_eq!(
        journal::state(&f.store, id).await.unwrap().unwrap().acked,
        2
    );
}

#[tokio::test]
async fn sync_canceling_fences_a_lost_tool_even_when_another_stop_is_polled_first() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"cancel_delay_ms":150,"coordinator":[[
        {"type":"create_issue","title":"Example","body":""},finish()
    ]]}));
    let mut peer = f.open(&start, None).await;
    peer.launch(&start).await;
    peer.event(id, 1).await;
    let mut cursor = 1;
    next_tool(&mut peer, id, &mut cursor).await;
    drop(peer);
    let other = Uuid::new_v4();
    let mut peer = f.login().await;
    assert_eq!(peer.local(None).await[0].run_id, id);
    peer.send(Server::Synced {
        runs: vec![
            remote(other, RunStatus::Canceling, 0),
            remote(id, RunStatus::Canceling, cursor),
        ],
        next: None,
    })
    .await;
    assert!(peer.read().await == Client::Lost { run_id: other });
    peer.send(Server::Ack {}).await;
    peer.registration(&start, "project").await;
    let first = Uuid::new_v4();
    peer.offer(Job::Stop {
        run_id: other,
        command_id: first,
    })
    .await;
    assert!(
        peer.read().await
            == Client::StopAck {
                run_id: other,
                command_id: first
            }
    );
    peer.send(Server::Ack {}).await;

    let second = Uuid::new_v4();
    let mut issued = false;
    let mut received = false;
    let mut canceled = [false; 2];
    timeout(Duration::from_secs(5), async {
        while !received || !canceled.iter().all(|done| *done) {
            match peer.read().await {
                Client::Poll { .. } => {
                    issued = true;
                    peer.send(Server::Work {
                        job: Job::Stop {
                            run_id: id,
                            command_id: second,
                        },
                    })
                    .await;
                }
                Client::StopAck { run_id, command_id } => {
                    assert!(issued && !received);
                    assert_eq!((run_id, command_id), (id, second));
                    received = true;
                    peer.send(Server::Ack {}).await;
                }
                Client::Event { run_id, seq, event } => {
                    if run_id == id {
                        cursor += 1;
                        assert_eq!(seq, cursor);
                        match event {
                            RuntimeEvent::ToolStarted { .. } => {}
                            RuntimeEvent::TurnFinished {
                                outcome: Outcome::Canceled,
                                ..
                            } => canceled[0] = true,
                            _ => panic!("unexpected outcome after revocation"),
                        }
                    } else {
                        assert_eq!((run_id, seq), (other, 1));
                        assert!(matches!(
                            event,
                            RuntimeEvent::TurnFinished {
                                outcome: Outcome::Canceled,
                                ..
                            }
                        ));
                        canceled[1] = true;
                    }
                    peer.send(Server::EventAck {
                        run_id,
                        cursor: seq,
                        turn_continues: false,
                    })
                    .await;
                }
                Client::Tool { .. } => panic!("sent a tool after observing cancellation"),
                _ => panic!("unexpected receipt"),
            }
        }
    })
    .await
    .unwrap();
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn a_late_allow_after_sync_cancellation_cannot_release_a_tool_or_manufacture_stop() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"cancel_delay_ms":100,"coordinator":[[
        approval(60_000),{"type":"create_issue","title":"Example","body":""},finish()
    ]]}));
    let mut peer = f.open(&start, None).await;
    peer.launch(&start).await;
    let approval_id = request(&mut peer, id).await;
    assert!(matches!(peer.read().await, Client::Poll { .. }));
    drop(peer);
    let mut peer = f
        .open(&start, Some(remote(id, RunStatus::Canceling, 3)))
        .await;
    peer.offer(Job::Respond {
        run_id: id,
        approval_id,
        allow: true,
    })
    .await;
    assert!(matches!(
        peer.event(id, 4).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Canceled,
            ..
        }
    ));
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    let approvals_or_stops: i64 =
        sqlx::query_scalar("SELECT count(*) FROM command WHERE kind='stop' OR allowed IS NOT NULL")
            .fetch_one(f.store.pool())
            .await
            .unwrap();
    assert_eq!(approvals_or_stops, 0);
}

#[tokio::test]
async fn a_repeatedly_failing_tool_keeps_its_id_and_yields_to_another_waiter() {
    let f = Fixture::new().await;
    let first = f.register("project").await;
    let mut second = first.clone();
    second.session_id = Uuid::new_v4();
    second.run_id = Uuid::new_v4();
    second.command_id = Uuid::new_v4();
    let task = f.run(json!({"cancel_delay_ms":0,"coordinator":[[
        {"type":"delay","ms":150},{"type":"create_issue","title":"Example","body":""},finish()
    ]]}));
    let mut peer = f.open(&first, None).await;
    peer.launch(&first).await;
    peer.event(first.run_id, 1).await;
    let mut one = 1;
    let mut two = 0;
    let original = next_tool(&mut peer, first.run_id, &mut one).await;
    peer.send(Server::Error {
        code: ErrorCode::Internal,
    })
    .await;
    let mut peer = f
        .open(&first, Some(remote(first.run_id, RunStatus::Running, one)))
        .await;
    peer.offer(Job::Start(Box::new(second.clone()))).await;
    let mut failures = 0;
    let mut started = false;
    let mut yielded = false;
    loop {
        match peer.data().await {
            Client::StartAck {
                run_id, command_id, ..
            } => {
                assert_eq!((run_id, command_id), (second.run_id, second.command_id));
                assert!(!started);
                started = true;
                peer.send(Server::Launch {
                    run_id,
                    launch: true,
                })
                .await;
            }
            Client::Event { run_id, seq, event } => {
                let cursor = if run_id == first.run_id {
                    &mut one
                } else {
                    assert_eq!(run_id, second.run_id);
                    &mut two
                };
                *cursor += 1;
                assert_eq!(*cursor, seq);
                assert!(
                    matches!(
                        event,
                        RuntimeEvent::TurnStarted { .. } | RuntimeEvent::ToolStarted { .. }
                    ) || (yielded
                        && run_id == second.run_id
                        && matches!(
                            event,
                            RuntimeEvent::ToolFinished { .. }
                                | RuntimeEvent::TurnFinished {
                                    outcome: Outcome::Succeeded,
                                    ..
                                }
                        ))
                );
                peer.send(Server::EventAck {
                    run_id,
                    cursor: seq,
                    turn_continues: false,
                })
                .await;
            }
            call @ Client::Tool { run_id, .. } if run_id == first.run_id => {
                assert!(call == original);
                assert!(started);
                if yielded {
                    peer.send(Server::Error {
                        code: ErrorCode::Revoked,
                    })
                    .await;
                    break;
                }
                failures += 1;
                assert_eq!(
                    failures, 1,
                    "the next call should have been the other waiter's"
                );
                // The second invocation arrives while the first is already
                // in flight. Its TurnStarted and ToolStarted are also still
                // awaiting replay when the server says Busy.
                timeout(Duration::from_secs(5), async {
                    while journal::state(&f.store, second.run_id)
                        .await
                        .unwrap()
                        .unwrap()
                        .through
                        < 2
                    {
                        sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .unwrap();
                peer.send(Server::Error {
                    code: ErrorCode::Busy,
                })
                .await;
                peer = f.login().await;
                assert_eq!(peer.local(None).await.len(), 2);
                peer.send(Server::Synced {
                    runs: vec![
                        remote(first.run_id, RunStatus::Running, one),
                        remote(second.run_id, RunStatus::Running, two),
                    ],
                    next: None,
                })
                .await;
                peer.registration(&first, "project").await;
            }
            Client::Tool { run_id, .. } => {
                assert_eq!(run_id, second.run_id);
                assert!(!yielded && failures == 1);
                yielded = true;
                peer.send(Server::ToolReply {
                    json: json!({"department_id":second.department_id,"issue_id":Uuid::new_v4()})
                        .to_string(),
                })
                .await;
            }
            _ => panic!("unexpected frame while testing fair tool dispatch"),
        }
    }
    f.ends(task, Error::Revoked).await;
}
