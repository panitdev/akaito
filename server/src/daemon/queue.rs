//! One request and one authenticated transaction per dispatch or receipt.
//!
//! CROSS JOIN keeps SQLite's outer loop on the machine's active runs.
//! Otherwise a poll may scan every historical command or every unanswered
//! receipt and queued input left by earlier cancellations, even after ANALYZE.

mod history;
mod recovery;
mod start;

use akaito_protocol::{Client, InputMode, Job, PAGE_SIZE, Secret, Server};
use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

use super::{Connection, events::expire_pending};
use crate::product::{
    ErrorCode,
    runs::{Delivery, RunStatus, mark_running_in, set_input_mode},
    scope::now_ms,
};

pub use recovery::{lost, sync};

fn uuid(value: &str) -> Result<Uuid, ErrorCode> {
    value.parse().map_err(|_| ErrorCode::Internal)
}

pub async fn poll(
    pool: &SqlitePool,
    connection: Connection,
    can_start: bool,
    can_steer: &[Uuid],
) -> Result<Server, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    if can_steer.len() > PAGE_SIZE {
        return Err(ErrorCode::InvalidInput);
    }
    Client::Poll {
        can_start,
        can_steer: can_steer.to_vec(),
    }
    .validate()
    .map_err(|_| ErrorCode::InvalidInput)?;
    expire_pending(
        &mut tx,
        connection.workspace_id,
        Some(connection.daemon_id),
        now_ms(),
    )
    .await?;

    let workspace = connection.workspace_id.to_string();
    let daemon = connection.daemon_id.to_string();
    let job = if let Some(stop) = stop(&mut tx, &workspace, &daemon).await? {
        stop
    } else if let Some(response) = response(&mut tx, &workspace, &daemon).await? {
        response
    } else if let Some(input) = input(&mut tx, &workspace, &daemon, can_steer).await? {
        input
    } else if can_start {
        start::next_start(&mut tx, connection).await?
    } else {
        Job::Idle {}
    };
    tx.commit().await?;
    Ok(Server::Work { job })
}

async fn stop(
    db: &mut SqliteConnection,
    workspace: &str,
    daemon: &str,
) -> Result<Option<Job>, ErrorCode> {
    // StopAck only confirms receipt. An unlaunched run can lose its whole
    // journal and still safely receive the same stop until cancellation.
    let stop: Option<(String, String)> = sqlx::query_as(
        "SELECT c.id, r.id FROM run r INDEXED BY machine_run
         CROSS JOIN command c ON c.workspace_id = r.workspace_id AND c.run_id = r.id
                             AND c.daemon_id = r.daemon_id AND c.kind = 'stop'
         CROSS JOIN command start ON start.workspace_id = r.workspace_id AND start.run_id = r.id
                                 AND start.daemon_id = r.daemon_id AND start.kind = 'start'
         WHERE r.workspace_id = ? AND r.daemon_id = ?
           AND r.status = 'canceling' AND r.ended_at IS NULL
           AND (c.acked_at IS NULL OR start.acked_at IS NULL)
         ORDER BY c.acked_at IS NOT NULL, c.seq LIMIT 1",
    )
    .bind(workspace)
    .bind(daemon)
    .fetch_optional(db)
    .await?;
    let Some((command, run)) = stop else {
        return Ok(None);
    };
    Ok(Some(Job::Stop {
        command_id: uuid(&command)?,
        run_id: uuid(&run)?,
    }))
}

async fn response(
    db: &mut SqliteConnection,
    workspace: &str,
    daemon: &str,
) -> Result<Option<Job>, ErrorCode> {
    let pending: Option<(String, String, bool, i64)> = sqlx::query_as(
        "SELECT r.id, a.id, a.decision = 'allow_once', a.expires_at
         FROM run r INDEXED BY machine_run
         CROSS JOIN approval a ON a.workspace_id = r.workspace_id AND a.run_id = r.id
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.status = 'waiting_approval'
           AND r.credential_hash IS NOT NULL AND r.ended_at IS NULL
           AND a.decision IN ('allow_once', 'deny', 'expired')
           AND a.responded_at IS NULL AND a.withdrawn_at IS NULL
         ORDER BY a.created_at, a.rowid LIMIT 1",
    )
    .bind(workspace)
    .bind(daemon)
    .fetch_optional(db)
    .await?;
    let Some((run, approval, permitted, expires_at)) = pending else {
        return Ok(None);
    };
    Ok(Some(Job::Respond {
        run_id: uuid(&run)?,
        approval_id: uuid(&approval)?,
        allow: permitted && now_ms() < expires_at,
    }))
}

