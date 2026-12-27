use akaito_protocol::{Outcome, PAGE_SIZE, RuntimeEvent, terminal_text};
use sqlx::SqliteConnection;
use uuid::Uuid;

use super::{MAX_EVENT_BYTES, MAX_EVENTS, Phase, read_state, require, write};
use crate::{Error, Result, Store};

// Two terminal strings of at most 16,385 scalars (4 UTF-8 bytes each)
// plus JSON metadata. Allowed escaped controls use only two bytes each.
const TERMINAL_RESERVE: i64 = 192 * 1024;

fn terminal(event: &RuntimeEvent) -> bool {
    matches!(
        event,
        RuntimeEvent::TurnFinished { .. } | RuntimeEvent::RuntimeDisconnected { .. }
    )
}

pub async fn append(store: &Store, run_id: Uuid, mut event: RuntimeEvent) -> Result<i64> {
    match &mut event {
        RuntimeEvent::TurnFinished {
            result,
            native_stop_reason,
            ..
        } => {
            *result = terminal_text(result);
            if let Some(reason) = native_stop_reason {
                *reason = terminal_text(reason);
            }
        }
        RuntimeEvent::RuntimeDisconnected { reason, .. } => *reason = terminal_text(reason),
        _ => {}
    }
    event.validate().map_err(|_| Error::InvalidData)?;
    let payload = serde_json::to_string(&event)?;
    let (mut tx, workspace) = write(store).await?;
    let state = read_state(&mut tx, run_id)
        .await?
        .ok_or(Error::JournalConflict)?;
    require(state.phase == Phase::Launched)?;
    if state.between_turns() {
        // Stray progress cannot consume a continuation or reopen tool access.
        require(
            terminal(&event)
                || (state.prompt_claimed && matches!(event, RuntimeEvent::TurnStarted { .. })),
        )?;
    }
    match &event {
        RuntimeEvent::TurnStarted {
            native_ref,
            checkout,
            ..
        } => {
            // The checkout must match the one prepared locally for this exact session.
            let updated = sqlx::query(
                "UPDATE runtime_session SET native_ref=?, used=1
                 WHERE workspace_id=? AND id=(
                    SELECT r.session_id FROM run r
                    JOIN checkout c ON c.workspace_id=r.workspace_id AND c.id=r.checkout_id
                    WHERE r.workspace_id=? AND r.id=? AND c.state='ready'
                      AND c.branch IS ? AND (c.issue_id IS NULL OR c.base_revision=?))",
            )
            .bind(native_ref)
            .bind(&workspace)
            .bind(&workspace)
            .bind(run_id.to_string())
            .bind(checkout.as_ref().map(|c| &c.branch))
            .bind(checkout.as_ref().map(|c| &c.base_revision))
            .execute(&mut *tx)
            .await?;
            require(updated.rows_affected() == 1)?;
        }
        RuntimeEvent::RequestWithdrawn { approval_id } => {
            let updated = sqlx::query(
                "UPDATE approval SET withdrawn_seq=?
                 WHERE workspace_id=? AND run_id=? AND id=? AND responded=0 AND withdrawn_seq IS NULL",
            )
            .bind(state.through + 1)
            .bind(&workspace)
            .bind(run_id.to_string())
            .bind(approval_id.to_string())
            .execute(&mut *tx)
            .await?;
            require(updated.rows_affected() == 1)?;
        }
        RuntimeEvent::RequestPending {
            approval_id,
            native_id,
            expires_at,
            ..
        } => {
            let open: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM approval WHERE workspace_id=? AND run_id=? AND responded=0 AND withdrawn_seq IS NULL",
            )
            .bind(&workspace)
            .bind(run_id.to_string())
            .fetch_one(&mut *tx)
            .await?;
            if open >= PAGE_SIZE as i64 {
                return Err(Error::JournalFull);
            }
            let inserted = sqlx::query(
                "INSERT INTO approval (workspace_id,id,run_id,native_id,expires_at)
                 SELECT ?,?,?,?,? WHERE NOT EXISTS
                   (SELECT 1 FROM command WHERE workspace_id=? AND id=?)
                 ON CONFLICT DO NOTHING",
            )
            .bind(&workspace)
            .bind(approval_id.to_string())
            .bind(run_id.to_string())
            .bind(native_id)
            .bind(expires_at)
            .bind(&workspace)
            .bind(approval_id.to_string())
            .execute(&mut *tx)
            .await?;
            require(inserted.rows_affected() == 1)?;
        }
        _ => {}
    }
    let seq = insert(&mut tx, &workspace, run_id, &payload, terminal(&event)).await?;
    tx.commit().await?;
    Ok(seq)
}

async fn insert(
    db: &mut SqliteConnection,
    workspace: &str,
    run_id: Uuid,
    payload: &str,
    ending: bool,
) -> Result<i64> {
    let (events, bytes): (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(length(CAST(payload AS BLOB))),0)
         FROM run_event WHERE workspace_id=? AND run_id=?",
    )
    .bind(workspace)
    .bind(run_id.to_string())
    .fetch_one(&mut *db)
    .await?;
    let (slots, reserve) = if ending {
        (0, 0)
    } else {
        (1, TERMINAL_RESERVE)
    };
    if events + slots >= MAX_EVENTS || bytes + payload.len() as i64 + reserve > MAX_EVENT_BYTES {
        return Err(Error::JournalFull);
    }
    // event_advance increments through in the same statement.
    let seq = sqlx::query_scalar(
        "INSERT INTO run_event (workspace_id,run_id,seq,payload)
         SELECT workspace_id,id,through+1,? FROM run WHERE workspace_id=? AND id=? RETURNING seq",
    )
    .bind(payload)
    .bind(workspace)
    .bind(run_id.to_string())
    .fetch_one(&mut *db)
    .await?;
    if ending {
        sqlx::query("UPDATE run SET phase='finishing' WHERE workspace_id=? AND id=?")
            .bind(workspace)
            .bind(run_id.to_string())
            .execute(db)
            .await?;
    }
    Ok(seq)
}

