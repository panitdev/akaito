use super::*;

#[tokio::test]
async fn a_missed_steer_becomes_a_prompt_once_and_only_after_a_successful_turn() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let (run, origin) = machine.chat("begin").await;
    let (_, first) = machine.chat("first").await;
    let (_, second) = machine.chat("second").await;
    let start = machine.next().await;
    assert!(start.recent.is_empty());
    assert_eq!(machine.ack(&start, 1).await, Ok(true));
    for bad in [vec![run, run], vec![run; PAGE_SIZE + 1]] {
        assert!(matches!(
            poll(&pool, machine.link, false, &bad).await,
            Err(InvalidInput)
        ));
    }
    for message in [origin, first, second] {
        assert_eq!(
            input_ack(&pool, machine.link, run, message).await,
            Err(NotFound)
        );
    }
    assert!(matches!(machine.job(true, &[run]).await, Job::Idle {}));
    machine.send(run, 1, turn(&start, true)).await;
    assert!(matches!(
        machine.job(false, &[Uuid::new_v4()]).await,
        Job::Idle {}
    ));
    assert_eq!(
        input_ack(&pool, machine.link, run, origin).await,
        Err(NotFound)
    );
    machine
        .send(
            run,
            2,
            RuntimeEvent::TextDelta {
                text: "작업".into(),
            },
        )
        .await;
    for _ in 0..2 {
        assert!(
            machine.job(false, &[run]).await
                == Job::Input {
                    run_id: run,
                    message_id: first,
                    mode: InputMode::Steer,
                    body: "first".into(),
                    notices: vec![],
                }
        );
    }
    let (a, b) = tokio::join!(
        input_ack(&pool, machine.link, run, first),
        input_ack(&pool, machine.link, run, first),
    );
    a.unwrap();
    b.unwrap();
    assert!(
        machine.job(false, &[run]).await
            == Job::Input {
                run_id: run,
                message_id: second,
                mode: InputMode::Steer,
                body: "second".into(),
                notices: vec![],
            }
    );
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
    assert!(machine.send(run, 3, finish(Outcome::Succeeded)).await);
    let (runs, _) = machine.synced(&[cursor(run)], None).await;
    assert_eq!(
        runs,
        vec![RemoteCursor {
            run_id: run,
            cursor: 3,
            status: RunStatus::Running,
            turn_continues: true
        }]
    );
    let (_, third) = machine.chat("third").await;
    for _ in 0..2 {
        assert!(
            machine.job(false, &[]).await
                == Job::Input {
                    run_id: run,
                    message_id: second,
                    mode: InputMode::Prompt,
                    body: "second".into(),
                    notices: vec![],
                }
        );
    }
    input_ack(&pool, machine.link, run, second).await.unwrap();
    assert!(matches!(machine.job(false, &[run]).await, Job::Idle {}));
    machine.send(run, 4, turn(&start, false)).await;
    assert!(matches!(machine.job(false, &[run]).await, Job::Idle {}));
    assert!(machine.send(run, 5, finish(Outcome::Succeeded)).await);
    assert!(
        machine.job(false, &[run]).await
            == Job::Input {
                run_id: run,
                message_id: third,
                mode: InputMode::Prompt,
                body: "third".into(),
                notices: vec![],
            }
    );
    machine.send(run, 6, turn(&start, false)).await;
    input_ack(&pool, machine.link, run, third).await.unwrap();
    machine.chat("never delivered").await;
    assert!(!machine.send(run, 7, finish(Outcome::Failed)).await);
    input_ack(&pool, machine.link, run, first).await.unwrap();
    assert!(matches!(machine.job(true, &[run]).await, Job::Idle {}));
    machine.chat("restart").await;
    let retry = machine.next().await;
    assert_eq!(retry.session_id, start.session_id);
    assert_eq!(retry.last_result.as_deref(), Some("작업 결과"));
    let history: Vec<_> = retry.recent.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        history,
        [
            "begin",
            "first",
            "second",
            "third",
            "never delivered",
            "작업 결과"
        ]
    );
}