async fn input(
    db: &mut SqliteConnection,
    workspace: &str,
    daemon: &str,
    can_steer: &[Uuid],
) -> Result<Option<Job>, ErrorCode> {
    // Only a successful TurnFinished promotes a follow-up to prompt.
    // Steer requires both an open turn and a current capacity advertisement.
    let pending: Option<(String, String, Delivery, String, bool, Option<String>)> = sqlx::query_as(
        "SELECT r.id, m.id, m.delivery, m.body, m.is_call,
                CASE WHEN r.issue_id IS NULL THEN s.conversation_id END
         FROM run r INDEXED BY machine_run
         CROSS JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         CROSS JOIN pending_run_input m
           ON m.workspace_id = r.workspace_id AND m.conversation_id = s.conversation_id
          AND m.delivery_run_id = r.id
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.status = 'running'
           AND r.ended_at IS NULL AND r.credential_hash IS NOT NULL
           AND m.initiated_by = r.initiated_by
           AND m.id IS NOT r.origin_message_id
           AND (m.delivery = 'prompt' OR (
               r.id IN (SELECT value FROM json_each(?))
               AND 1 = (
                   SELECT json_extract(e.payload, '$.can_steer') FROM run_event e
                   WHERE e.workspace_id = r.workspace_id AND e.run_id = r.id AND e.seq <= r.event_cursor
                     AND json_extract(e.payload, '$.type') IN ('turn_started', 'turn_finished')
                   ORDER BY e.seq DESC LIMIT 1
               )))
         ORDER BY m.seq LIMIT 1",
    )
    .bind(workspace)
    .bind(daemon)
    .bind(serde_json::to_string(can_steer).map_err(|_| ErrorCode::Internal)?)
    .fetch_optional(&mut *db)
    .await?;
    let Some((run, message, delivery, body, is_call, home)) = pending else {
        return Ok(None);
    };
    if delivery == Delivery::Queued {
        set_input_mode(db, workspace, &run, &message, is_call, Delivery::Steer).await?;
    }
    let notices = match (delivery, home) {
        (Delivery::Prompt, Some(conversation)) => {
            history::continuation(db, workspace, &conversation, &run, &message).await?
        }
        _ => Vec::new(),
    };
    // The history cursor and queue use the source message. Only the
    // daemon journal needs a distinct ID for another recipient.
    let input_id: Option<String> = if is_call {
        sqlx::query_scalar(
            "SELECT input_id FROM agent_call
             WHERE workspace_id = ? AND message_id = ? AND target_run_id = ?",
        )
        .bind(workspace)
        .bind(&message)
        .bind(&run)
        .fetch_one(&mut *db)
        .await?
    } else {
        None
    };
    Ok(Some(Job::Input {
        run_id: uuid(&run)?,
        message_id: uuid(input_id.as_deref().unwrap_or(&message))?,
        mode: if delivery == Delivery::Prompt {
            InputMode::Prompt
        } else {
            InputMode::Steer
        },
        body,
        notices,
    }))
}

