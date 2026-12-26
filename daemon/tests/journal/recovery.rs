use super::*;

fn delta(text: &str) -> RuntimeEvent {
    RuntimeEvent::TextDelta {
        text: text.to_owned(),
    }
}

#[tokio::test]
async fn startup_interrupts_only_dead_in_process_runs_and_keeps_uncertain_ownership() {
    let (_tmp, db, s) = fixture().await;
    let mut external = worker(s.repository_id);
    external.runtime = Runtime::Codex;
    boot(&db, &s).await;
    boot(&db, &external).await;
    append(&db, s.run_id, delta("a")).await.unwrap();
    let later = home(s.repository_id);
    start(&db, &later).await.unwrap();
    db.pool().close().await;
    let db = Store::open(db.dir()).await.unwrap();
    let _lock = db.try_lock().unwrap();
    recover(&db).await.unwrap();
    recover(&db).await.unwrap();
    assert_eq!(get(&db, later.run_id).await.phase, Phase::Journaled);
    assert_eq!(get(&db, s.run_id).await.through, 2);
    assert!(
        next(&db, s.run_id).await
            == Client::Event {
                run_id: s.run_id,
                seq: 1,
                event: delta("a")
            }
    );
    acknowledge(&db, s.run_id, 1, false, false).await.unwrap();
    for (run, outcome, phase, seq) in [
        (&s, Outcome::Interrupted, Phase::Terminal, 2),
        (&external, Outcome::Unknown, Phase::Unknown, 1),
    ] {
        let id = run.run_id;
        assert!(
            next(&db, id).await
                == Client::Event {
                    run_id: id,
                    seq,
                    event: end(outcome)
                }
        );
        assert!(
            launch(&db, id, run.command_id, true)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            acknowledge(&db, id, seq, false, false).await.unwrap(),
            Ack::Closed
        );
        assert_eq!(get(&db, id).await.phase, phase);
        assert!(tool_secret(&db, id).await.is_err());
    }
    let mut new_worker = retry(&external);
    new_worker.session_id = Uuid::new_v4();
    new_worker.actor_id = Uuid::new_v4();
    assert_eq!(start(&db, &new_worker).await, Err(Error::JournalConflict));
    boot(&db, &retry(&s)).await;
}

#[tokio::test]
async fn only_fresh_success_can_continue_and_lost_adapters_never_restart() {
    let (_tmp, db, s) = fixture().await;
    for (stopping, live, continues, outcome) in [
        (false, false, false, None),
        (false, false, true, Some(Outcome::Interrupted)),
        (true, true, true, Some(Outcome::Canceled)),
    ] {
        let s = retry(&s);
        let id = s.run_id;
        boot(&db, &s).await;
        let original = RuntimeEvent::TurnFinished {
            outcome: Outcome::Succeeded,
            native_stop_reason: Some("ok".into()),
            result: "Saved".into(),
        };
        append(&db, id, original.clone()).await.unwrap();
        if stopping {
            stop(&db, id, Uuid::new_v4()).await.unwrap();
            let ack = next(&db, id).await;
            confirmed(&db, &ack).await.unwrap();
        } else {
            let _lock = db.try_lock().unwrap();
            recover(&db).await.unwrap();
        }
        assert!(
            next(&db, id).await
                == Client::Event {
                    run_id: id,
                    seq: 1,
                    event: original
                }
        );
        assert_eq!(get(&db, id).await.through, 1);
        let result = acknowledge(&db, id, 1, continues, live).await.unwrap();
        if let Some(outcome) = outcome {
            assert_eq!(result, Ack::Stored);
            assert_eq!(get(&db, id).await.phase, Phase::Finishing);
            assert_eq!(
                acknowledge(&db, id, 1, true, true).await.unwrap(),
                Ack::Stored
            );
            assert_eq!(get(&db, id).await.through, 2);
            assert!(
                next(&db, id).await
                    == Client::Event {
                        run_id: id,
                        seq: 2,
                        event: end(outcome)
                    }
            );
            assert_eq!(
                acknowledge(&db, id, 2, false, false).await.unwrap(),
                Ack::Closed
            );
        } else {
            assert_eq!(result, Ack::Closed);
        }
        assert_eq!(get(&db, id).await.phase, Phase::Terminal);
    }
}

