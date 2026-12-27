use super::*;

async fn allow(machine: &Machine, run: Uuid, seq: i64) -> Uuid {
    let id = Uuid::new_v4();
    machine.send(run, seq, pending(id, i64::MAX)).await;
    sqlx::query(
        "UPDATE approval SET decision = 'allow_once', decided_by = ?, decided_at = created_at WHERE id = ?",
    ).bind(machine.ws.actor_id.to_string()).bind(id.to_string()).execute(&machine.pool).await.unwrap();
    id
}

#[tokio::test]
async fn stop_then_response_then_input_then_frozen_start_and_fifo_admission() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let (home, _) = machine.chat("home").await;
    let lead = machine.next().await;
    assert_eq!(machine.ack(&lead, 1).await, Ok(true));
    machine.send(home, 1, turn(&lead, true)).await;
    let worker = machine.start(machine.issue().await).await;
    let frozen = machine.next().await;
    assert_eq!(frozen.run_id, worker);
    let later = machine.start(machine.issue().await).await;
    let last = machine.start(machine.issue().await).await;
    let canceled = machine.start(machine.issue().await).await;
    let (_, follow) = machine.chat("follow").await;
    let approval = allow(&machine, home, 2).await;
    assert_eq!(machine.ack(&lead, 1).await, Ok(true));
    machine.stop(canceled).await;
    let Job::Stop { command_id, run_id } = machine.job(true, &[home]).await else {
        panic!("expected stop")
    };
    assert_eq!(run_id, canceled);
    stop_ack(&pool, machine.link, command_id, canceled)
        .await
        .unwrap();
    machine.send(canceled, 1, finish(Outcome::Canceled)).await;
    for _ in 0..2 {
        assert!(
            machine.job(true, &[home]).await
                == Job::Respond {
                    run_id: home,
                    approval_id: approval,
                    allow: true,
                }
        );
    }
    response_ack(&pool, machine.link, home, approval, true)
        .await
        .unwrap();
    assert!(
        machine.job(true, &[home]).await
            == Job::Input {
                run_id: home,
                message_id: follow,
                mode: InputMode::Steer,
                body: "follow".into(),
                notices: vec![],
            }
    );
    input_ack(&pool, machine.link, home, follow).await.unwrap();
    assert!(machine.next().await == frozen);
    assert_eq!(machine.ack(&frozen, 2).await, Ok(true));
    assert!(matches!(machine.job(true, &[home]).await, Job::Idle {}));

    allow(&machine, home, 3).await;
    machine.stop(home).await;
    let Job::Stop { command_id, run_id } = machine.job(false, &[]).await else {
        panic!("expected stop")
    };
    assert_eq!(run_id, home);
    stop_ack(&pool, machine.link, command_id, home)
        .await
        .unwrap();
    assert_eq!(machine.status(home).await, RunStatus::Canceling);
    assert!(matches!(machine.job(true, &[home]).await, Job::Idle {}));
    machine.send(worker, 1, finish(Outcome::Failed)).await;
    let next = machine.next().await;
    assert_eq!(next.run_id, later);
    assert_eq!(machine.ack(&next, 3).await, Ok(true));
    machine.send(later, 1, finish(Outcome::Failed)).await;
    assert_eq!(machine.next().await.run_id, last);
}

async fn past_request(machine: &Machine, run: Uuid, allowed: bool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary, created_at, expires_at,
                               decision, decided_at, decided_by)
         VALUES (?, ?, ?, ?, 'write', 'past', 1, 3, ?, ?, ?)",
    )
    .bind(machine.ws.workspace_id.to_string())
    .bind(id.to_string())
    .bind(run.to_string())
    .bind(id.to_string())
    .bind(allowed.then_some("allow_once"))
    .bind(allowed.then_some(2_i64))
    .bind(allowed.then_some(machine.ws.actor_id.to_string()))
    .execute(&machine.pool).await.unwrap();
    id
}

