//! Ordered runtime events and receipts from an authenticated daemon.

use akaito_protocol::{Checkout, Outcome, RuntimeEvent, Server};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};
use uuid::Uuid;

use super::{Connection, api::RecordedDecision};
use crate::product::{
    ErrorCode,
    runs::{RunStatus, finish_run},
    scope::now_ms,
};

#[derive(sqlx::FromRow)]
struct Run {
    workspace_id: String,
    id: String,
    status: RunStatus,
    authorized: bool,
    unlaunched_stop: bool,
    event_cursor: i64,
    turn_continues: bool,
    session_id: String,
    conversation_id: String,
    origin_message_id: Option<String>,
    worktree_id: Option<String>,
}

/// Only the next contiguous event can have effects. Older events must
/// match in full, even after the run has ended or a newer attempt started.
pub async fn event(
    pool: &SqlitePool,
    connection: Connection,
    run_id: Uuid,
    seq: i64,
    event: &RuntimeEvent,
) -> Result<Server, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    if seq < 1 || event.validate().is_err() {
        return Err(ErrorCode::InvalidInput);
    }
    let run: Run = sqlx::query_as(
        "SELECT r.workspace_id, r.id, r.status, r.event_cursor,
                coalesce(e.turn_continues, 0) AS turn_continues,
                r.session_id, s.conversation_id, r.origin_message_id, r.worktree_id,
                c.acked_at IS NOT NULL AND r.credential_hash IS NOT NULL
                  AND r.ended_at IS NULL AND a.retired_at IS NULL
                  AND r.status IN ('running','waiting_approval','canceling') AS authorized,
                c.acked_at IS NULL AND r.credential_hash IS NULL AND r.ended_at IS NULL
                  AND r.status = 'canceling' AND EXISTS (
                    SELECT 1 FROM command stop WHERE stop.workspace_id = r.workspace_id
                      AND stop.run_id = r.id AND stop.daemon_id = r.daemon_id AND stop.kind = 'stop'
                  ) AS unlaunched_stop
         FROM run r
         JOIN command c ON c.workspace_id = r.workspace_id AND c.run_id = r.id
                       AND c.daemon_id = r.daemon_id AND c.kind = 'start'
         JOIN actor a ON a.workspace_id = r.workspace_id AND a.id = r.actor_id
         JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         LEFT JOIN run_event e ON e.workspace_id = r.workspace_id AND e.run_id = r.id
                              AND e.seq = r.event_cursor
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.id = ?",
    )
    .bind(connection.workspace_id.to_string())
    .bind(connection.daemon_id.to_string())
    .bind(run_id.to_string())
    .fetch_one(&mut *tx)
    .await?;

    let mut cursor = run.event_cursor;
    let mut turn_continues = run.turn_continues;
    if seq <= cursor {
        let payload: String = sqlx::query_scalar(
            "SELECT payload FROM run_event WHERE workspace_id = ? AND run_id = ? AND seq = ?",
        )
        .bind(&run.workspace_id)
        .bind(&run.id)
        .bind(seq)
        .fetch_one(&mut *tx)
        .await?;
        let stored: RuntimeEvent =
            serde_json::from_str(&payload).map_err(|_| ErrorCode::Internal)?;
        if &stored != event {
            return Err(ErrorCode::IdempotencyConflict);
        }
    } else if seq - 1 == cursor {
        let cancellation = matches!(
            event,
            RuntimeEvent::TurnFinished {
                outcome: Outcome::Canceled,
                ..
            }
        );
        if !(run.authorized || (run.unlaunched_stop && cancellation)) {
            return Err(ErrorCode::InvalidInput);
        }

        let now = now_ms();
        turn_continues = run.apply(&mut tx, connection, run_id, event, now).await?;
        sqlx::query(
            "INSERT INTO run_event (workspace_id, run_id, seq, payload, created_at, turn_continues)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&run.workspace_id)
        .bind(&run.id)
        .bind(seq)
        .bind(serde_json::to_string(event).map_err(|_| ErrorCode::Internal)?)
        .bind(now)
        .bind(turn_continues)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE run SET event_cursor = ? WHERE workspace_id = ? AND id = ?")
            .bind(seq)
            .bind(&run.workspace_id)
            .bind(&run.id)
            .execute(&mut *tx)
            .await?;
        cursor = seq;
    }
    tx.commit().await?;
    Ok(Server::EventAck {
        run_id,
        cursor,
        turn_continues,
    })
}

