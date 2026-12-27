use super::*;
use RunStatus::*;

#[tokio::test]
async fn follows_server_pages_and_reports_only_missing_authorized_states_before_polling() {
    let f = Fixture::new().await;
    let task = f.run(json!({}));
    let mut peer = f.login().await;
    assert!(peer.local(None).await.is_empty());
    let mut runs: Vec<_> = (1..=PAGE_SIZE)
        .map(|n| remote(Uuid::from_u128(n as u128), Queued, 0))
        .collect();
    runs[0].status = Starting;
    runs[1].status = Unknown;
    runs[2].status = Running;
    runs[3].status = WaitingApproval;
    let end = runs.last().unwrap().run_id;
    peer.send(Server::Synced {
        runs,
        next: Some(end),
    })
    .await;
    for n in [3, 4] {
        assert!(
            peer.read().await
                == Client::Lost {
                    run_id: Uuid::from_u128(n)
                }
        );
        peer.send(Server::Ack {}).await;
    }
    assert!(peer.local(Some(end)).await.is_empty());
    let run_id = Uuid::from_u128(100);
    peer.send(Server::Synced {
        runs: vec![remote(run_id, Canceling, 0)],
        next: None,
    })
    .await;
    assert!(peer.read().await == Client::Lost { run_id });
    peer.send(Server::Ack {}).await;
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn extra_local_pages_ignore_repeated_server_pages_and_their_next_cursor() {
    let f = Fixture::new().await;
    for n in 1..=PAGE_SIZE + 1 {
        journal::stop(&f.store, Uuid::from_u128(n as u128), Uuid::new_v4())
            .await
            .unwrap();
    }
    let task = f.run(json!({}));
    let mut peer = f.login().await;
    let first = peer.local(None).await;
    assert_eq!(first.len(), PAGE_SIZE);
    let runs = first
        .iter()
        .map(|c| remote(c.run_id, Canceling, 0))
        .collect();
    peer.send(Server::Synced { runs, next: None }).await;
    let second = peer.local(None).await;
    assert_eq!(second.len(), 1);
    assert!(second[0].run_id > first.last().unwrap().run_id);
    // Simulate an intervening addition on the server. A new scan would
    // repeat Lost or start an endless exchange with after=None.
    let extra = Uuid::from_u128(100);
    peer.send(Server::Synced {
        runs: vec![
            remote(second[0].run_id, Canceling, 0),
            remote(extra, Running, 0),
        ],
        next: Some(extra),
    })
    .await;
    assert!(matches!(
        peer.read().await,
        Client::Poll {
            can_start: false,
            ..
        }
    ));
    peer.send(Server::Error {
        code: ErrorCode::Revoked,
    })
    .await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn refuses_missing_local_cursor_impossible_status_or_nonadvancing_page() {
    let f = Fixture::new().await;
    let id = Uuid::new_v4();
    journal::stop(&f.store, id, Uuid::new_v4()).await.unwrap();
    for runs in [
        vec![],
        vec![remote(id, Failed, 1)],
        vec![remote(id, Running, 1)],
        vec![remote(id, Running, 0)],
        vec![remote(id, Starting, 0)],
    ] {
        let task = f.run(json!({}));
        let mut peer = f.login().await;
        assert_eq!(peer.local(None).await.len(), 1);
        peer.send(Server::Synced { runs, next: None }).await;
        peer.closed().await;
        f.ends(task, Error::JournalConflict).await;
        let state = journal::state(&f.store, id).await.unwrap().unwrap();
        assert_eq!((state.phase, state.acked), (Phase::Finishing, 0));
    }
    let task = f.run(json!({}));
    let mut peer = f.login().await;
    assert_eq!(peer.local(None).await.len(), 1);
    let page = Server::Synced {
        runs: vec![remote(id, Canceling, 0)],
        next: Some(id),
    };
    peer.send(page.clone()).await;
    assert!(peer.local(Some(id)).await.is_empty());
    peer.send(page).await;
    f.ends(task, Error::LinkProtocol).await;
}

#[tokio::test]
async fn startup_recovers_launched_fake_once_and_reconciles_lost_terminal_reply() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    journal::start(&f.store, &start).await.unwrap();
    assert!(
        journal::launch(&f.store, id, start.command_id, true)
            .await
            .unwrap()
            .is_some()
    );
    let task = f.run(json!({}));
    let mut peer = f.open(&start, Some(remote(id, Running, 0))).await;
    let first = peer.data().await;
    assert!(matches!(first, Client::Event { run_id, seq: 1,
        event: RuntimeEvent::TurnFinished { outcome: Outcome::Interrupted, .. } } if run_id == id));
    peer.send(Server::Error {
        code: ErrorCode::Busy,
    })
    .await;
    let mut peer = f.open(&start, Some(remote(id, Running, 0))).await;
    assert!(peer.data().await == first);
    drop(peer);
    let mut peer = f.open(&start, Some(remote(id, Interrupted, 1))).await;
    assert!(journal::page(&f.store, None).await.unwrap().is_empty());
    peer.offer(Job::Start(Box::new(start.clone()))).await;
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    // A late stop of an already terminal run can still have a missing
    // command receipt. Closing a run must not hide that receipt.
    let stop = Uuid::new_v4();
    journal::stop(&f.store, id, stop).await.unwrap();
    let task = f.run(json!({}));
    let mut peer = f.open(&start, Some(remote(id, Interrupted, 1))).await;
    assert!(
        peer.data().await
            == Client::StopAck {
                command_id: stop,
                run_id: id
            }
    );
    peer.send(Server::Ack {}).await;
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    assert!(journal::page(&f.store, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn unauthorized_start_ack_is_a_fenced_conflict_without_another_login() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    journal::start(&f.store, &start).await.unwrap();
    let task = f.run(json!({}));
    let mut peer = f.open(&start, Some(remote(start.run_id, Running, 0))).await;
    assert!(matches!(peer.data().await, Client::StartAck { .. }));
    peer.send(Server::Error {
        code: ErrorCode::Unauthorized,
    })
    .await;
    f.ends(task, Error::JournalConflict).await;
    let state = journal::state(&f.store, start.run_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((state.phase, state.through), (Phase::Journaled, 0));
    assert!(!f.store.dir().join("worktrees").exists());
}

#[tokio::test]
async fn retries_the_same_start_ack_then_continues_only_the_live_adapter() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    let task = f.run(json!({"coordinator":[[finish()],[{"type":"echo"},finish()]]}));
    let mut peer = f.open(&start, None).await;
    peer.offer(Job::Start(Box::new(start.clone()))).await;
    let receipt = peer.data().await;
    assert!(
        matches!(receipt, Client::StartAck { run_id, command_id, .. }
        if run_id == id && command_id == start.command_id)
    );
    assert!(journal::pending(&f.store, id).await.unwrap() == Some(receipt.clone()));
    drop(peer);
    let mut peer = f.open(&start, Some(remote(id, Running, 0))).await;
    assert!(peer.data().await == receipt);
    peer.send(Server::Error {
        code: ErrorCode::Internal,
    })
    .await;
    let mut peer = f.open(&start, Some(remote(id, Running, 0))).await;
    assert!(peer.data().await == receipt);
    assert!(!f.store.dir().join("worktrees").exists());
    peer.send(Server::Launch {
        run_id: id,
        launch: true,
    })
    .await;
    assert!(matches!(
        peer.event(id, 1).await,
        RuntimeEvent::TurnStarted { .. }
    ));
    assert!(matches!(
        peer.data().await,
        Client::Event {
            seq: 2,
            event: RuntimeEvent::TurnFinished {
                outcome: Outcome::Succeeded,
                ..
            },
            ..
        }
    ));
    drop(peer);
    let cursor = RemoteCursor {
        turn_continues: true,
        ..remote(id, Running, 2)
    };
    let mut peer = f.open(&start, Some(cursor.clone())).await;
    let message_id = Uuid::new_v4();
    let prompt = Job::Input {
        run_id: id,
        message_id,
        mode: InputMode::Prompt,
        body: "다음 단계".into(),
        notices: vec![],
    };
    peer.offer(prompt.clone()).await;
    let ack = peer.data().await;
    assert!(
        ack == Client::InputAck {
            run_id: id,
            message_id
        }
    );
    drop(peer);
    let mut peer = f.open(&start, Some(cursor)).await;
    // A lost receipt can make the same prompt available at the next poll.
    peer.offer(prompt).await;
    assert!(peer.data().await == ack);
    peer.send(Server::Ack {}).await;
    assert!(matches!(
        peer.event(id, 3).await,
        RuntimeEvent::TurnStarted {
            history_lost: false,
            ..
        }
    ));
    assert!(
        matches!(peer.event(id, 4).await, RuntimeEvent::TextDelta { text } if text == "다음 단계")
    );
    assert!(matches!(
        peer.event(id, 5).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Succeeded,
            ..
        }
    ));
    peer.offer(Job::Start(Box::new(start))).await;
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    let state = journal::state(&f.store, id).await.unwrap().unwrap();
    assert_eq!(
        (state.phase, state.acked, state.through),
        (Phase::Terminal, 5, 5)
    );
}

#[tokio::test]
async fn approval_status_must_match_requests_at_the_claimed_cursor() {
    let f = Fixture::new().await;
    let start = f.register("project").await;
    let id = start.run_id;
    journal::start(&f.store, &start).await.unwrap();
    journal::launch(&f.store, id, start.command_id, true)
        .await
        .unwrap()
        .unwrap();
    journal::append(
        &f.store,
        id,
        RuntimeEvent::Usage {
            input_tokens: 1,
            output_tokens: 0,
        },
    )
    .await
    .unwrap();
    journal::append(
        &f.store,
        id,
        RuntimeEvent::RequestPending {
            approval_id: Uuid::new_v4(),
            native_id: "request".into(),
            kind: "simulation".into(),
            summary: "Continue?".into(),
            expires_at: akaito_daemon::now_ms() + 60_000,
        },
    )
    .await
    .unwrap();
    for (status, cursor) in [(WaitingApproval, 1), (Running, 2)] {
        let task = f.run(json!({}));
        let mut peer = f.login().await;
        let local = peer.local(None).await;
        assert_eq!((local[0].acked, local[0].through), (0, 3));
        peer.send(Server::Synced {
            runs: vec![remote(id, status, cursor)],
            next: None,
        })
        .await;
        peer.closed().await;
        f.ends(task, Error::JournalConflict).await;
    }
    let task = f.run(json!({}));
    let mut peer = f.open(&start, Some(remote(id, WaitingApproval, 2))).await;
    assert!(matches!(
        peer.event(id, 3).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Interrupted,
            ..
        }
    ));
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn repeated_busy_on_a_low_event_cannot_starve_higher_receipts_across_reconnects() {
    let f = Fixture::new().await;
    let low = Uuid::from_u128(1);
    let high = Uuid::from_u128(2);
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    journal::stop(&f.store, low, first).await.unwrap();
    journal::stop(&f.store, high, second).await.unwrap();
    journal::confirmed(
        &f.store,
        &Client::StopAck {
            run_id: low,
            command_id: first,
        },
    )
    .await
    .unwrap();
    let task = f.run(json!({}));
    for round in 0..3 {
        let mut peer = f.login().await;
        assert_eq!(peer.local(None).await.len(), 2);
        peer.send(Server::Synced {
            runs: vec![remote(low, Canceling, 0), remote(high, Canceling, 0)],
            next: None,
        })
        .await;
        // An unlaunched Stop can be repeated even after its StopAck.
        peer.offer(Job::Stop {
            run_id: low,
            command_id: first,
        })
        .await;
        if round == 1 {
            assert!(
                peer.data().await
                    == Client::StopAck {
                        run_id: high,
                        command_id: second
                    }
            );
            peer.send(Server::Ack {}).await;
        }
        if round == 2 {
            assert!(matches!(
                peer.event(high, 1).await,
                RuntimeEvent::TurnFinished {
                    outcome: Outcome::Canceled,
                    ..
                }
            ));
        }
        assert!(matches!(peer.data().await,Client::Event {run_id,seq:1,..} if run_id==low));
        if round < 2 {
            peer.send(Server::Error {
                code: ErrorCode::Busy,
            })
            .await;
        } else {
            peer.send(Server::EventAck {
                run_id: low,
                cursor: 1,
                turn_continues: false,
            })
            .await;
            peer.revoke().await;
        }
    }
    f.ends(task, Error::Revoked).await;
}

#[tokio::test]
async fn slow_repeated_offers_cannot_reset_the_scan_before_later_batches_or_wraparound() {
    for middle in [3, 9] {
        let f = Fixture::new().await;
        let blocked = Uuid::from_u128(middle);
        let repeated = Uuid::new_v4();
        let mut runs = Vec::new();
        let mut waiting = std::collections::HashSet::new();
        for index in 1..=10 {
            let id = Uuid::from_u128(index);
            let command = if id == blocked {
                repeated
            } else {
                Uuid::new_v4()
            };
            journal::stop(&f.store, id, command).await.unwrap();
            runs.push(remote(id, Canceling, 0));
            if id == blocked {
                journal::confirmed(
                    &f.store,
                    &Client::StopAck {
                        run_id: id,
                        command_id: command,
                    },
                )
                .await
                .unwrap();
            } else {
                waiting.insert(id);
            }
        }
        let task = f.run(json!({}));
        'connections: for _ in 0..3 {
            let mut peer = f.login().await;
            assert_eq!(peer.local(None).await.len(), runs.len());
            peer.send(Server::Synced {
                runs: runs.clone(),
                next: None,
            })
            .await;
            for _ in 0..64 {
                let frame = peer.read().await;
                if waiting.is_empty() {
                    peer.send(Server::Error {
                        code: ErrorCode::Revoked,
                    })
                    .await;
                    break 'connections;
                }
                match frame {
                    Client::Poll { .. } => {
                        peer.send(Server::Work {
                            job: Job::Stop {
                                run_id: blocked,
                                command_id: repeated,
                            },
                        })
                        .await
                    }
                    Client::StopAck { run_id, .. } => {
                        assert!(waiting.remove(&run_id));
                        // Keep Poll due on every batch, including a short tail.
                        sleep(Duration::from_millis(35)).await;
                        peer.send(Server::Ack {}).await;
                    }
                    Client::Event { run_id, seq: 1, .. } if run_id == blocked => {
                        peer.send(Server::Error {
                            code: ErrorCode::Busy,
                        })
                        .await;
                        continue 'connections;
                    }
                    _ => panic!("unexpected replay"),
                }
            }
            panic!("too many frames without completing a scan");
        }
        assert!(waiting.is_empty(), "starved IDs {waiting:?}");
        f.ends(task, Error::Revoked).await;
    }
}

#[tokio::test]
async fn sync_cancellation_fences_an_unconfirmed_launch_without_a_stop_receipt() {
    for launch in [false, true] {
        let f = Fixture::new().await;
        let start = f.register("project").await;
        let id = start.run_id;
        journal::start(&f.store, &start).await.unwrap();
        let task = f.run(json!({}));
        let mut peer = f.open(&start, Some(remote(id, Canceling, 0))).await;
        assert!(matches!(peer.data().await,Client::StartAck {run_id,..} if run_id==id));
        peer.send(Server::Launch { run_id: id, launch }).await;
        if launch {
            peer.closed().await;
            f.ends(task, Error::JournalConflict).await;
        } else {
            assert!(matches!(
                peer.event(id, 1).await,
                RuntimeEvent::TurnFinished {
                    outcome: Outcome::Canceled,
                    ..
                }
            ));
            peer.revoke().await;
            f.ends(task, Error::Revoked).await;
        }
        assert!(
            journal::state(&f.store, id)
                .await
                .unwrap()
                .unwrap()
                .stopping
        );
        assert!(!f.store.dir().join("worktrees").exists());
    }
}

#[tokio::test]
async fn cancellation_is_durable_before_reporting_a_lower_missing_run() {
    let f = Fixture::new().await;
    let mut start = f.register("project").await;
    let missing = Uuid::from_u128(1);
    start.run_id = Uuid::from_u128(2);
    let id = start.run_id;
    journal::start(&f.store, &start).await.unwrap();
    let task = f.run(json!({}));
    let mut peer = f.login().await;
    assert_eq!(peer.local(None).await[0].run_id, id);
    peer.send(Server::Synced {
        runs: vec![remote(missing, Running, 0), remote(id, Canceling, 0)],
        next: None,
    })
    .await;
    assert!(peer.read().await == Client::Lost { run_id: missing });
    assert!(
        journal::state(&f.store, id)
            .await
            .unwrap()
            .unwrap()
            .stopping
    );
    drop(peer);

    // Neither this reconnect nor a new process can restore launch authority.
    for task in [Some(task), None] {
        let task = task.unwrap_or_else(|| f.run(json!({})));
        let mut peer = f.login().await;
        assert_eq!(peer.local(None).await[0].run_id, id);
        peer.send(Server::Synced {
            runs: vec![remote(id, Running, 0)],
            next: None,
        })
        .await;
        peer.closed().await;
        f.ends(task, Error::JournalConflict).await;
    }
    let state = journal::state(&f.store, id).await.unwrap().unwrap();
    assert_eq!((state.phase, state.through), (Phase::Journaled, 0));
    assert!(matches!(
        journal::pending(&f.store, id).await.unwrap(),
        Some(Client::StartAck { .. })
    ));
    assert!(!f.store.dir().join("worktrees").exists());
}

#[tokio::test]
async fn offline_stop_cancels_only_a_live_worker_waiting_for_a_lost_continuation_ack() {
    use tokio::io::AsyncReadExt;

    timeout(Duration::from_secs(15), async {
        let f = Fixture::new().await;
        let start = codex::worker(&f).await;
        let id = start.run_id;
        let (mut daemon, socket, mut peer) = codex::start_daemon(&f, &start).await;
        peer.launch(&start).await;
        let thread = Uuid::new_v4();
        let cwd = f
            .store
            .dir()
            .join("worktrees")
            .join(start.issue.as_ref().unwrap().worktree_id.to_string());
        let (mut native, mut relay) = codex::app_server(&socket, &cwd, thread, start.role).await;
        // A poll advertising steering can race the first event.
        let mut started = false;
        loop {
            match peer.read().await {
                Client::Poll { .. } => peer.send(Server::Work { job: Job::Idle {} }).await,
                Client::Event {
                    run_id,
                    seq: 1,
                    event: RuntimeEvent::TurnStarted { .. },
                } if run_id == id && !started => {
                    started = true;
                    peer.send(Server::EventAck {
                        run_id,
                        cursor: 1,
                        turn_continues: false,
                    })
                    .await;
                    codex::send(
                        native.get_mut(),
                        json!({"method":"turn/completed","params":{
                            "threadId":thread,"turn":{"id":"turn-1","status":"completed","items":[]}
                        }}),
                    )
                    .await;
                }
                Client::Event {
                    run_id,
                    seq: 2,
                    event:
                        RuntimeEvent::TurnFinished {
                            outcome: Outcome::Succeeded,
                            ..
                        },
                } if run_id == id && started => break,
                _ => panic!("expected worker start and success"),
            }
        }
        // The server commits success and a queued follow-up. Its reply is
        // lost before the daemon can learn of that follow-up or send it.
        drop(peer);
        let mut peer = codex::login(&f).await;
        let local = peer.local(None).await;
        assert_eq!((local[0].acked, local[0].through), (1, 2));
        peer.send(Server::Synced {
            runs: vec![RemoteCursor {
                turn_continues: true,
                ..remote(id, Canceling, 2)
            }],
            next: None,
        })
        .await;
        peer.registration(&start, "project").await;
        let outcome = peer.event(id, 3).await;
        peer.revoke().await;
        assert!(!daemon.wait().await.unwrap().success());
        assert!(relay.wait().await.unwrap().success());
        let mut leftover = Vec::new();
        native.read_to_end(&mut leftover).await.unwrap();
        assert!(leftover.is_empty(), "unexpected second turn");
        let RuntimeEvent::TurnFinished { outcome, .. } = outcome else {
            panic!("expected turn outcome");
        };
        assert_eq!(outcome, Outcome::Canceled);
        let state = journal::state(&f.store, id).await.unwrap().unwrap();
        assert_eq!((state.acked, state.phase), (3, Phase::Terminal));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn offline_stop_after_owner_loss_still_reserves_the_checkout() {
    let f = Fixture::new().await;
    let mut start = codex::worker(&f).await;
    let id = start.run_id;
    journal::start(&f.store, &start).await.unwrap();
    journal::launch(&f.store, id, start.command_id, true)
        .await
        .unwrap()
        .unwrap();
    journal::append(
        &f.store,
        id,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Succeeded,
            native_stop_reason: None,
            result: "Saved".into(),
        },
    )
    .await
    .unwrap();

    // On restart the same server cursor arrives with no live native owner.
    let task = f.run(json!({}));
    let mut peer = f
        .open(
            &start,
            Some(RemoteCursor {
                turn_continues: true,
                ..remote(id, Canceling, 1)
            }),
        )
        .await;
    assert!(matches!(
        peer.event(id, 2).await,
        RuntimeEvent::TurnFinished {
            outcome: Outcome::Unknown,
            ..
        }
    ));
    peer.revoke().await;
    f.ends(task, Error::Revoked).await;
    assert_eq!(
        journal::state(&f.store, id).await.unwrap().unwrap().phase,
        Phase::Unknown
    );
    start.run_id = Uuid::new_v4();
    start.command_id = Uuid::new_v4();
    start.session_id = Uuid::new_v4();
    start.actor_id = Uuid::new_v4();
    assert_eq!(
        journal::start(&f.store, &start).await,
        Err(Error::JournalConflict)
    );
}
