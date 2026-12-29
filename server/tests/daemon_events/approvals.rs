use super::*;
use akaito_server::daemon::api::RecordedDecision::{self, AllowOnce, Canceled, Deny, Expired};
use sqlx::{migrate::Migrate, sqlite::SqliteConnectOptions};

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Approval {
    decision: Option<RecordedDecision>,
    decided_at: Option<i64>,
    decided_by: Option<String>,
    responded_at: Option<i64>,
    allowed: Option<bool>,
}

async fn approval(pool: &SqlitePool, id: Uuid) -> Approval {
    sqlx::query_as(
        "SELECT decision, decided_at, decided_by, responded_at, allowed FROM approval WHERE id = ?",
    )
    .bind(id.to_string())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn decide(pool: &SqlitePool, ws: &TestWorkspace, id: Uuid, decision: RecordedDecision) {
    sqlx::query(
        "UPDATE approval SET decision = ?, decided_by = ?, decided_at = created_at
         WHERE workspace_id = ? AND id = ?",
    )
    .bind(decision)
    .bind(ws.actor_id.to_string())
    .bind(ws.workspace_id.to_string())
    .bind(id.to_string())
    .execute(pool)
    .await
    .unwrap();
}

// Simulate a previously pending request discovered by a later writer.
async fn overdue(pool: &SqlitePool, run: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary, created_at, expires_at)
         SELECT workspace_id, ?1, id, ?1, 'command', 'previous request', 1, 9 FROM run WHERE id = ?2",
    ).bind(id.to_string()).bind(run.to_string()).execute(pool).await.unwrap();
    id
}

#[tokio::test]
async fn each_request_blocks_tools_until_the_last_response_commits_and_replays_are_exact() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let allow = Uuid::new_v4();
    let deny = Uuid::new_v4();
    let a = pending(allow, "first", i64::MAX);
    let b = pending(deny, "second", i64::MAX);
    worker_read(&pool, link, &team).await.unwrap();
    for _ in 0..2 {
        assert_eq!(send(&pool, link, run, 1, &a).await, Ok((1, false)));
    }
    for reused in [
        pending(allow, "second", i64::MAX),
        pending(deny, "first", i64::MAX),
    ] {
        assert_eq!(
            send(&pool, link, run, 2, &reused).await,
            Err(IdempotencyConflict)
        );
    }
    assert_eq!(
        send(&pool, link, team.coordinator_run, 1, &a).await,
        Err(IdempotencyConflict)
    );
    send(&pool, link, run, 2, &b).await.unwrap();
    assert_eq!(state(&pool, run).await, (RunStatus::WaitingApproval, 2));
    assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
    for result in [false, true] {
        assert_eq!(
            response_ack(&pool, link, run, allow, result).await,
            Err(InvalidInput)
        );
    }
    assert_eq!(approval(&pool, allow).await.decision, None);
    decide(&pool, &ws, allow, AllowOnce).await;
    decide(&pool, &ws, deny, Deny).await;
    assert_eq!(
        response_ack(&pool, link, run, deny, true).await,
        Err(IdempotencyConflict)
    );
    response_ack(&pool, link, run, allow, true).await.unwrap();
    let receipt = approval(&pool, allow).await;
    assert!(receipt.responded_at.is_some());
    assert_eq!(receipt.allowed, Some(true));
    assert_eq!(receipt.decided_by, Some(ws.actor_id.to_string()));
    assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
    assert_eq!(
        response_ack(&pool, link, run, allow, false).await,
        Err(IdempotencyConflict)
    );
    response_ack(&pool, link, run, allow, true).await.unwrap();
    assert_eq!(approval(&pool, allow).await, receipt);

    let mut ddl = pool.acquire().await.unwrap();
    sqlx::query(
        "CREATE TRIGGER fail BEFORE UPDATE OF status ON run
         BEGIN SELECT RAISE(ABORT, 'test failure'); END",
    )
    .execute(&mut *ddl)
    .await
    .unwrap();
    assert_eq!(
        response_ack(&pool, link, run, deny, false).await,
        Err(Internal)
    );
    assert_eq!(approval(&pool, deny).await.responded_at, None);
    sqlx::query("DROP TRIGGER fail")
        .execute(&mut *ddl)
        .await
        .unwrap();
    response_ack(&pool, link, run, deny, false).await.unwrap();
    assert_eq!(approval(&pool, deny).await.allowed, Some(false));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 2));
    worker_read(&pool, link, &team).await.unwrap();

    // The same native ID can belong to a different run. A replay of
    // the original request cannot reopen it or restore waiting status.
    let other = pending(Uuid::new_v4(), "first", i64::MAX);
    send(&pool, link, team.coordinator_run, 1, &other)
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 1, &a).await, Ok((2, false)));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 2));
}