#[tokio::test]
async fn every_operation_and_receipt_rechecks_scope_and_generation() {
    let (_dir, pool) = database().await;
    let mut machine = Machine::create(&pool).await;
    let foreign = Machine::create(&pool).await;
    let sibling = Uuid::new_v4();
    sqlx::query("INSERT INTO daemon (workspace_id, id, name) VALUES (?, ?, 'Other')")
        .bind(machine.ws.workspace_id.to_string())
        .bind(sibling.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let sibling = connect(&pool, machine.ws.workspace_id, sibling).await;
    let (run, _) = machine.chat("begin").await;
    let start = machine.next().await;
    assert_eq!(machine.ack(&start, 1).await, Ok(true));
    machine.send(run, 1, turn(&start, true)).await;
    let (_, message) = machine.chat("follow").await;
    assert!(matches!(
        machine.job(false, &[run]).await,
        Job::Input { .. }
    ));
    let other_run = machine.start(machine.issue().await).await;
    machine.stop(other_run).await;
    let Job::Stop { command_id, .. } = machine.job(true, &[]).await else {
        panic!("stop")
    };
    let stale = machine.link;
    machine.link = connect(&pool, machine.ws.workspace_id, machine.ws.daemon_id).await;
    for (link, error) in [
        (stale, Unauthorized),
        (foreign.link, NotFound),
        (sibling, NotFound),
    ] {
        let work = poll(&pool, link, true, &[run]).await;
        if link == stale {
            assert!(matches!(work, Err(Unauthorized)));
        } else {
            assert!(matches!(work, Ok(Server::Work { job: Job::Idle {} })));
        }
        assert!(matches!(sync(&pool, link, &[cursor(run)], None).await, Err(e) if e == error));
        assert_eq!(lost(&pool, link, run).await, Err(error));
        assert!(
            matches!(start_ack(&pool, link, start.command_id, run, &Secret([1;32])).await, Err(e) if e == error)
        );
        assert_eq!(
            stop_ack(&pool, link, command_id, other_run).await,
            Err(error)
        );
        assert_eq!(input_ack(&pool, link, run, message).await, Err(error));
    }
    assert!(matches!(
        start_ack(
            &pool,
            machine.link,
            start.command_id,
            other_run,
            &Secret([1; 32])
        )
        .await,
        Err(NotFound)
    ));
    assert_eq!(
        stop_ack(&pool, machine.link, command_id, run).await,
        Err(NotFound)
    );
    assert_eq!(
        input_ack(&pool, machine.link, other_run, message).await,
        Err(NotFound)
    );
    assert_eq!(machine.status(run).await, RunStatus::Running);
    let saved: (bool, String) = sqlx::query_as(
        "SELECT c.acked_at IS NULL, m.delivery FROM command c, message m WHERE c.id = ? AND m.id = ?",
    ).bind(command_id.to_string()).bind(message.to_string()).fetch_one(&pool).await.unwrap();
    assert_eq!(saved, (true, "steer".into()));
    stop_ack(&pool, machine.link, command_id, other_run)
        .await
        .unwrap();
    input_ack(&pool, machine.link, run, message).await.unwrap();
    sqlx::query("UPDATE daemon SET connection_id = NULL, credential_hash = NULL, revoked_at = 2 WHERE id = ?")
        .bind(machine.ws.daemon_id.to_string()).execute(&pool).await.unwrap();
    assert_eq!(machine.ack(&start, 1).await, Err(Unauthorized));
    assert_eq!(
        input_ack(&pool, machine.link, run, message).await,
        Err(Unauthorized)
    );
    assert_eq!(
        stop_ack(&pool, machine.link, command_id, other_run).await,
        Err(Unauthorized)
    );
    assert!(matches!(
        poll(&pool, machine.link, true, &[]).await,
        Err(Unauthorized)
    ));
}

#[tokio::test]
async fn steering_uses_the_last_turn_boundary_through_thousands_of_deltas() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&pool).await.unwrap();
    let machine = Machine::create(&pool).await;
    let (run, _) = machine.chat("begin").await;
    let lead = machine.next().await;
    assert_eq!(machine.ack(&lead, 1).await, Ok(true));
    machine.send(run, 1, turn(&lead, true)).await;
    // Keep the contiguous-cursor trigger in force while loading progress.
    sqlx::raw_sql(
        "CREATE TEMP TRIGGER apply_delta AFTER INSERT ON run_event BEGIN
             UPDATE run SET event_cursor = NEW.seq
             WHERE workspace_id = NEW.workspace_id AND id = NEW.run_id;
         END;
         WITH RECURSIVE n(x) AS (SELECT 2 UNION ALL SELECT x+1 FROM n WHERE x < 4001)
         INSERT INTO run_event (workspace_id, run_id, seq, payload, created_at)
         SELECT workspace_id, id, x, json_object('type', 'text_delta', 'text', 'test'), x
         FROM run, n;
         DROP TRIGGER apply_delta;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (rows, _) = machine.synced(&[], None).await;
    assert_eq!(rows[0].cursor, 4001);
    let (_, message) = machine.chat("steer").await;
    for analyzed in [false, true] {
        if analyzed {
            sqlx::query("ANALYZE").execute(&pool).await.unwrap();
        }
        assert!(matches!(machine.bounded_job(false, &[run]).await,
            Job::Input { message_id, mode: InputMode::Steer, .. } if message_id == message));
    }
}