#[tokio::test]
async fn reopened_continuation_keeps_its_input_receipt_and_never_relaunches() {
    for (runtime, outcome, phase) in [
        (Runtime::Fake, Outcome::Interrupted, Phase::Terminal),
        (Runtime::Codex, Outcome::Unknown, Phase::Unknown),
    ] {
        let (_tmp, db, home) = fixture().await;
        let mut s = worker(home.repository_id);
        s.runtime = runtime; // Journal metadata only. No external process.
        let run_id = s.run_id;
        boot(&db, &s).await;
        append(&db, run_id, ready(&db, &s).await).await.unwrap();
        append(&db, run_id, end(Outcome::Succeeded)).await.unwrap();
        assert_eq!(
            acknowledge(&db, run_id, 2, true, true).await.unwrap(),
            Ack::Continue
        );

        // The next prompt was accepted, but neither its receipt nor a
        // second TurnStarted reached the server before the crash.
        let message_id = Uuid::new_v4();
        let prompt = Job::Input {
            run_id,
            message_id,
            mode: InputMode::Prompt,
            body: "Continue".into(),
            notices: vec![],
        };
        assert_eq!(input(&db, &prompt).await.unwrap(), Input::Deliver);
        delivered(&db, run_id, message_id).await.unwrap();
        let receipt = Client::InputAck { run_id, message_id };
        let before = get(&db, run_id).await;
        assert!(before.prompt_claimed && !before.waiting_for_prompt());
        db.pool().close().await;

        let db = Store::open(db.dir()).await.unwrap();
        let _lock = db.try_lock().unwrap();
        // Fail after the recovery event has advanced the sequence. Both
        // changes must roll back together without losing the older receipt.
        sqlx::query(
            "CREATE TRIGGER refuse_finish BEFORE UPDATE OF phase ON run
             WHEN NEW.phase='finishing' BEGIN SELECT RAISE(ABORT, 'rollback'); END",
        )
        .execute(db.pool())
        .await
        .unwrap();
        assert_eq!(recover(&db).await, Err(Error::Storage));
        assert_eq!(get(&db, run_id).await, before);
        assert!(next(&db, run_id).await == receipt);
        sqlx::query("DROP TRIGGER refuse_finish")
            .execute(db.pool())
            .await
            .unwrap();

        recover(&db).await.unwrap();
        recover(&db).await.unwrap();
        assert_eq!(start(&db, &retry(&s)).await, Err(Error::JournalConflict));
        assert!(
            launch(&db, run_id, s.command_id, true)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            acknowledge(&db, run_id, 2, true, false).await.unwrap(),
            Ack::Stored
        );
        assert_eq!(input(&db, &prompt).await.unwrap(), Input::Delivered);
        assert!(next(&db, run_id).await == receipt);
        confirmed(&db, &receipt).await.unwrap();
        assert!(
            next(&db, run_id).await
                == Client::Event {
                    run_id,
                    seq: 3,
                    event: end(outcome),
                }
        );
        assert_eq!(
            acknowledge(&db, run_id, 3, false, false).await.unwrap(),
            Ack::Closed
        );
        recover(&db).await.unwrap();
        let state = get(&db, run_id).await;
        assert_eq!((state.phase, state.acked, state.through), (phase, 3, 3));
        assert!(pending(&db, run_id).await.unwrap().is_none());
        assert!(
            launch(&db, run_id, s.command_id, true)
                .await
                .unwrap()
                .is_none()
        );
        let mut replacement = retry(&s);
        replacement.session_id = Uuid::new_v4();
        replacement.actor_id = Uuid::new_v4();
        if phase == Phase::Unknown {
            assert_eq!(start(&db, &retry(&s)).await, Err(Error::JournalConflict));
            assert_eq!(start(&db, &replacement).await, Err(Error::JournalConflict));
        } else {
            assert_eq!(
                start(&db, &replacement).await.unwrap().phase,
                Phase::Journaled
            );
        }
    }
}

#[tokio::test]
async fn cursor_cannot_skip_rewind_or_change_an_existing_decision() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    assert_eq!(
        acknowledge(&db, id, 0, false, false).await.unwrap(),
        Ack::Missing
    );
    boot(&db, &s).await;
    assert_eq!(
        append(&db, id, delta("\u{0}")).await,
        Err(Error::InvalidData)
    );
    assert_eq!(
        append(&db, id, delta(&"a".repeat(MAX_TEXT_CHARS + 1))).await,
        Err(Error::InvalidData)
    );
    let (a, b) =
        tokio::try_join!(append(&db, id, delta("a")), append(&db, id, delta("b"))).unwrap();
    assert!((a, b) == (1, 2) || (a, b) == (2, 1));
    for (cursor, continues) in [(-1, false), (0, true), (1, true), (3, false)] {
        assert_eq!(
            acknowledge(&db, id, cursor, continues, true).await,
            Err(Error::JournalConflict)
        );
    }
    assert_eq!(get(&db, id).await.acked, 0);
    acknowledge(&db, id, 1, false, true).await.unwrap();
    assert_eq!(
        acknowledge(&db, id, 0, false, true).await,
        Err(Error::JournalConflict)
    );
    assert!(matches!(next(&db, id).await, Client::Event { seq: 2, .. }));
    acknowledge(&db, id, 2, false, true).await.unwrap();
    let event = RuntimeEvent::RuntimeDisconnected {
        reason: "bad\0".into(),
        proven_stopped: false,
    };
    assert_eq!(append(&db, id, event).await.unwrap(), 3);
    assert_eq!(
        append(&db, id, delta("extra")).await,
        Err(Error::JournalConflict)
    );
    assert!(
        next(&db, id).await
            == Client::Event {
                run_id: id,
                seq: 3,
                event: RuntimeEvent::RuntimeDisconnected {
                    reason: "bad\u{fffd}".into(),
                    proven_stopped: false,
                }
            }
    );
    assert_eq!(
        acknowledge(&db, id, 3, true, true).await,
        Err(Error::JournalConflict)
    );
    assert_eq!(
        acknowledge(&db, id, 3, false, true).await.unwrap(),
        Ack::Closed
    );
    assert_eq!(get(&db, id).await.phase, Phase::Unknown);
    assert_eq!(
        acknowledge(&db, id, 3, true, false).await,
        Err(Error::JournalConflict)
    );
    assert_eq!(start(&db, &retry(&s)).await, Err(Error::JournalConflict));
}