#[tokio::test]
async fn expired_requests_and_late_outcomes_preserve_the_decision_and_deadline() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let (_, foreign, _) = fixture(&pool).await;
    let foreign_id = overdue(&pool, foreign.worker_run).await;
    let run = team.worker_run;
    let late = Uuid::new_v4();
    send(&pool, link, run, 1, &pending(late, "late", 7))
        .await
        .unwrap();
    let stored = approval(&pool, late).await;
    assert_eq!(stored.decision, Some(Expired));
    assert_eq!(stored.decided_at, Some(7));
    assert_eq!(stored.decided_by, None);
    assert_eq!(stored.responded_at, None);
    assert_eq!(
        response_ack(&pool, link, run, late, true).await,
        Err(IdempotencyConflict)
    );
    let expired = overdue(&pool, run).await;
    let before = overdue(&pool, run).await;
    let after = overdue(&pool, run).await;
    for id in [before, after] {
        decide(&pool, &ws, id, AllowOnce).await;
    }
    for (id, actual) in [
        (late, false),
        (expired, false),
        (before, true),
        (after, false),
    ] {
        assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
        response_ack(&pool, link, run, id, actual).await.unwrap();
        let saved = approval(&pool, id).await;
        assert_eq!(saved.allowed, Some(actual));
        assert!(saved.responded_at.unwrap() > 9);
        response_ack(&pool, link, run, id, actual).await.unwrap();
        assert_eq!(
            response_ack(&pool, link, run, id, !actual).await,
            Err(IdempotencyConflict)
        );
        assert_eq!(approval(&pool, id).await, saved);
    }
    for id in [before, after] {
        let row = approval(&pool, id).await;
        assert_eq!(row.decision, Some(AllowOnce));
        assert_eq!(row.decided_by, Some(ws.actor_id.to_string()));
    }
    assert_eq!(approval(&pool, expired).await.decided_at, Some(9));
    assert_eq!(approval(&pool, foreign_id).await.decision, None);
    worker_read(&pool, link, &team).await.unwrap();
}

#[tokio::test]
async fn legacy_receipts_accept_only_possible_replays_and_never_guess_the_original_outcome() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    {
        let mut db = pool.acquire().await.unwrap();
        db.ensure_migrations_table().await.unwrap();
        for migration in sqlx::migrate!().iter().filter(|m| m.version < 5) {
            db.apply(migration).await.unwrap();
        }
    }
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let allow = overdue(&pool, run).await;
    let deny = overdue(&pool, run).await;
    decide(&pool, &ws, allow, AllowOnce).await;
    decide(&pool, &ws, deny, Deny).await;
    sqlx::query("UPDATE approval SET responded_at = 12")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let pool = open_database(path).await.unwrap();
    for id in [allow, deny] {
        response_ack(&pool, link, run, id, false).await.unwrap();
        let expected = if id == allow {
            Ok(())
        } else {
            Err(IdempotencyConflict)
        };
        assert_eq!(response_ack(&pool, link, run, id, true).await, expected);
        let retained = approval(&pool, id).await;
        assert_eq!(retained.responded_at, Some(12));
        assert_eq!(retained.allowed, None);
    }
}

