use super::*;

#[tokio::test]
async fn sync_combines_bounded_active_pages_and_requested_history_without_duplicates() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let other = Machine::create(&pool).await;
    let foreign = other.chat("private").await.0;
    let mut active = vec![machine.chat("home").await.0];
    for _ in 0..PAGE_SIZE {
        active.push(machine.start(machine.issue().await).await);
    }
    active.sort();
    let mut local = Vec::new();
    let mut tx = pool.begin().await.unwrap();
    for _ in 0..PAGE_SIZE {
        let run = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id,
                 session_id, daemon_id, repository_id, worktree_id, initiated_by, status, created_at, ended_at)
             SELECT workspace_id, ?, department_id, issue_id, actor_id, session_id, daemon_id,
                    repository_id, worktree_id, initiated_by, 'interrupted', 1, 2 FROM run WHERE id = ?",
        )
        .bind(run.to_string()).bind(active[0].to_string()).execute(&mut *tx).await.unwrap();
        local.push(cursor(run));
    }
    tx.commit().await.unwrap();
    let (runs, next) = machine.synced(&local, None).await;
    assert_eq!(runs.len(), 2 * PAGE_SIZE);
    assert_eq!(next, Some(active[PAGE_SIZE - 1]));
    assert_eq!(
        runs.iter()
            .filter(|item| item.status == RunStatus::Interrupted)
            .count(),
        PAGE_SIZE
    );
    let (first, _) = machine.synced(&[cursor(active[0])], None).await;
    assert_eq!(
        first.iter().map(|item| item.run_id).collect::<Vec<_>>(),
        active[..PAGE_SIZE]
    );
    let (last, end) = machine.synced(&[cursor(active[PAGE_SIZE])], next).await;
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].run_id, active[PAGE_SIZE]);
    assert_eq!(end, None);

    for invalid in [Uuid::new_v4(), foreign] {
        assert!(matches!(
            sync(
                &pool,
                machine.link,
                &[cursor(active[0]), cursor(invalid)],
                None
            )
            .await,
            Err(NotFound)
        ));
        assert!(matches!(
            sync(&pool, machine.link, &[], Some(invalid)).await,
            Err(NotFound)
        ));
        assert_eq!(lost(&pool, machine.link, invalid).await, Err(NotFound));
    }
    local.push(cursor(active[0]));
    for bad in [
        local,
        vec![cursor(active[0]), cursor(active[0])],
        vec![LocalCursor {
            acked: 1,
            ..cursor(active[0])
        }],
    ] {
        assert!(matches!(
            sync(&pool, machine.link, &bad, None).await,
            Err(InvalidInput)
        ));
    }
    assert_eq!(machine.status(active[0]).await, RunStatus::Queued);
}

#[tokio::test]
async fn missing_unlaunched_stops_repeat_until_the_sequenced_terminal_even_after_stop_ack() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    for admitted in [false, true] {
        let run = machine.start(machine.issue().await).await;
        let command: String = sqlx::query_scalar("SELECT id FROM command WHERE run_id = ?")
            .bind(run.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
        let start = command.parse().unwrap();
        if admitted {
            assert_eq!(machine.next().await.command_id, start);
        }
        machine.stop(run).await;
        let Job::Stop { command_id, run_id } = machine.job(false, &[]).await else {
            panic!("expected stop")
        };
        assert_eq!(run_id, run);
        assert_eq!(
            stop_ack(&pool, machine.link, start, run).await,
            Err(NotFound)
        );
        assert!(matches!(
            start_ack(&pool, machine.link, command_id, run, &Secret([5; 32])).await,
            Err(NotFound)
        ));
        for _ in 0..2 {
            stop_ack(&pool, machine.link, command_id, run)
                .await
                .unwrap();
            assert!(matches!(
                start_ack(&pool, machine.link, start, run, &Secret([5; 32])).await,
                Ok(Server::Launch { launch: false, .. })
            ));
            lost(&pool, machine.link, run).await.unwrap();
            assert_eq!(machine.status(run).await, RunStatus::Canceling);
            assert!(machine.job(true, &[]).await == Job::Stop { command_id, run_id });
        }
        let authorized: bool =
            sqlx::query_scalar("SELECT acked_at IS NOT NULL FROM command WHERE id = ?")
                .bind(command)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(!authorized);
        machine.send(run, 1, finish(Outcome::Canceled)).await;
        lost(&pool, machine.link, run).await.unwrap();
        stop_ack(&pool, machine.link, command_id, run)
            .await
            .unwrap();
        assert_eq!(machine.status(run).await, RunStatus::Canceled);
        assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
    }
}

