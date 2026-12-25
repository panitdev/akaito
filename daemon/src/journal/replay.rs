use akaito_protocol::{Client, LocalCursor, PAGE_SIZE, RuntimeEvent};
use uuid::Uuid;

use super::{read_state, require, secret, write};
use crate::{Error, Result, Store};

/// An exclusive local cursor. Server Sync uses its own independent cursor.
pub async fn page(store: &Store, after: Option<Uuid>) -> Result<Vec<LocalCursor>> {
    // Merge the two ordered partial indexes before looking up the page.
    // A run may have several receipts and unacknowledged events at once.
    let rows: Vec<(String, i64, i64, bool)> = sqlx::query_as(
        "WITH replay(id) AS (
           SELECT id FROM run INDEXED BY replay_run
           WHERE workspace_id=(SELECT workspace_id FROM machine) AND id>?1
             AND (phase<>'terminal' OR acked<through)
           UNION
           SELECT run_id FROM command INDEXED BY replay_command
           WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id>?1
             AND acked=0 AND (kind IN ('start','stop') OR delivered=1 OR allowed IS NOT NULL)
           ORDER BY id LIMIT ?2
         )
         SELECT id,through,acked,phase<>'terminal' FROM replay CROSS JOIN run USING (id)
         WHERE workspace_id=(SELECT workspace_id FROM machine) ORDER BY id",
    )
    .bind(after.map_or_else(String::new, |id| id.to_string()))
    .bind(PAGE_SIZE as i64)
    .fetch_all(store.pool())
    .await?;
    rows.into_iter()
        .map(|(id, through, acked, active)| {
            Ok(LocalCursor {
                run_id: id.parse()?,
                through,
                acked,
                active,
            })
        })
        .collect()
}

/// Return one durable frame. Reading never marks anything sent. An unconfirmed
/// ResponseAck waits for the corresponding RequestPending to leave the spool.
pub async fn pending(store: &Store, run_id: Uuid) -> Result<Option<Client>> {
    let mut tx = store.pool().begin().await?;
    let state = read_state(&mut tx, run_id)
        .await?
        .ok_or(Error::JournalConflict)?;
    let command: Option<(String, String, Option<bool>)> = sqlx::query_as(
        "SELECT id,kind,allowed FROM command INDEXED BY replay_command
         WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id=?1
           AND acked=0 AND (kind IN ('start','stop') OR delivered=1 OR allowed IS NOT NULL)
           AND (allowed IS NULL OR id NOT IN (
             SELECT coalesce(json_extract(payload,'$.approval_id'),'')
             FROM run_event WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id=?1))
         ORDER BY CASE kind WHEN 'stop' THEN 0 WHEN 'start' THEN 1 WHEN 'input' THEN 2 ELSE 3 END,
                  rowid LIMIT 1",
    )
    .bind(run_id.to_string())
    .fetch_optional(&mut *tx)
    .await?;
    let next = if let Some((id, kind, allowed)) = command {
        let id = id.parse()?;
        Some(match kind.as_str() {
            "start" => {
                let bytes = sqlx::query_scalar(
                    "SELECT secret FROM run
                     WHERE workspace_id=(SELECT workspace_id FROM machine) AND id=?",
                )
                .bind(run_id.to_string())
                .fetch_one(&mut *tx)
                .await?;
                Client::StartAck {
                    command_id: id,
                    run_id,
                    secret: secret(bytes)?,
                }
            }
            "stop" => Client::StopAck {
                command_id: id,
                run_id,
            },
            "input" => Client::InputAck {
                run_id,
                message_id: id,
            },
            "respond" => Client::ResponseAck {
                run_id,
                approval_id: id,
                allowed: allowed.ok_or(Error::InvalidData)?,
            },
            _ => return Err(Error::InvalidData),
        })
    } else if state.acked < state.through {
        let seq = state.acked + 1;
        let payload: String = sqlx::query_scalar(
            "SELECT payload FROM run_event
             WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id=? AND seq=?",
        )
        .bind(run_id.to_string())
        .bind(seq)
        .fetch_one(&mut *tx)
        .await?;
        let event: RuntimeEvent = serde_json::from_str(&payload)?;
        event.validate().map_err(|_| Error::InvalidData)?;
        Some(Client::Event { run_id, seq, event })
    } else {
        None
    };
    tx.commit().await?;
    Ok(next)
}

/// Use only after the matching Server::Ack. StartAck uses launch instead.
pub async fn confirmed(store: &Store, sent: &Client) -> Result<()> {
    let (kind, run_id, id, allowed) = match sent {
        Client::StopAck { command_id, run_id } => ("stop", run_id, command_id, None),
        Client::InputAck { run_id, message_id } => ("input", run_id, message_id, None),
        Client::ResponseAck {
            run_id,
            approval_id,
            allowed,
        } => ("respond", run_id, approval_id, Some(*allowed)),
        _ => return Err(Error::InvalidData),
    };
    let (mut tx, workspace) = write(store).await?;
    let updated = sqlx::query(
        "UPDATE command SET acked=1
         WHERE workspace_id=? AND run_id=? AND id=? AND kind=? AND completed=1 AND allowed IS ?
           AND (kind<>'respond' OR NOT EXISTS (
             SELECT 1 FROM run_event e WHERE e.workspace_id=command.workspace_id
               AND e.run_id=command.run_id AND json_extract(e.payload,'$.approval_id')=command.id))",
    )
    .bind(workspace)
    .bind(run_id.to_string())
    .bind(id.to_string())
    .bind(kind)
    .bind(allowed)
    .execute(&mut *tx)
    .await?;
    require(updated.rows_affected() == 1)?;
    tx.commit().await?;
    Ok(())
}