#[tokio::test]
async fn stop_closes_requests_atomically_and_late_events_and_receipts_cannot_restore_authority() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let open = Uuid::new_v4();
    let allowed = Uuid::new_v4();
    let queued = action(
        &pool,
        &ws,
        HumanAction::Comment {
            stream: None,
            issue_id: team.issue,
            body: "next".into(),
        },
    )
    .await
    .message_id
    .unwrap();
    send(&pool, link, run, 1, &pending(open, "open", i64::MAX))
        .await
        .unwrap();
    send(&pool, link, run, 2, &pending(allowed, "allowed", i64::MAX))
        .await
        .unwrap();
    decide(&pool, &ws, allowed, AllowOnce).await;
    let expired = overdue(&pool, run).await;
    let stop = || HumanAction::StopRun { target_run_id: run };
    let mut ddl = pool.acquire().await.unwrap();
    sqlx::query(
        "CREATE TRIGGER fail BEFORE INSERT ON command
         BEGIN SELECT RAISE(ABORT, 'test failure'); END",
    )
    .execute(&mut *ddl)
    .await
    .unwrap();
    assert_eq!(
        human(&pool, ws.identity, ws.workspace_id, Uuid::new_v4(), stop()).await,
        Err(Internal)
    );
    assert_eq!(state(&pool, run).await, (RunStatus::WaitingApproval, 2));
    assert_eq!(approval(&pool, open).await.decision, None);
    assert_eq!(approval(&pool, expired).await.decision, None);
    sqlx::query("DROP TRIGGER fail")
        .execute(&mut *ddl)
        .await
        .unwrap();
    action(&pool, &ws, stop()).await;
    let overdue = approval(&pool, expired).await;
    assert_eq!(overdue.decision, Some(Expired));
    assert_eq!(overdue.decided_at, Some(9));
    let late = Uuid::new_v4();
    send(&pool, link, run, 3, &pending(late, "late", i64::MAX))
        .await
        .unwrap();
    for id in [open, late] {
        let canceled = approval(&pool, id).await;
        assert_eq!(canceled.decision, Some(Canceled));
        assert_eq!(canceled.decided_by, None);
        assert_eq!(
            response_ack(&pool, link, run, id, true).await,
            Err(IdempotencyConflict)
        );
        response_ack(&pool, link, run, id, false).await.unwrap();
    }
    response_ack(&pool, link, run, expired, false)
        .await
        .unwrap();
    response_ack(&pool, link, run, allowed, true).await.unwrap();
    assert_eq!(approval(&pool, allowed).await.decision, Some(AllowOnce));
    assert_eq!(state(&pool, run).await, (RunStatus::Canceling, 3));
    assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
    let success = finished(Outcome::Succeeded);
    assert_eq!(send(&pool, link, run, 4, &success).await, Err(InvalidInput));
    send(&pool, link, run, 4, &turns::worker_started(team.tree))
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 5, &success).await, Ok((5, false)));
    response_ack(&pool, link, run, allowed, true).await.unwrap();
    assert_eq!(state(&pool, run).await, (RunStatus::Succeeded, 5));
    let delivery: String = sqlx::query_scalar("SELECT delivery FROM message WHERE id = ?")
        .bind(queued)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(delivery, "queued");
}

#[tokio::test]
async fn disconnect_revokes_authority_and_only_proven_shutdown_releases_ownership() {
    for (proven_stopped, status) in [(false, RunStatus::Unknown), (true, RunStatus::Interrupted)] {
        let (_dir, pool) = database().await;
        let (ws, team, link) = fixture(&pool).await;
        let run = team.worker_run;
        action(
            &pool,
            &ws,
            HumanAction::Comment {
                stream: None,
                issue_id: team.issue,
                body: "continue".into(),
            },
        )
        .await;
        let request = Uuid::new_v4();
        send(&pool, link, run, 1, &pending(request, "command", i64::MAX))
            .await
            .unwrap();
        let expired = overdue(&pool, run).await;
        let disconnected = RuntimeEvent::RuntimeDisconnected {
            proven_stopped,
            reason: "private reason".into(),
        };
        for _ in 0..2 {
            assert_eq!(
                send(&pool, link, run, 2, &disconnected).await,
                Ok((2, false))
            );
        }
        assert_eq!(
            send(&pool, link, run, 3, &finished(Outcome::Succeeded)).await,
            Err(InvalidInput)
        );
        assert_eq!(approval(&pool, expired).await.decided_at, Some(9));
        assert_eq!(approval(&pool, request).await.decision, Some(Canceled));
        response_ack(&pool, link, run, request, false)
            .await
            .unwrap();
        response_ack(&pool, link, run, expired, false)
            .await
            .unwrap();
        assert_eq!(state(&pool, run).await, (status, 2));
        assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
        let durable: (String, bool, i64, i64) = sqlx::query_as(
            "SELECT native_stop_reason, ended_at IS NOT NULL,
                    (SELECT count(*) FROM message WHERE kind = 'result' AND body = ''),
                    (SELECT count(*) FROM message WHERE kind = 'notice')
             FROM run WHERE id = ? AND credential_hash IS NULL",
        )
        .bind(run.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let results = i64::from(proven_stopped);
        assert_eq!(
            durable,
            ("private reason".into(), proven_stopped, results, results)
        );
        let restart = human(
            &pool,
            ws.identity,
            ws.workspace_id,
            Uuid::new_v4(),
            HumanAction::StartIssue {
                issue_id: team.issue,
                fresh: false,
            },
        )
        .await;
        if proven_stopped {
            assert_ne!(restart.unwrap().run_id.unwrap(), run.to_string());
        } else {
            assert_eq!(restart, Err(ErrorCode::RunUnknown));
        }
    }
}

#[tokio::test]
async fn a_pending_approval_blocks_continuation_even_when_the_turn_succeeds() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    action(
        &pool,
        &ws,
        HumanAction::Comment {
            stream: None,
            issue_id: team.issue,
            body: "queued".into(),
        },
    )
    .await;
    let id = Uuid::new_v4();
    send(&pool, link, run, 1, &turns::worker_started(team.tree))
        .await
        .unwrap();
    send(&pool, link, run, 2, &pending(id, "command", i64::MAX))
        .await
        .unwrap();
    assert_eq!(
        send(&pool, link, run, 3, &finished(Outcome::Succeeded)).await,
        Ok((3, false))
    );
    assert_eq!(approval(&pool, id).await.decision, Some(Canceled));
    assert_eq!(state(&pool, run).await, (RunStatus::Succeeded, 3));
}