#[tokio::test]
async fn loss_after_launch_reserves_the_writer_and_slot_even_at_cursor_zero() {
    let (_dir, pool) = database().await;
    for previous in [
        RunStatus::Running,
        RunStatus::WaitingApproval,
        RunStatus::Canceling,
    ] {
        let machine = Machine::create(&pool).await;
        let issue = machine.issue().await;
        let run = machine.start(issue).await;
        let queued = machine.start(machine.issue().await).await;
        let start = machine.next().await;
        assert_eq!(start.run_id, run);
        assert_eq!(machine.ack(&start, previous as u8).await, Ok(true));
        match previous {
            RunStatus::Canceling => machine.stop(run).await,
            RunStatus::WaitingApproval => {
                machine
                    .send(run, 1, pending(Uuid::new_v4(), i64::MAX))
                    .await;
            }
            _ => {}
        }
        assert_eq!(machine.status(run).await, previous);
        let (a, b) = tokio::join!(
            lost(&pool, machine.link, run),
            lost(&pool, machine.link, run)
        );
        a.unwrap();
        b.unwrap();
        assert_eq!(machine.status(run).await, RunStatus::Unknown);
        assert_eq!(machine.ack(&start, previous as u8).await, Ok(false));
        assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
        assert_eq!(machine.status(queued).await, RunStatus::Queued);
        let home = machine.chat("still usable").await.0;
        assert_eq!(machine.next().await.run_id, home);
        let state: (bool, i64, i64) = sqlx::query_as(
            "SELECT credential_hash IS NULL AND ended_at IS NULL,
                    (SELECT count(*) FROM activity WHERE run_id = r.id AND action = 'run_unknown'),
                    (SELECT count(*) FROM approval WHERE run_id = r.id AND decision IS NULL)
             FROM run r WHERE r.id = ?",
        )
        .bind(run.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(state, (true, 1, 0));
        let result = human(
            &pool,
            machine.ws.identity,
            machine.ws.workspace_id,
            Uuid::new_v4(),
            HumanAction::StartIssue {
                issue_id: issue,
                fresh: true,
            },
        )
        .await;
        assert_eq!(result, Err(ErrorCode::RunUnknown));
    }
}

#[tokio::test]
async fn racing_stop_and_start_ack_leave_one_durable_recovery_decision() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let (run, _) = machine.chat("go").await;
    let start = machine.next().await;
    let (launch, ()) = tokio::join!(machine.ack(&start, 22), machine.stop(run));
    let launched = launch.unwrap();
    assert_eq!(machine.status(run).await, RunStatus::Canceling);
    assert_eq!(machine.ack(&start, 22).await, Ok(false));
    let recorded: (bool, bool) = sqlx::query_as(
        "SELECT c.acked_at IS NOT NULL, r.credential_hash IS NOT NULL
         FROM command c JOIN run r ON r.workspace_id = c.workspace_id AND r.id = c.run_id
         WHERE c.id = ?",
    )
    .bind(start.command_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(recorded, (launched, launched));
    lost(&pool, machine.link, run).await.unwrap();
    if launched {
        assert_eq!(machine.status(run).await, RunStatus::Unknown);
        assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
    } else {
        assert_eq!(machine.status(run).await, RunStatus::Canceling);
        assert!(matches!(machine.job(true, &[]).await, Job::Stop { run_id, .. } if run_id == run));
    }
}
