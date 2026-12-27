//! Durable state for one paired machine. See docs/journal.md for driver ordering.

mod control;
mod delivery;
mod events;
mod replay;

use akaito_protocol::{PAGE_SIZE, Secret};
use sqlx::{Sqlite, SqliteConnection, Transaction};
use uuid::Uuid;

use crate::{Error, Result, Store};

pub use control::{Launch, can_start, launch, start, stop};
pub use delivery::{
    Input, Response, ResponseState, delivered, due_denial, input, respond, responded,
};
pub use events::{Ack, acknowledge, append, recover};
pub use replay::{confirmed, page, pending};

/// Leave an extra page for pre-admission Stops when all execution slots are full.
pub const MAX_STARTS: i64 = PAGE_SIZE as i64;
pub const MAX_ACTIVE: i64 = MAX_STARTS + PAGE_SIZE as i64;
/// Per run, including the final event.
pub const MAX_EVENTS: i64 = 512;
pub const MAX_EVENT_BYTES: i64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Phase {
    Journaled,
    Launched,
    Finishing,
    Terminal,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct State {
    pub phase: Phase,
    pub stopping: bool,
    pub through: i64,
    pub acked: i64,
    pub turn_continues: bool,
    pub prompt_claimed: bool,
}

impl State {
    fn between_turns(self) -> bool {
        self.phase == Phase::Launched && self.acked == self.through && self.turn_continues
    }

    pub fn waiting_for_prompt(self) -> bool {
        self.between_turns() && !self.stopping && !self.prompt_claimed
    }
}

async fn write(store: &Store) -> Result<(Transaction<'static, Sqlite>, String)> {
    let mut tx = store.pool().begin_with("BEGIN IMMEDIATE").await?;
    let workspace: String = sqlx::query_scalar("SELECT workspace_id FROM machine")
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::InvalidData)?;
    Ok((tx, workspace))
}

async fn read_state(db: &mut SqliteConnection, run_id: Uuid) -> Result<Option<State>> {
    Ok(sqlx::query_as(
        "SELECT phase, stopping, through, acked, turn_continues,
                through=acked AND turn_continues=1 AND EXISTS(
                    SELECT 1 FROM command c WHERE c.workspace_id=run.workspace_id
                      AND c.run_id=run.id AND c.prompt_after=run.acked
                ) AS prompt_claimed
         FROM run WHERE workspace_id=(SELECT workspace_id FROM machine) AND id=?",
    )
    .bind(run_id.to_string())
    .fetch_optional(db)
    .await?)
}

pub async fn state(store: &Store, run_id: Uuid) -> Result<Option<State>> {
    read_state(&mut *store.pool().acquire().await?, run_id).await
}

/// Resolve only for a current, authorized tool call. Never give this secret to the runtime.
pub async fn tool_secret(store: &Store, run_id: Uuid) -> Result<Secret> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT secret FROM run JOIN machine USING (workspace_id)
         WHERE id=? AND phase='launched' AND stopping=0 AND (through>acked OR turn_continues=0)
           AND NOT EXISTS (SELECT 1 FROM approval a WHERE a.workspace_id=run.workspace_id
                           AND a.run_id=run.id AND a.responded=0 AND a.withdrawn_seq IS NULL)",
    )
    .bind(run_id.to_string())
    .fetch_optional(store.pool())
    .await?
    .ok_or(Error::JournalConflict)?;
    secret(bytes)
}

fn secret(bytes: Vec<u8>) -> Result<Secret> {
    Ok(Secret(bytes.try_into().map_err(|_| Error::InvalidData)?))
}

fn require(condition: bool) -> Result<()> {
    condition.then_some(()).ok_or(Error::JournalConflict)
}

// Approval IDs are reserved for the corresponding response from the moment
// RequestPending is stored, including while disconnected.
async fn record(
    db: &mut SqliteConnection,
    workspace: &str,
    run_id: Uuid,
    id: Uuid,
    kind: &str,
    payload: &str,
) -> Result<()> {
    let inserted = sqlx::query(
        "INSERT INTO command (workspace_id,id,run_id,kind,payload,completed)
         SELECT ?,?,?,?,?,? WHERE NOT EXISTS (SELECT 1 FROM approval WHERE workspace_id=? AND id=?)
         ON CONFLICT DO NOTHING",
    )
    .bind(workspace)
    .bind(id.to_string())
    .bind(run_id.to_string())
    .bind(kind)
    .bind(payload)
    .bind(kind == "stop")
    .bind(workspace)
    .bind(id.to_string())
    .execute(db)
    .await?;
    require(inserted.rows_affected() == 1)
}
