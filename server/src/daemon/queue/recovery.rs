//! The local journal describes what the daemon can replay. Only the
//! committed server cursor and launch acknowledgement establish authority.

use std::collections::BTreeSet;

use akaito_protocol::{Client, LocalCursor, PAGE_SIZE, RemoteCursor, Server};
use sqlx::SqlitePool;
use uuid::Uuid;

use super::{Connection, ErrorCode, uuid};
use crate::product::runs::{RunStatus, finish_run};

pub async fn sync(
    pool: &SqlitePool,
    connection: Connection,
    local: &[LocalCursor],
    after: Option<Uuid>,
) -> Result<Server, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    if local.len() > PAGE_SIZE {
        return Err(ErrorCode::InvalidInput);
    }
    Client::Sync {
        local: local.to_vec(),
        after,
    }
    .validate()
    .map_err(|_| ErrorCode::InvalidInput)?;

    let workspace = connection.workspace_id.to_string();
    let daemon = connection.daemon_id.to_string();
    // The run at the page boundary may have finished since the last sync.
    if let Some(id) = after {
        sqlx::query("SELECT 1 FROM run WHERE workspace_id = ? AND daemon_id = ? AND id = ?")
            .bind(&workspace)
            .bind(&daemon)
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await?;
    }

    let mut page: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM run WHERE workspace_id = ? AND daemon_id = ? AND id > ?
           AND status IN ('queued','starting','running','waiting_approval','canceling','unknown')
         ORDER BY id LIMIT ?",
    )
    .bind(&workspace)
    .bind(&daemon)
    .bind(after.map(|id| id.to_string()).unwrap_or_default())
    .bind(PAGE_SIZE as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    let next = if page.len() > PAGE_SIZE {
        page.pop();
        Some(uuid(&page[PAGE_SIZE - 1])?)
    } else {
        None
    };

    let mut ids = BTreeSet::from_iter(page);
    ids.extend(local.iter().map(|item| item.run_id.to_string()));
    let rows: Vec<(String, RunStatus, i64, bool)> = sqlx::query_as(
        "SELECT r.id, r.status, r.event_cursor, coalesce(e.turn_continues, 0)
         FROM run r LEFT JOIN run_event e ON e.workspace_id = r.workspace_id
             AND e.run_id = r.id AND e.seq = r.event_cursor
         WHERE r.workspace_id = ? AND r.daemon_id = ?
           AND r.id IN (SELECT value FROM json_each(?))
         ORDER BY r.id",
    )
    .bind(workspace)
    .bind(daemon)
    .bind(serde_json::to_string(&ids).map_err(|_| ErrorCode::Internal)?)
    .fetch_all(&mut *tx)
    .await?;
    if rows.len() != ids.len() {
        return Err(ErrorCode::NotFound);
    }
    let mut runs = Vec::with_capacity(rows.len());
    for (id, status, cursor, turn_continues) in rows {
        runs.push(RemoteCursor {
            run_id: uuid(&id)?,
            status: status.into(),
            cursor,
            turn_continues,
        });
    }
    tx.commit().await?;
    Ok(Server::Synced { runs, next })
}

pub async fn lost(
    pool: &SqlitePool,
    connection: Connection,
    run_id: Uuid,
) -> Result<(), ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    let (status, authorized): (RunStatus, bool) = sqlx::query_as(
        "SELECT r.status, c.acked_at IS NOT NULL
         FROM run r JOIN command c ON c.workspace_id = r.workspace_id AND c.run_id = r.id
           AND c.daemon_id = r.daemon_id AND c.kind = 'start'
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.id = ?",
    )
    .bind(connection.workspace_id.to_string())
    .bind(connection.daemon_id.to_string())
    .bind(run_id.to_string())
    .fetch_one(&mut *tx)
    .await?;
    // A missing journal cannot prove termination, even at cursor zero.
    // Unlaunched starts and stops remain available under their original IDs.
    if authorized
        && matches!(
            status,
            RunStatus::Starting
                | RunStatus::Running
                | RunStatus::WaitingApproval
                | RunStatus::Canceling
        )
    {
        finish_run(
            &mut tx,
            connection.workspace_id,
            connection.daemon_id,
            run_id,
            RunStatus::Unknown,
            None,
            "",
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
