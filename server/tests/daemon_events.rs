pub mod support;

use akaito_protocol::{Outcome, RuntimeEvent, Server};
use akaito_server::{
    daemon::{
        Connection,
        events::{event, response_ack},
    },
    open_database,
    product::{
        ErrorCode::{self, IdempotencyConflict, Internal, InvalidInput, NotFound, Unauthorized},
        HumanAction, Receipt,
        dispatch::{agent, human},
        runs::RunStatus,
        scope::RunCredential,
    },
};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use support::{Team, TestWorkspace, database};
use uuid::Uuid;

async fn connect(pool: &SqlitePool, workspace_id: Uuid, daemon_id: Uuid) -> Connection {
    let connection_id = Uuid::new_v4();
    let updated = sqlx::query(
        "UPDATE daemon SET paired_at = 1, credential_hash = randomblob(32), connection_id = ?
         WHERE workspace_id = ? AND id = ?",
    )
    .bind(connection_id.to_string())
    .bind(workspace_id.to_string())
    .bind(daemon_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(updated.rows_affected(), 1);
    Connection {
        workspace_id,
        daemon_id,
        connection_id,
    }
}

async fn fixture(pool: &SqlitePool) -> (TestWorkspace, Team, Connection) {
    let ws = TestWorkspace::create(pool, IdentityId::new()).await;
    let team = Team::create(pool, &ws, 1).await;
    let link = connect(pool, ws.workspace_id, ws.daemon_id).await;
    // Give the M1 fixture a durable launch acknowledgement for each running session.
    for run in [team.coordinator_run, team.worker_run] {
        record_launch(pool, ws.workspace_id, run).await;
    }
    sqlx::query("UPDATE message SET delivery = 'prompt', delivery_run_id = ? WHERE id = ?")
        .bind(team.coordinator_run.to_string())
        .bind(team.origin.to_string())
        .execute(pool)
        .await
        .unwrap();
    (ws, team, link)
}

async fn record_launch(pool: &SqlitePool, workspace: Uuid, run: Uuid) {
    sqlx::query(
            "INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at, payload, acked_at)
             SELECT workspace_id, ?, id, daemon_id, 'start', created_at, '{}', started_at
             FROM run WHERE workspace_id = ? AND id = ?",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(workspace.to_string())
        .bind(run.to_string())
        .execute(pool).await.unwrap();
}

async fn send(
    pool: &SqlitePool,
    link: Connection,
    run: Uuid,
    seq: i64,
    value: &RuntimeEvent,
) -> Result<(i64, bool), ErrorCode> {
    let Server::EventAck {
        run_id,
        cursor,
        turn_continues,
    } = event(pool, link, run, seq, value).await?
    else {
        panic!("expected event acknowledgement")
    };
    assert_eq!(run_id, run);
    Ok((cursor, turn_continues))
}

async fn state(pool: &SqlitePool, run: Uuid) -> (RunStatus, i64) {
    sqlx::query_as("SELECT status, event_cursor FROM run WHERE id = ?")
        .bind(run.to_string())
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn action(pool: &SqlitePool, ws: &TestWorkspace, action: HumanAction) -> Receipt {
    human(pool, ws.identity, ws.workspace_id, Uuid::new_v4(), action)
        .await
        .unwrap()
}

async fn worker_read(pool: &SqlitePool, link: Connection, team: &Team) -> Result<(), ErrorCode> {
    let run = team.worker_run;
    let credential = RunCredential::on_link(link, run, Sha256::digest(run.as_bytes()).into());
    let read = format!(r#"{{"tool":"read_issue","issue_id":"{}"}}"#, team.issue);
    agent(pool, &credential, Uuid::new_v4(), read.as_bytes())
        .await
        .map(|_| ())
}

fn pending(approval_id: Uuid, native_id: &str, expires_at: i64) -> RuntimeEvent {
    RuntimeEvent::RequestPending {
        approval_id,
        native_id: native_id.to_owned(),
        kind: "command".into(),
        summary: "테스트 허용".into(),
        expires_at,
    }
}

fn finished(outcome: Outcome) -> RuntimeEvent {
    RuntimeEvent::TurnFinished {
        outcome,
        native_stop_reason: Some("native reason".into()),
        result: "@개발1 result".into(),
    }
}

#[tokio::test]
async fn event_gaps_replays_and_native_reasons_survive_a_restart() {
    let (dir, pool) = database().await;
    let (_, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let first = turns::worker_started(team.tree);
    let last = finished(Outcome::Succeeded);
    for seq in [i64::MIN, 0] {
        assert_eq!(send(&pool, link, run, seq, &first).await, Err(InvalidInput));
    }
    let invalid = RuntimeEvent::Usage {
        input_tokens: -1,
        output_tokens: 1,
    };
    assert_eq!(send(&pool, link, run, 1, &invalid).await, Err(InvalidInput));
    for seq in [2, i64::MAX] {
        assert_eq!(send(&pool, link, run, seq, &last).await, Ok((0, false)));
    }
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 0));
    let (a, b) = tokio::join!(
        send(&pool, link, run, 1, &first),
        send(&pool, link, run, 1, &first)
    );
    assert_eq!(a, Ok((1, false)));
    assert_eq!(b, a);
    assert_eq!(
        send(&pool, link, run, 1, &last).await,
        Err(IdempotencyConflict)
    );
    assert_eq!(send(&pool, link, run, 2, &last).await, Ok((2, false)));
    pool.close().await;
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let link = connect(&pool, link.workspace_id, link.daemon_id).await;
    for (seq, value) in [(1, &first), (2, &last)] {
        assert_eq!(send(&pool, link, run, seq, value).await, Ok((2, false)));
    }
    let mut changed = last.clone();
    if let RuntimeEvent::TurnFinished {
        native_stop_reason, ..
    } = &mut changed
    {
        *native_stop_reason = Some("other".into());
    }
    assert_eq!(
        send(&pool, link, run, 2, &changed).await,
        Err(IdempotencyConflict)
    );
    assert_eq!(send(&pool, link, run, 3, &last).await, Err(InvalidInput));
    assert_eq!(state(&pool, run).await, (RunStatus::Succeeded, 2));
    assert_eq!(worker_read(&pool, link, &team).await, Err(Unauthorized));
    let durable: (i64, i64, String, String, String) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM run_event WHERE run_id = r.id),
                (SELECT count(*) FROM activity WHERE run_id = r.id AND action = 'run_finished'),
                r.native_stop_reason, m.body, n.linked_issue_id
         FROM run r JOIN message m ON m.run_id = r.id AND m.actor_id = r.actor_id AND m.kind = 'result'
         JOIN message n ON n.source_run_id = r.id AND n.kind = 'notice'
         WHERE r.id = ? AND r.ended_at IS NOT NULL AND r.credential_hash IS NULL",
    )
    .bind(run.to_string())
    .fetch_one(&pool).await.unwrap();
    assert_eq!(
        durable,
        (
            2,
            1,
            "native reason".into(),
            "@개발1 result".into(),
            team.issue.to_string()
        )
    );
}

#[tokio::test]
async fn scope_and_generation_cover_events_gaps_and_both_kinds_of_receipt() {
    let (_dir, pool) = database().await;
    let (ws, team, old) = fixture(&pool).await;
    let (_, other_team, foreign) = fixture(&pool).await;
    let sibling = Uuid::new_v4();
    sqlx::query("INSERT INTO daemon (workspace_id, id, name) VALUES (?, ?, 'Other')")
        .bind(ws.workspace_id.to_string())
        .bind(sibling.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let sibling = connect(&pool, ws.workspace_id, sibling).await;
    let approval = Uuid::new_v4();
    let value = pending(approval, "request", 1);
    let run = team.worker_run;
    for (link, target) in [(old, run), (foreign, other_team.worker_run)] {
        assert_eq!(send(&pool, link, target, 1, &value).await, Ok((1, false)));
    }
    let current = connect(&pool, ws.workspace_id, ws.daemon_id).await;
    for (candidate, error) in [
        (old, Unauthorized),
        (sibling, NotFound),
        (foreign, NotFound),
    ] {
        for seq in [1, 2, 3] {
            assert_eq!(send(&pool, candidate, run, seq, &value).await, Err(error));
        }
        assert_eq!(
            response_ack(&pool, candidate, run, approval, false).await,
            Err(error)
        );
    }
    assert_eq!(
        response_ack(&pool, current, team.coordinator_run, approval, false).await,
        Err(NotFound)
    );
    response_ack(&pool, current, run, approval, false)
        .await
        .unwrap();
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 1));
    assert_eq!(
        state(&pool, other_team.worker_run).await,
        (RunStatus::WaitingApproval, 1)
    );
    sqlx::query("UPDATE daemon SET revoked_at = 2, connection_id = NULL, credential_hash = NULL WHERE id = ?")
        .bind(ws.daemon_id.to_string()).execute(&pool).await.unwrap();
    assert_eq!(
        response_ack(&pool, current, run, approval, false).await,
        Err(Unauthorized)
    );
    assert_eq!(
        send(&pool, current, run, 1, &value).await,
        Err(Unauthorized)
    );
    assert_eq!(
        send(&pool, current, run, 2, &finished(Outcome::Canceled)).await,
        Err(Unauthorized)
    );
}