pub async fn start_ack(
    pool: &SqlitePool,
    connection: Connection,
    command_id: Uuid,
    run_id: Uuid,
    secret: &Secret,
) -> Result<Server, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    let workspace = connection.workspace_id.to_string();
    let daemon = connection.daemon_id.to_string();
    let (status, frozen, acked): (RunStatus, bool, bool) = sqlx::query_as(
        "SELECT r.status, c.payload IS NOT NULL, c.acked_at IS NOT NULL FROM command c
         JOIN run r ON r.workspace_id = c.workspace_id AND r.id = c.run_id AND r.daemon_id = c.daemon_id
         WHERE c.workspace_id = ? AND c.daemon_id = ? AND c.id = ? AND c.run_id = ? AND c.kind = 'start'",
    )
    .bind(&workspace)
    .bind(&daemon)
    .bind(command_id.to_string())
    .bind(run_id.to_string())
    .fetch_one(&mut *tx)
    .await?;
    let launch = match status {
        RunStatus::Starting => frozen && !acked,
        RunStatus::Running | RunStatus::WaitingApproval => acked,
        _ => false,
    };
    if launch {
        mark_running_in(
            &mut tx,
            connection.workspace_id,
            connection.daemon_id,
            run_id,
            secret.0,
        )
        .await?;
        if !acked {
            sqlx::query(
                "UPDATE command SET acked_at = ?
                 WHERE workspace_id = ? AND daemon_id = ? AND id = ? AND run_id = ?
                   AND kind = 'start' AND acked_at IS NULL RETURNING 1",
            )
            .bind(now_ms())
            .bind(workspace)
            .bind(daemon)
            .bind(command_id.to_string())
            .bind(run_id.to_string())
            .fetch_one(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(Server::Launch { run_id, launch })
}

pub async fn stop_ack(
    pool: &SqlitePool,
    connection: Connection,
    command_id: Uuid,
    run_id: Uuid,
) -> Result<(), ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    sqlx::query(
        "UPDATE command SET acked_at = coalesce(acked_at, ?)
         WHERE workspace_id = ? AND daemon_id = ? AND id = ? AND run_id = ? AND kind = 'stop'
         RETURNING 1",
    )
    .bind(now_ms())
    .bind(connection.workspace_id.to_string())
    .bind(connection.daemon_id.to_string())
    .bind(command_id.to_string())
    .bind(run_id.to_string())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn input_ack(
    pool: &SqlitePool,
    connection: Connection,
    run_id: Uuid,
    message_id: Uuid,
) -> Result<(), ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    // Keep receipts replayable across stop and termination, but never
    // acknowledge a queued comment, initial prompt or a different thread.
    let human = sqlx::query(
        "UPDATE message AS m SET delivery = 'delivered'
         WHERE m.workspace_id = ? AND m.delivery_run_id = ? AND m.id = ?
           AND m.delivery IN ('prompt', 'steer', 'delivered') AND m.kind = 'comment'
           AND m.run_id IS NULL AND m.actor_id = m.initiated_by
           AND EXISTS (
               SELECT 1 FROM run r JOIN runtime_session s
                 ON s.workspace_id = r.workspace_id AND s.id = r.session_id
               WHERE r.workspace_id = m.workspace_id AND r.id = m.delivery_run_id
                 AND r.daemon_id = ? AND s.conversation_id = m.conversation_id
                 AND r.origin_message_id IS NOT m.id
           ) RETURNING 1",
    )
    .bind(connection.workspace_id.to_string())
    .bind(run_id.to_string())
    .bind(message_id.to_string())
    .bind(connection.daemon_id.to_string())
    .fetch_optional(&mut *tx)
    .await?;
    if human.is_none() {
        // Accept a late receipt for an offered input after Stop without
        // reviving a missed call or rewriting its completion time.
        sqlx::query(
            "UPDATE agent_call AS c
             SET state = CASE WHEN state = 'pending' THEN 'delivered' ELSE state END,
                 finished_at = coalesce(finished_at, ?)
             WHERE c.workspace_id = ? AND c.target_run_id = ? AND coalesce(c.input_id, c.message_id) = ?
               AND c.mode IN ('prompt', 'steer')
               AND EXISTS (
                   SELECT 1 FROM run r JOIN runtime_session s
                     ON s.workspace_id = r.workspace_id AND s.id = r.session_id
                   JOIN call_input m ON m.workspace_id = s.workspace_id AND m.conversation_id = s.conversation_id
                     AND m.delivery_run_id = r.id
                   WHERE r.workspace_id = c.workspace_id AND r.id = c.target_run_id
                     AND r.daemon_id = ? AND m.id = c.message_id AND r.origin_message_id IS NOT m.id
               ) RETURNING 1",
        )
        .bind(now_ms())
        .bind(connection.workspace_id.to_string())
        .bind(run_id.to_string())
        .bind(message_id.to_string())
        .bind(connection.daemon_id.to_string())
        .fetch_one(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
