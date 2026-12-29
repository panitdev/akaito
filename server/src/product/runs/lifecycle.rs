//! Trusted server operations. The authenticated daemon connection supplies
//! both IDs. These functions are never exposed as agent tools.

use sqlx::{Row, Sqlite, SqliteConnection, SqlitePool, Transaction};
use uuid::Uuid;

use super::{ErrorCode, RunStatus};
use crate::daemon::is_unpaired;
use crate::product::scope::{credential_hash, now_ms};

#[derive(Debug, PartialEq, Eq)]
pub struct ReservedStart {
    pub command_id: Uuid,
    pub run_id: Uuid,
}

/// For unpaired M1 fixtures only. Paired machines use [reserve_start_in].
pub async fn reserve_start(
    pool: &SqlitePool,
    workspace_id: Uuid,
    daemon_id: Uuid,
) -> Result<Option<ReservedStart>, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if !is_unpaired(&mut tx, workspace_id, daemon_id).await? {
        return Ok(None);
    }
    let result = reserve_start_in(&mut tx, workspace_id, daemon_id).await?;
    tx.commit().await?;
    Ok(result)
}

/// Call after checking the daemon connection in this same BEGIN IMMEDIATE
/// transaction. The caller commits on success or rolls back on error.
///
/// Claim one eligible start in durable insertion order. Admission counts all
/// issue writers in the department, even if a settings change has moved new
/// work to another daemon. Home turns never need an issue slot. started_at
/// records admission, so stopping an undispatched queued attempt can hold
/// its own worktree without consuming a department slot.
pub async fn reserve_start_in(
    tx: &mut Transaction<'_, Sqlite>,
    workspace_id: Uuid,
    daemon_id: Uuid,
) -> Result<Option<ReservedStart>, ErrorCode> {
    let workspace_id = workspace_id.to_string();
    let daemon_id = daemon_id.to_string();
    let candidate: Option<(String, String)> = sqlx::query_as(
        "SELECT c.id, r.id FROM command c
         JOIN run r ON r.workspace_id = c.workspace_id AND r.id = c.run_id AND r.daemon_id = c.daemon_id
         JOIN department d ON d.workspace_id = r.workspace_id AND d.id = r.department_id
         JOIN actor a ON a.workspace_id = r.workspace_id AND a.id = r.actor_id
         WHERE c.workspace_id = ? AND c.daemon_id = ? AND c.kind = 'start'
           AND r.status = 'queued' AND r.ended_at IS NULL AND a.retired_at IS NULL
           AND (r.issue_id IS NULL OR d.run_limit > (
               SELECT count(*) FROM run busy
               WHERE busy.workspace_id = r.workspace_id AND busy.department_id = r.department_id
                 AND busy.issue_id IS NOT NULL
                 AND (busy.status IN ('starting','running','waiting_approval','unknown')
                      OR (busy.status = 'canceling' AND busy.started_at IS NOT NULL))))
         ORDER BY c.seq LIMIT 1",
    )
    .bind(&workspace_id)
    .bind(&daemon_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((command_id, run_id)) = candidate else {
        return Ok(None);
    };
    let start = ReservedStart {
        command_id: command_id.parse().map_err(|_| ErrorCode::Internal)?,
        run_id: run_id.parse().map_err(|_| ErrorCode::Internal)?,
    };
    sqlx::query(
        "UPDATE run SET status = 'starting', started_at = ?
         WHERE workspace_id = ? AND daemon_id = ? AND id = ?",
    )
    .bind(now_ms())
    .bind(workspace_id)
    .bind(daemon_id)
    .bind(run_id)
    .execute(&mut **tx)
    .await?;
    Ok(Some(start))
}

/// For unpaired M1 fixtures only. Paired machines use [mark_running_in].
pub async fn mark_running(
    pool: &SqlitePool,
    workspace_id: Uuid,
    daemon_id: Uuid,
    run_id: Uuid,
    secret: [u8; 32],
) -> Result<(), ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if !is_unpaired(&mut tx, workspace_id, daemon_id).await? {
        return Err(ErrorCode::NotFound);
    }
    mark_running_in(&mut tx, workspace_id, daemon_id, run_id, secret).await?;
    tx.commit().await?;
    Ok(())
}