#[tokio::test]
async fn cursor_failure_rolls_back_the_event_approval_and_every_finalization_effect() {
    let (_dir, pool) = database().await;
    let (_, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let value = pending(Uuid::new_v4(), "request", i64::MAX);
    let done = finished(Outcome::Failed);
    // Keep fixture DDL on one connection so each statement sees the
    // preceding schema change before SQLite prepares the next one.
    let mut ddl = pool.acquire().await.unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_pending BEFORE UPDATE OF event_cursor ON run
         BEGIN SELECT RAISE(ABORT, 'test failure'); END",
    )
    .execute(&mut *ddl)
    .await
    .unwrap();
    assert_eq!(send(&pool, link, run, 1, &value).await, Err(Internal));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 0));
    let rows: (i64, i64) =
        sqlx::query_as("SELECT (SELECT count(*) FROM approval), (SELECT count(*) FROM run_event)")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rows, (0, 0));
    sqlx::query("DROP TRIGGER fail_pending")
        .execute(&mut *ddl)
        .await
        .unwrap();
    send(&pool, link, run, 1, &value).await.unwrap();
    sqlx::query(
        "CREATE TRIGGER fail_finish BEFORE UPDATE OF event_cursor ON run
         BEGIN SELECT RAISE(ABORT, 'test failure'); END",
    )
    .execute(&mut *ddl)
    .await
    .unwrap();
    assert_eq!(send(&pool, link, run, 2, &done).await, Err(Internal));
    assert_eq!(state(&pool, run).await, (RunStatus::WaitingApproval, 1));
    let rows: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM approval WHERE decision IS NULL),
                (SELECT count(*) FROM run_event), (SELECT count(*) FROM activity),
                (SELECT count(*) FROM message WHERE kind IN ('result','notice'))",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rows, (1, 1, 0, 0));
    sqlx::query("DROP TRIGGER fail_finish")
        .execute(&mut *ddl)
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 2, &done).await, Ok((2, false)));
    assert_eq!(state(&pool, run).await, (RunStatus::Failed, 2));
}

#[path = "daemon_events/approvals.rs"]
mod approvals;
#[path = "daemon_events/turns.rs"]
mod turns;