#[tokio::test]
async fn expiry_is_scoped_to_the_authenticated_machine_and_preserves_a_late_human_grant() {
    let (_dir, pool) = database().await;
    let mut machine = Machine::create(&pool).await;
    let (run, _) = machine.chat("work").await;
    let start = machine.next().await;
    assert_eq!(machine.ack(&start, 9).await, Ok(true));
    let future = Uuid::new_v4();
    machine.send(run, 1, pending(future, i64::MAX)).await;
    let before = past_request(&machine, run, true).await;
    let unanswered = past_request(&machine, run, false).await;

    let sibling = Uuid::new_v4();
    sqlx::query("INSERT INTO daemon (workspace_id, id, name) VALUES (?, ?, 'Other')")
        .bind(machine.ws.workspace_id.to_string())
        .bind(sibling.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let sibling = connect(&pool, machine.ws.workspace_id, sibling).await;
    let stale = machine.link;
    machine.link = connect(&pool, machine.ws.workspace_id, machine.ws.daemon_id).await;
    assert!(matches!(
        poll(&pool, stale, false, &[]).await,
        Err(Unauthorized)
    ));
    assert!(matches!(
        poll(&pool, sibling, false, &[]).await,
        Ok(Server::Work { job: Job::Idle {} })
    ));
    let pending_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM approval WHERE decision IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pending_count, 2);

    for approval_id in [before, unanswered] {
        assert!(
            machine.job(false, &[]).await
                == Job::Respond {
                    run_id: run,
                    approval_id,
                    allow: false
                }
        );
        response_ack(&pool, machine.link, run, approval_id, false)
            .await
            .unwrap();
    }
    assert!(matches!(machine.job(true, &[run]).await, Job::Idle {}));
    let stored: Vec<(Option<String>, Option<i64>, Option<bool>)> = sqlx::query_as(
        "SELECT decision, decided_at, allowed FROM approval ORDER BY created_at, rowid",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        stored,
        [
            (Some("allow_once".into()), Some(2), Some(false)),
            (Some("expired".into()), Some(3), Some(false)),
            (None, None, None),
        ]
    );
}

#[tokio::test]
async fn withdrawal_replays_without_a_receipt_and_unblocks_the_machine() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let (run, _) = machine.chat("home").await;
    let start = machine.next().await;
    assert_eq!(machine.ack(&start, 1).await, Ok(true));
    machine.send(run, 1, turn(&start, false)).await;
    let (_, follow) = machine.chat("follow").await;
    let worker = machine.start(machine.issue().await).await;
    let first = allow(&machine, run, 2).await;
    let second = allow(&machine, run, 3).await;
    let response = |approval_id| Job::Respond {
        run_id: run,
        approval_id,
        allow: true,
    };
    assert!(machine.job(true, &[]).await == response(first));

    let withdrawn = RuntimeEvent::RequestWithdrawn { approval_id: first };
    for _ in 0..2 {
        machine.send(run, 4, withdrawn.clone()).await;
        assert_eq!(machine.status(run).await, RunStatus::WaitingApproval);
        assert!(machine.job(true, &[]).await == response(second));
    }
    assert_eq!(
        response_ack(&pool, machine.link, run, first, true).await,
        Err(NotFound)
    );
    let state: (String, bool, bool, bool) = sqlx::query_as(
        "SELECT decision, withdrawn_at IS NOT NULL, responded_at IS NULL, allowed IS NULL
         FROM approval WHERE id = ?",
    )
    .bind(first.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, ("allow_once".into(), true, true, true));
    response_ack(&pool, machine.link, run, second, true)
        .await
        .unwrap();
    assert_eq!(machine.status(run).await, RunStatus::Running);
    assert!(machine.send(run, 5, finish(Outcome::Succeeded)).await);
    assert!(matches!(machine.job(true, &[]).await, Job::Input {
        run_id, message_id, mode: InputMode::Prompt, ..
    } if (run_id, message_id) == (run, follow)));
    input_ack(&pool, machine.link, run, follow).await.unwrap();
    let next = machine.next().await;
    assert_eq!(next.run_id, worker);
    assert_eq!(machine.ack(&next, 2).await, Ok(true));
}