/// Call after checking the daemon connection in this same BEGIN IMMEDIATE
/// transaction. The caller commits on success or rolls back on error.
///
/// A duplicate start acknowledgement must never change a secret, restore
/// authority after a stop, or move the original start timestamp.
pub async fn mark_running_in(
    tx: &mut Transaction<'_, Sqlite>,
    workspace_id: Uuid,
    daemon_id: Uuid,
    run_id: Uuid,
    secret: [u8; 32],
) -> Result<(), ErrorCode> {
    let workspace_id = workspace_id.to_string();
    let daemon_id = daemon_id.to_string();
    let run_id = run_id.to_string();
    let hash = credential_hash(&secret);
    let (status, unused, same): (RunStatus, bool, bool) = sqlx::query_as(
        "SELECT r.status, r.credential_hash IS NULL, r.credential_hash IS ?
         FROM run r JOIN actor a ON a.workspace_id = r.workspace_id AND a.id = r.actor_id
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.id = ?
           AND r.ended_at IS NULL AND a.retired_at IS NULL",
    )
    .bind(hash.as_slice())
    .bind(&workspace_id)
    .bind(&daemon_id)
    .bind(&run_id)
    .fetch_one(&mut **tx)
    .await?;
    match status {
        RunStatus::Running | RunStatus::WaitingApproval if same => return Ok(()),
        RunStatus::Starting if unused => {}
        RunStatus::Running | RunStatus::WaitingApproval | RunStatus::Starting => {
            return Err(ErrorCode::Unauthorized);
        }
        RunStatus::Unknown => return Err(ErrorCode::RunUnknown),
        _ => return Err(ErrorCode::InvalidInput),
    }
    let now = now_ms();
    sqlx::query(
        "UPDATE run SET status = 'running', credential_hash = ?, started_at = coalesce(started_at, ?)
         WHERE workspace_id = ? AND daemon_id = ? AND id = ?",
    )
    .bind(hash.as_slice())
    .bind(now)
    .bind(&workspace_id)
    .bind(daemon_id)
    .bind(&run_id)
    .execute(&mut **tx)
    .await?;
    status_activity(tx, &workspace_id, &run_id, "run_started", status, now).await?;
    Ok(())
}

// Bound both daemon-supplied fields to the message limit. Preserve line
// breaks and tabs, replace other control characters and flag truncation
// visibly. Normalize before comparing replays as well as before storage.
fn bounded_text(text: &str) -> (String, bool) {
    let mut chars = text.chars();
    let mut body: String = chars
        .by_ref()
        .take(16_384)
        .map(|c| match c {
            '\n' | '\r' | '\t' => c,
            c if c.is_control() => char::REPLACEMENT_CHARACTER,
            _ => c,
        })
        .collect();
    let truncated = chars.next().is_some();
    if truncated {
        body.pop();
        body.push('…');
    }
    (body, truncated)
}