#[tokio::test]
async fn competing_receipts_cannot_change_a_matching_run_and_request_in_another_workspace() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let foreign = Team::create(&pool, &other, 1).await;
    sqlx::query("UPDATE run SET id = ? WHERE workspace_id = ? AND id = ?")
        .bind(run.to_string())
        .bind(other.workspace_id.to_string())
        .bind(foreign.worker_run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    record_launch(&pool, other.workspace_id, run).await;
    let other_link = connect(&pool, other.workspace_id, other.daemon_id).await;
    let id = Uuid::new_v4();
    let local = pending(id, "same", i64::MAX);
    let remote = pending(id, "same", 1);
    send(&pool, link, run, 1, &local).await.unwrap();
    send(&pool, other_link, run, 1, &remote).await.unwrap();
    assert_eq!(
        send(&pool, link, run, 1, &remote).await,
        Err(IdempotencyConflict)
    );
    assert_eq!(
        send(&pool, other_link, run, 1, &local).await,
        Err(IdempotencyConflict)
    );
    decide(&pool, &ws, id, AllowOnce).await;
    let (yes, no) = tokio::join!(
        response_ack(&pool, link, run, id, true),
        response_ack(&pool, link, run, id, false)
    );
    assert!(matches!(
        (yes, no),
        (Ok(()), Err(IdempotencyConflict)) | (Err(IdempotencyConflict), Ok(()))
    ));
    send(&pool, link, run, 2, &turns::worker_started(team.tree))
        .await
        .unwrap();
    send(&pool, link, run, 3, &finished(Outcome::Succeeded))
        .await
        .unwrap();
    let rows: Vec<(RunStatus, i64, RecordedDecision, Option<bool>)> = sqlx::query_as(
        "SELECT r.status, r.event_cursor, a.decision, a.allowed FROM run r
         JOIN approval a ON a.workspace_id = r.workspace_id AND a.run_id = r.id
         WHERE r.id = ? AND a.id = ? ORDER BY r.workspace_id = ? DESC",
    )
    .bind(run.to_string())
    .bind(id.to_string())
    .bind(ws.workspace_id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (RunStatus::Succeeded, 3, AllowOnce, Some(yes.is_ok())),
            (RunStatus::WaitingApproval, 1, Expired, None),
        ]
    );
}

#[tokio::test]
async fn withdrawal_affects_only_the_matching_unanswered_request_and_never_reverses_stop() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let id = Uuid::new_v4();
    let withdrawn = |approval_id| RuntimeEvent::RequestWithdrawn { approval_id };
    send(&pool, link, run, 1, &pending(id, "first", i64::MAX))
        .await
        .unwrap();
    assert_eq!(
        send(&pool, link, team.coordinator_run, 1, &withdrawn(id)).await,
        Err(InvalidInput)
    );
    assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
    send(&pool, link, run, 2, &withdrawn(id)).await.unwrap();
    worker_read(&pool, link, &team).await.unwrap();
    assert_eq!(approval(&pool, id).await.decision, Some(Canceled));

    let granted = Uuid::new_v4();
    send(&pool, link, run, 3, &pending(granted, "next", i64::MAX))
        .await
        .unwrap();
    decide(&pool, &ws, granted, AllowOnce).await;
    response_ack(&pool, link, run, granted, true).await.unwrap();
    assert_eq!(
        send(&pool, link, run, 4, &withdrawn(granted)).await,
        Err(InvalidInput)
    );
    assert_eq!(approval(&pool, granted).await.allowed, Some(true));

    let last = Uuid::new_v4();
    send(&pool, link, run, 4, &pending(last, "last", i64::MAX))
        .await
        .unwrap();
    action(&pool, &ws, HumanAction::StopRun { target_run_id: run }).await;
    send(&pool, link, run, 5, &withdrawn(last)).await.unwrap();
    assert_eq!(state(&pool, run).await, (RunStatus::Canceling, 5));
    assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
}