#[tokio::test]
async fn byte_limit_leaves_room_for_two_maximum_unicode_terminal_fields() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    let text = "𐐷".repeat(MAX_TEXT_CHARS);
    let mut count = 0;
    loop {
        match append(&db, id, delta(&text)).await {
            Ok(n) => count = n,
            Err(Error::JournalFull) => break,
            _ => panic!(),
        }
        assert!(count < MAX_EVENT_BYTES / text.len() as i64);
    }
    assert!(count > 0);
    let huge = format!("{text}\0later");
    let outcome = Outcome::Failed;
    assert_eq!(
        append(
            &db,
            id,
            RuntimeEvent::TurnFinished {
                outcome,
                native_stop_reason: Some(huge.clone()),
                result: huge,
            }
        )
        .await
        .unwrap(),
        count + 1
    );
    let bytes: i64 = sqlx::query_scalar("SELECT sum(length(CAST(payload AS BLOB))) FROM run_event")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert!(bytes <= MAX_EVENT_BYTES);
    acknowledge(&db, id, count, false, true).await.unwrap();
    let clipped = format!("{text}\u{fffd}");
    assert!(
        next(&db, id).await
            == Client::Event {
                run_id: id,
                seq: count + 1,
                event: RuntimeEvent::TurnFinished {
                    outcome,
                    native_stop_reason: Some(clipped.clone()),
                    result: clipped,
                }
            }
    );
}

#[tokio::test]
async fn count_limit_rolls_back_approval_and_reserves_one_terminal_slot() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    for seq in 1..MAX_EVENTS {
        assert_eq!(append(&db, id, delta("x")).await.unwrap(), seq);
    }
    let request = RuntimeEvent::RequestPending {
        approval_id: Uuid::new_v4(),
        native_id: "expired".into(),
        kind: "test".into(),
        summary: "?".into(),
        expires_at: 1,
    };
    assert_eq!(append(&db, id, request).await, Err(Error::JournalFull));
    assert!(due_denial(&db, id, false).await.unwrap().is_none());
    assert_eq!(
        append(&db, id, end(Outcome::Interrupted)).await.unwrap(),
        MAX_EVENTS
    );
    assert_eq!(
        acknowledge(&db, id, MAX_EVENTS, false, false)
            .await
            .unwrap(),
        Ack::Closed
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM run_event")
            .fetch_one(db.pool())
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn ordered_pages_bound_admission_and_reserve_capacity_for_early_stops() {
    let (_tmp, db, s) = fixture().await;
    let mut ids = Vec::new();
    for _ in 0..MAX_STARTS {
        let s = home(s.repository_id);
        ids.push(s.run_id);
        start(&db, &s).await.unwrap();
    }
    assert!(!can_start(&db).await.unwrap());
    assert_eq!(start(&db, &s).await, Err(Error::JournalFull));
    for _ in MAX_STARTS..MAX_ACTIVE {
        let id = Uuid::new_v4();
        ids.push(id);
        stop(&db, id, Uuid::new_v4()).await.unwrap();
    }
    assert_eq!(
        stop(&db, Uuid::new_v4(), Uuid::new_v4()).await,
        Err(Error::JournalFull)
    );
    ids.sort();
    let mut after = None;
    let mut seen = Vec::new();
    loop {
        let runs = page(&db, after).await.unwrap();
        if runs.is_empty() {
            break;
        }
        assert_eq!(runs.len(), PAGE_SIZE);
        assert!(runs.iter().all(|r| r.active && r.acked == 0));
        after = runs.last().map(|r| r.run_id);
        seen.extend(runs.into_iter().map(|r| r.run_id));
    }
    assert_eq!(seen, ids);
}

#[tokio::test]
async fn closed_runs_with_late_stop_receipts_stay_on_the_replay_page() {
    let (_tmp, db, s) = fixture().await;
    let id = s.run_id;
    boot(&db, &s).await;
    finish(&db, id).await;
    let command_id = Uuid::new_v4();
    let closed = stop(&db, id, command_id).await.unwrap();
    assert_eq!(closed.phase, Phase::Terminal);
    assert_eq!(closed.through, 1);
    let cursors = page(&db, None).await.unwrap();
    assert_eq!(cursors.len(), 1);
    assert_eq!(cursors[0].run_id, id);
    assert!(!cursors[0].active);
    let receipt = Client::StopAck {
        run_id: id,
        command_id,
    };
    assert!(next(&db, id).await == receipt);
    confirmed(&db, &receipt).await.unwrap();
    assert!(page(&db, None).await.unwrap().is_empty());
}