/// Expiry takes effect at the deadline, even if the first writer to
/// observe it is stopping or closing the run.
pub(super) async fn close_pending(
    db: &mut SqliteConnection,
    workspace_id: &str,
    run_id: &str,
    now: i64,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE agent_call SET state = 'missed', open_question = 0, finished_at = ?
         WHERE workspace_id = ? AND target_run_id = ? AND state = 'pending'",
    )
    .bind(now)
    .bind(workspace_id)
    .bind(run_id)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE approval
         SET decision = CASE WHEN expires_at <= ?1 THEN 'expired' ELSE 'canceled' END,
             decided_at = min(expires_at, ?1)
         WHERE workspace_id = ?2 AND run_id = ?3 AND decision IS NULL",
    )
    .bind(now)
    .bind(workspace_id)
    .bind(run_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Record the authoritative outcome alongside its event. The caller must
/// hold BEGIN IMMEDIATE and roll back on error. Only a new result returns
/// its message ID. Unknown revokes authority without releasing ownership.
pub async fn finish_run(
    tx: &mut Transaction<'_, Sqlite>,
    workspace_id: Uuid,
    daemon_id: impl Into<Option<Uuid>>,
    run_id: Uuid,
    status: RunStatus,
    native_stop_reason: Option<&str>,
    result: &str,
) -> Result<Option<String>, ErrorCode> {
    use RunStatus::{Canceled, Failed, Interrupted, Succeeded, Unknown};
    if !matches!(
        status,
        Succeeded | Failed | Canceled | Interrupted | Unknown
    ) {
        return Err(ErrorCode::InvalidInput);
    }
    let workspace_id = workspace_id.to_string();
    let daemon_id = daemon_id.into().map(|id| id.to_string());
    let run_id = run_id.to_string();
    let target = sqlx::query(
        "SELECT r.department_id, r.issue_id, r.actor_id, r.initiated_by, r.status,
                r.started_at IS NOT NULL AS admitted,
                r.native_stop_reason, s.conversation_id, d.home_id, w.system_actor_id
         FROM run r
         JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         JOIN department d ON d.workspace_id = r.workspace_id AND d.id = r.department_id
         JOIN workspace w ON w.workspace_id = r.workspace_id
         WHERE r.workspace_id = ? AND r.daemon_id IS ? AND r.id = ?",
    )
    .bind(&workspace_id)
    .bind(&daemon_id)
    .bind(&run_id)
    .fetch_one(&mut **tx)
    .await?;
    let (result, truncated) = bounded_text(result);
    let native_stop_reason = native_stop_reason.map(|reason| bounded_text(reason).0);
    let previous: RunStatus = target.try_get("status")?;
    if previous == status {
        let same_result = status == Unknown || sqlx::query_scalar::<_, bool>(
            "SELECT body = ? FROM message WHERE workspace_id = ? AND run_id = ? AND kind = 'result'",
        )
        .bind(result)
        .bind(&workspace_id)
        .bind(&run_id)
        .fetch_one(&mut **tx)
        .await?;
        if same_result
            && target.try_get::<Option<&str>, _>("native_stop_reason")?
                == native_stop_reason.as_deref()
        {
            return Ok(None);
        }
        return Err(ErrorCode::IdempotencyConflict);
    }
    match previous {
        Succeeded | Failed | Canceled | Interrupted => return Err(ErrorCode::IdempotencyConflict),
        RunStatus::Queued => return Err(ErrorCode::InvalidInput),
        // Before admission the daemon can only confirm the stop. A runner
        // could not have produced an outcome or lost ownership.
        RunStatus::Canceling if status != Canceled && !target.try_get::<bool, _>("admitted")? => {
            return Err(ErrorCode::InvalidInput);
        }
        _ => {}
    }

    let now = now_ms();
    if status != Unknown && target.try_get::<Option<&str>, _>("issue_id")?.is_none() {
        // A turn boundary or loss of ownership is not a terminal result.
        // Claim unanswered questions before pending input is marked missed.
        let department: &str = target.try_get("department_id")?;
        let workers: Vec<String> = sqlx::query_scalar(
            "UPDATE agent_call SET open_question = 0
             WHERE workspace_id = ? AND department_id = ? AND target_run_id = ?
               AND open_question = 1 RETURNING caller_run_id",
        )
        .bind(&workspace_id)
        .bind(department)
        .bind(&run_id)
        .fetch_all(&mut **tx)
        .await?;
        for worker_run in workers {
            let issue: Option<String> = sqlx::query_scalar(
                "INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id,
                     initiated_by, action, before, after, created_at)
                 SELECT i.workspace_id, ?, i.department_id, i.id, ?, w.initiated_by,
                        'status_changed', i.status, 'in_review', ?
                 FROM run w JOIN issue i ON i.workspace_id = w.workspace_id AND i.id = w.issue_id
                 WHERE w.workspace_id = ? AND w.id = ? AND i.department_id = ?
                   AND i.status NOT IN ('in_review', 'done', 'canceled')
                 RETURNING issue_id",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(target.try_get::<&str, _>("system_actor_id")?)
            .bind(now)
            .bind(&workspace_id)
            .bind(worker_run)
            .bind(department)
            .fetch_optional(&mut **tx)
            .await?;
            if let Some(issue) = issue {
                sqlx::query(
                    "UPDATE issue SET status = 'in_review', updated_at = ?
                     WHERE workspace_id = ? AND id = ?",
                )
                .bind(now)
                .bind(&workspace_id)
                .bind(issue)
                .execute(&mut **tx)
                .await?;
            }
        }
    }
    close_pending(tx, &workspace_id, &run_id, now).await?;
    sqlx::query(
        "UPDATE run SET status = ?, credential_hash = NULL, native_stop_reason = ?, ended_at = ?
         WHERE workspace_id = ? AND daemon_id IS ? AND id = ?",
    )
    .bind(status)
    .bind(native_stop_reason)
    .bind((status != Unknown).then_some(now))
    .bind(&workspace_id)
    .bind(daemon_id)
    .bind(&run_id)
    .execute(&mut **tx)
    .await?;
    if status == Unknown {
        status_activity(tx, &workspace_id, &run_id, "run_unknown", previous, now).await?;
        return Ok(None);
    }

    let result_id = Uuid::new_v4().to_string();
    let initiated_by: &str = target.try_get("initiated_by")?;
    sqlx::query(
        "INSERT INTO message (workspace_id, id, conversation_id, actor_id, run_id,
             initiated_by, kind, body, created_at) VALUES (?, ?, ?, ?, ?, ?, 'result', ?, ?)",
    )
    .bind(&workspace_id)
    .bind(&result_id)
    .bind(target.try_get::<&str, _>("conversation_id")?)
    .bind(target.try_get::<&str, _>("actor_id")?)
    .bind(&run_id)
    .bind(initiated_by)
    .bind(result)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    crate::product::departments::store_result_mentions(tx, &workspace_id, &result_id, truncated)
        .await?;

    if let Some(issue_id) = target.try_get::<Option<&str>, _>("issue_id")? {
        sqlx::query(
            "INSERT INTO message (workspace_id, id, conversation_id, actor_id,
                 initiated_by, kind, body, linked_issue_id, source_run_id, created_at)
             VALUES (?, ?, ?, ?, ?, 'notice', '', ?, ?, ?)",
        )
        .bind(&workspace_id)
        .bind(Uuid::new_v4().to_string())
        .bind(target.try_get::<&str, _>("home_id")?)
        .bind(target.try_get::<&str, _>("system_actor_id")?)
        .bind(initiated_by)
        .bind(issue_id)
        .bind(&run_id)
        .bind(now)
        .execute(&mut **tx)
        .await?;
    }
    status_activity(tx, &workspace_id, &run_id, "run_finished", previous, now).await?;
    Ok(Some(result_id))
}

pub(crate) async fn status_activity(
    tx: &mut Transaction<'_, Sqlite>,
    workspace_id: &str,
    run_id: &str,
    action: &str,
    before: RunStatus,
    now: i64,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id, run_id,
             initiated_by, action, before, after, created_at)
         SELECT workspace_id, ?, department_id, issue_id, actor_id, id,
                initiated_by, ?, ?, status, ? FROM run WHERE workspace_id = ? AND id = ?",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(action)
    .bind(before)
    .bind(now)
    .bind(workspace_id)
    .bind(run_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