pub(super) async fn finish(
    db: &mut SqliteConnection,
    workspace: &str,
    run_id: Uuid,
    outcome: Outcome,
) -> Result<()> {
    let payload = serde_json::to_string(&RuntimeEvent::TurnFinished {
        outcome,
        native_stop_reason: None,
        result: String::new(),
    })?;
    insert(db, workspace, run_id, &payload, true).await?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Ack {
    Missing,
    Stored,
    Continue,
    Closed,
}

/// Use for both EventAck and sync. Only Continue authorizes a fresh prompt on
/// this same adapter. A repeat cursor cannot grant that permission again.
pub async fn acknowledge(
    store: &Store,
    run_id: Uuid,
    cursor: i64,
    turn_continues: bool,
    live: bool,
) -> Result<Ack> {
    let (mut tx, workspace) = write(store).await?;
    let Some(state) = read_state(&mut tx, run_id).await? else {
        tx.commit().await?;
        return Ok(Ack::Missing);
    };
    require((state.acked..=state.through).contains(&cursor))?;
    if cursor == state.acked {
        require(state.turn_continues == turn_continues)?;
        tx.commit().await?;
        return Ok(Ack::Stored);
    }
    let payload: String = sqlx::query_scalar(
        "SELECT payload FROM run_event WHERE workspace_id=? AND run_id=? AND seq=?",
    )
    .bind(&workspace)
    .bind(run_id.to_string())
    .bind(cursor)
    .fetch_one(&mut *tx)
    .await?;
    let event: RuntimeEvent = serde_json::from_str(&payload)?;
    let mut phase = state.phase;
    let mut result = Ack::Stored;
    let mut follow_up = None;
    if turn_continues {
        require(
            state.phase == Phase::Finishing
                && state.through == cursor
                && matches!(
                    event,
                    RuntimeEvent::TurnFinished {
                        outcome: Outcome::Succeeded,
                        ..
                    }
                ),
        )?;
        let (fake, pending): (bool, bool) = sqlx::query_as(
            "SELECT s.runtime='fake', EXISTS (SELECT 1 FROM approval a
               WHERE a.workspace_id=r.workspace_id AND a.run_id=r.id AND a.responded=0 AND a.withdrawn_seq IS NULL)
             FROM run r JOIN runtime_session s ON s.workspace_id=r.workspace_id AND s.id=r.session_id
             WHERE r.workspace_id=? AND r.id=?",
        )
        .bind(&workspace)
        .bind(run_id.to_string())
        .fetch_one(&mut *tx)
        .await?;
        if live && !state.stopping && !pending {
            phase = Phase::Launched;
            result = Ack::Continue;
        } else {
            // The preceding success is already stored. Record a separate outcome
            // for the continuation that cannot safely start.
            follow_up = Some(if !fake && !live {
                Outcome::Unknown
            } else if state.stopping {
                Outcome::Canceled
            } else {
                Outcome::Interrupted
            });
        }
    } else if terminal(&event) {
        require(state.phase == Phase::Finishing && state.through == cursor)?;
        phase = match event {
            RuntimeEvent::TurnFinished {
                outcome: Outcome::Unknown,
                ..
            }
            | RuntimeEvent::RuntimeDisconnected {
                proven_stopped: false,
                ..
            } => Phase::Unknown,
            _ => Phase::Terminal,
        };
        result = Ack::Closed;
    }
    sqlx::query("UPDATE run SET acked=?,turn_continues=?,phase=? WHERE workspace_id=? AND id=?")
        .bind(cursor)
        .bind(turn_continues)
        .bind(phase)
        .bind(&workspace)
        .bind(run_id.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM run_event WHERE workspace_id=? AND run_id=? AND seq<=?")
        .bind(&workspace)
        .bind(run_id.to_string())
        .bind(cursor)
        .execute(&mut *tx)
        .await?;
    if let Some(outcome) = follow_up {
        finish(&mut tx, &workspace, run_id, outcome).await?;
    }
    tx.commit().await?;
    Ok(result)
}

/// Only at process startup, under the exclusive Store lock, before tasks exist.
/// Leave all journaled commands and unconfirmed terminal evidence for replay.
pub async fn recover(store: &Store) -> Result<()> {
    loop {
        let (mut tx, workspace) = write(store).await?;
        let row: Option<(String, bool)> = sqlx::query_as(
            "SELECT r.id,s.runtime='fake' FROM run r
             JOIN runtime_session s ON s.workspace_id=r.workspace_id AND s.id=r.session_id
             WHERE r.workspace_id=? AND r.phase='launched' ORDER BY r.id LIMIT 1",
        )
        .bind(&workspace)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((id, fake)) = row else {
            tx.commit().await?;
            return Ok(());
        };
        // An in-process fake cannot outlive the locked process.
        let outcome = if fake {
            Outcome::Interrupted
        } else {
            Outcome::Unknown
        };
        finish(&mut tx, &workspace, id.parse()?, outcome).await?;
        tx.commit().await?;
    }
}