impl Run {
    async fn apply(
        &self,
        tx: &mut Transaction<'_, Sqlite>,
        connection: Connection,
        run_id: Uuid,
        event: &RuntimeEvent,
        now: i64,
    ) -> Result<bool, ErrorCode> {
        match event {
            RuntimeEvent::TurnStarted {
                native_ref,
                checkout,
                ..
            } => {
                if self.turn_open(tx).await? {
                    return Err(ErrorCode::InvalidInput);
                }
                self.turn_started(tx, native_ref.as_deref(), checkout.as_ref())
                    .await?;
            }
            RuntimeEvent::RequestPending {
                approval_id,
                native_id,
                kind,
                summary,
                expires_at,
            } => {
                let (decision, decided_at) = if *expires_at <= now {
                    (Some(RecordedDecision::Expired), Some(*expires_at))
                } else if self.status == RunStatus::Canceling {
                    (Some(RecordedDecision::Canceled), Some(now))
                } else {
                    (None, None)
                };
                let insert = sqlx::query(
                    "INSERT INTO approval (workspace_id, run_id, id, native_id, kind, summary,
                         created_at, expires_at, decision, decided_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(&self.workspace_id)
                .bind(&self.id)
                .bind(approval_id.to_string())
                .bind(native_id)
                .bind(kind)
                .bind(summary)
                .bind(now)
                .bind(expires_at)
                .bind(decision)
                .bind(decided_at)
                .execute(&mut **tx)
                .await?;
                if insert.rows_affected() == 0 {
                    return Err(ErrorCode::IdempotencyConflict);
                }
                // Even an already-expired request needs a response receipt
                // before the run can use its credential again.
                sqlx::query(
                    "UPDATE run SET status = 'waiting_approval'
                     WHERE workspace_id = ? AND id = ? AND status = 'running'",
                )
                .bind(&self.workspace_id)
                .bind(&self.id)
                .execute(&mut **tx)
                .await?;
            }
            RuntimeEvent::RequestWithdrawn { approval_id } => {
                // Close delivery without inventing a response. A human may
                // already have decided while this event waited for replay.
                let updated = sqlx::query(
                    "UPDATE approval
                     SET withdrawn_at = ?1,
                         decision = coalesce(decision, CASE WHEN expires_at <= ?1 THEN 'expired' ELSE 'canceled' END),
                         decided_at = coalesce(decided_at, min(expires_at, ?1))
                     WHERE workspace_id = ?2 AND run_id = ?3 AND id = ?4
                       AND responded_at IS NULL AND withdrawn_at IS NULL",
                )
                .bind(now)
                .bind(&self.workspace_id)
                .bind(&self.id)
                .bind(approval_id.to_string())
                .execute(&mut **tx)
                .await?;
                if updated.rows_affected() != 1 {
                    return Err(ErrorCode::InvalidInput);
                }
                resume_after_approvals(tx, &self.workspace_id, &self.id).await?;
            }
            RuntimeEvent::TurnFinished {
                outcome,
                native_stop_reason,
                result,
            } => {
                if *outcome == Outcome::Succeeded {
                    if !self.turn_open(tx).await? {
                        return Err(ErrorCode::InvalidInput);
                    }
                    if self.status == RunStatus::Running && self.next_prompt(tx).await? {
                        return Ok(true);
                    }
                }
                finish_run(
                    tx,
                    connection.workspace_id,
                    connection.daemon_id,
                    run_id,
                    (*outcome).into(),
                    native_stop_reason.as_deref(),
                    result,
                )
                .await?;
            }
            RuntimeEvent::RuntimeDisconnected {
                reason,
                proven_stopped,
            } => {
                let status = if *proven_stopped {
                    RunStatus::Interrupted
                } else {
                    RunStatus::Unknown
                };
                // The native reason is private. Never copy it to the result message.
                finish_run(
                    tx,
                    connection.workspace_id,
                    connection.daemon_id,
                    run_id,
                    status,
                    Some(reason),
                    "",
                )
                .await?;
            }
            RuntimeEvent::TextDelta { .. }
            | RuntimeEvent::ToolStarted { .. }
            | RuntimeEvent::ToolUpdated { .. }
            | RuntimeEvent::ToolFinished { .. }
            | RuntimeEvent::Usage { .. } => {}
        }
        Ok(false)
    }

    // A button start may have no prompt row. A follow-up can be
    // acknowledged before its turn starts. Use only the last committed
    // turn boundary, scanning back through any intervening progress.
    async fn turn_open(&self, db: &mut SqliteConnection) -> Result<bool, ErrorCode> {
        let boundary: Option<(String, bool)> = sqlx::query_as(
            "SELECT json_extract(payload, '$.type'), turn_continues FROM run_event
             WHERE workspace_id = ? AND run_id = ? AND seq <= ?
               AND json_extract(payload, '$.type') IN ('turn_started', 'turn_finished')
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(&self.workspace_id)
        .bind(&self.id)
        .bind(self.event_cursor)
        .fetch_optional(db)
        .await?;
        match boundary {
            None => Ok(false),
            Some((kind, _)) if kind == "turn_started" => Ok(true),
            Some((_, true)) => Ok(false),
            Some((_, false)) => Err(ErrorCode::InvalidInput),
        }
    }

    async fn turn_started(
        &self,
        db: &mut SqliteConnection,
        native_ref: Option<&str>,
        checkout: Option<&Checkout>,
    ) -> Result<(), ErrorCode> {
        match (&self.worktree_id, checkout) {
            (None, None) => {}
            (Some(tree), Some(checkout)) => {
                let base = &checkout.base_revision;
                if checkout.branch != format!("akaito/{tree}")
                    || !matches!(base.len(), 40 | 64)
                    || !base.bytes().all(|b| b.is_ascii_hexdigit())
                    || base.bytes().all(|b| b == b'0')
                {
                    return Err(ErrorCode::InvalidInput);
                }
                let pinned = sqlx::query(
                    "UPDATE worktree SET base_revision = ?1, branch = ?2
                     WHERE workspace_id = ?3 AND id = ?4
                       AND ((base_revision IS NULL AND branch IS NULL)
                            OR (base_revision = ?1 AND branch = ?2))",
                )
                .bind(base)
                .bind(&checkout.branch)
                .bind(&self.workspace_id)
                .bind(tree)
                .execute(&mut *db)
                .await?;
                if pinned.rows_affected() == 0 {
                    return Err(ErrorCode::IdempotencyConflict);
                }
            }
            _ => return Err(ErrorCode::InvalidInput),
        }
        sqlx::query("UPDATE runtime_session SET native_ref = ? WHERE workspace_id = ? AND id = ?")
            .bind(native_ref)
            .bind(&self.workspace_id)
            .bind(&self.session_id)
            .execute(&mut *db)
            .await?;

        // A coordinator's home message can be the origin of an issue run.
        // Follow-up prompts are confirmed separately by input_ack.
        sqlx::query(
            "UPDATE message SET delivery = 'delivered'
             WHERE workspace_id = ? AND conversation_id = ? AND delivery_run_id = ?
               AND id = ? AND delivery = 'prompt' AND kind = 'comment'
               AND run_id IS NULL AND actor_id = initiated_by",
        )
        .bind(&self.workspace_id)
        .bind(&self.conversation_id)
        .bind(&self.id)
        .bind(&self.origin_message_id)
        .execute(db)
        .await?;
        Ok(())
    }

    async fn next_prompt(&self, db: &mut SqliteConnection) -> Result<bool, ErrorCode> {
        // Accept the next success only after input_ack confirms delivery
        // of the previous prompt. Leave the cursor unchanged for retry.
        let next: Option<(i64, bool)> = sqlx::query_as(
            "SELECT seq, delivery = 'prompt' AS outstanding FROM message
             WHERE workspace_id = ?1 AND delivery_run_id = ?2 AND conversation_id = ?3
               AND delivery IN ('prompt', 'queued', 'steer')
               AND kind = 'comment' AND run_id IS NULL AND actor_id = initiated_by
               AND NOT EXISTS (
                   SELECT 1 FROM approval WHERE workspace_id = ?1 AND run_id = ?2
                     AND responded_at IS NULL AND withdrawn_at IS NULL
               )
             ORDER BY outstanding DESC, seq LIMIT 1",
        )
        .bind(&self.workspace_id)
        .bind(&self.id)
        .bind(&self.conversation_id)
        .fetch_optional(&mut *db)
        .await?;
        let Some((seq, outstanding)) = next else {
            return Ok(false);
        };
        if outstanding {
            return Err(ErrorCode::InvalidInput);
        }
        sqlx::query("UPDATE message SET delivery = 'prompt' WHERE workspace_id = ? AND seq = ?")
            .bind(&self.workspace_id)
            .bind(seq)
            .execute(db)
            .await?;
        Ok(true)
    }
}

/// Within an authenticated writer transaction, expire this owner's pending
/// requests or only those belonging to the current machine.
pub(crate) async fn expire_pending(
    db: &mut SqliteConnection,
    workspace_id: Uuid,
    daemon_id: Option<Uuid>,
    now: i64,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE approval SET decision = 'expired', decided_at = expires_at
         WHERE workspace_id = ?1 AND decision IS NULL AND expires_at <= ?2
           AND (?3 IS NULL OR EXISTS (
               SELECT 1 FROM run WHERE workspace_id = ?1 AND id = approval.run_id AND daemon_id = ?3
           ))",
    )
    .bind(workspace_id.to_string())
    .bind(now)
    .bind(daemon_id.map(|id| id.to_string()))
    .execute(db)
    .await?;
    Ok(())
}

/// A receipt reports what the runtime already accepted. It may reach the
/// server after the deadline or a stop, and cannot grant new permission.
pub async fn response_ack(
    pool: &SqlitePool,
    connection: Connection,
    run_id: Uuid,
    approval_id: Uuid,
    allowed: bool,
) -> Result<(), ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    let now = now_ms();
    expire_pending(
        &mut tx,
        connection.workspace_id,
        Some(connection.daemon_id),
        now,
    )
    .await?;
    let workspace = connection.workspace_id.to_string();
    let run = run_id.to_string();
    let approval = approval_id.to_string();
    let (decision, responded, outcome): (Option<RecordedDecision>, bool, Option<bool>) =
        sqlx::query_as(
            "SELECT a.decision, a.responded_at IS NOT NULL, a.allowed
             FROM approval a JOIN run r ON r.workspace_id = a.workspace_id AND r.id = a.run_id
             WHERE a.workspace_id = ? AND r.daemon_id = ? AND a.run_id = ? AND a.id = ?
               AND a.withdrawn_at IS NULL",
        )
        .bind(&workspace)
        .bind(connection.daemon_id.to_string())
        .bind(&run)
        .bind(&approval)
        .fetch_one(&mut *tx)
        .await?;
    // A local denial may beat the server clock. Retry after expiry or
    // a decision, without changing the approval or enabling tools.
    let decision = decision.ok_or(ErrorCode::InvalidInput)?;
    if (allowed && decision != RecordedDecision::AllowOnce)
        || outcome.is_some_and(|original| original != allowed)
    {
        return Err(ErrorCode::IdempotencyConflict);
    }
    // A legacy receipt has a timestamp but no known outcome. Preserve it.
    if !responded {
        sqlx::query(
            "UPDATE approval SET responded_at = ?, allowed = ?
             WHERE workspace_id = ? AND run_id = ? AND id = ?",
        )
        .bind(now)
        .bind(allowed)
        .bind(&workspace)
        .bind(&run)
        .bind(approval)
        .execute(&mut *tx)
        .await?;
        resume_after_approvals(&mut tx, &workspace, &run).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn resume_after_approvals(
    db: &mut SqliteConnection,
    workspace: &str,
    run: &str,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE run SET status = 'running'
         WHERE workspace_id = ?1 AND id = ?2 AND status = 'waiting_approval'
           AND NOT EXISTS (
               SELECT 1 FROM approval WHERE workspace_id = ?1 AND run_id = ?2
                 AND responded_at IS NULL AND withdrawn_at IS NULL
           )",
    )
    .bind(workspace)
    .bind(run)
    .execute(db)
    .await?;
    Ok(())
}
