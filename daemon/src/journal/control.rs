use akaito_protocol::{Outcome, Role, Runtime, Start};
use sqlx::SqliteConnection;
use uuid::Uuid;

use super::{
    MAX_ACTIVE, MAX_STARTS, Phase, State, events::finish, read_state, record, require, write,
};
use crate::{Error, Result, Store};

/// Only a newly committed launch claim produces this value.
pub struct Launch {
    pub start: Start,
    pub used: bool,
    pub native_ref: Option<String>,
}

fn random_secret() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::Io)?;
    Ok(bytes)
}

async fn capacity(db: &mut SqliteConnection, limit: i64) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM machine) AND count(*) < ?
         FROM run JOIN machine USING (workspace_id) WHERE phase <> 'terminal'",
    )
    .bind(limit)
    .fetch_one(db)
    .await?)
}

/// A hint for Poll. Admission always checks again inside its transaction.
pub async fn can_start(store: &Store) -> Result<bool> {
    capacity(&mut *store.pool().acquire().await?, MAX_STARTS).await
}

async fn repeated(
    db: &mut SqliteConnection,
    workspace: &str,
    kind: &str,
    id: Uuid,
    run_id: Uuid,
    payload: &str,
) -> Result<bool> {
    let same: Option<bool> = sqlx::query_scalar(
        "SELECT kind=? AND run_id=? AND payload=? FROM command WHERE workspace_id=? AND id=?",
    )
    .bind(kind)
    .bind(run_id.to_string())
    .bind(payload)
    .bind(workspace)
    .bind(id.to_string())
    .fetch_optional(db)
    .await?;
    require(same != Some(false))?;
    Ok(same.is_some())
}

async fn reserve(db: &mut SqliteConnection, workspace: &str, start: &Start) -> Result<String> {
    let repository = start.repository_id.to_string();
    sqlx::query("SELECT 1 FROM repository WHERE workspace_id=? AND id=?")
        .bind(workspace)
        .bind(&repository)
        .fetch_optional(&mut *db)
        .await?
        .ok_or(Error::Repository)?;

    let issue = start.issue.as_ref().map(|i| i.id.to_string());
    let checkout = start
        .issue
        .as_ref()
        .map_or(start.session_id, |i| i.worktree_id)
        .to_string();
    sqlx::query(
        "INSERT INTO checkout (workspace_id,id,issue_id,repository_id) VALUES (?,?,?,?)
         ON CONFLICT DO NOTHING",
    )
    .bind(workspace)
    .bind(&checkout)
    .bind(&issue)
    .bind(&repository)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "SELECT 1 FROM checkout WHERE workspace_id=? AND id=? AND issue_id IS ? AND repository_id=?",
    )
    .bind(workspace)
    .bind(&checkout)
    .bind(&issue)
    .bind(&repository)
    .fetch_optional(&mut *db)
    .await?
    .ok_or(Error::JournalConflict)?;

    let role = match start.role {
        Role::Coordinator => "coordinator",
        Role::Worker => "worker",
    };
    let runtime = match start.runtime {
        Runtime::Fake => "fake",
        Runtime::Codex => "codex",
        Runtime::OpenCode => "opencode",
    };
    let bound = sqlx::query(
        "INSERT INTO runtime_session
         (workspace_id,id,actor_id,department_id,role,issue_id,repository_id,checkout_id,runtime)
         VALUES (?,?,?,?,?,?,?,?,?) ON CONFLICT(workspace_id,id) DO UPDATE SET id=excluded.id
         WHERE (actor_id,department_id,role,issue_id,repository_id,checkout_id,runtime) IS
           (excluded.actor_id,excluded.department_id,excluded.role,excluded.issue_id,
            excluded.repository_id,excluded.checkout_id,excluded.runtime)",
    )
    .bind(workspace)
    .bind(start.session_id.to_string())
    .bind(start.actor_id.to_string())
    .bind(start.department_id.to_string())
    .bind(role)
    .bind(issue)
    .bind(repository)
    .bind(&checkout)
    .bind(runtime)
    .execute(db)
    .await?;
    require(bound.rows_affected() == 1)?;
    Ok(checkout)
}

pub async fn start(store: &Store, start: &Start) -> Result<State> {
    start.validate().map_err(|_| Error::InvalidData)?;
    let payload = serde_json::to_string(start)?;
    let secret = random_secret()?;
    let (mut tx, workspace) = write(store).await?;
    if !repeated(
        &mut tx,
        &workspace,
        "start",
        start.command_id,
        start.run_id,
        &payload,
    )
    .await?
    {
        // In particular, a Stop tombstone must never acquire a session.
        require(read_state(&mut tx, start.run_id).await?.is_none())?;
        if !capacity(&mut tx, MAX_STARTS).await? {
            return Err(Error::JournalFull);
        }
        let checkout = reserve(&mut tx, &workspace, start).await?;
        let inserted = sqlx::query(
            "INSERT INTO run (workspace_id,id,secret,session_id,checkout_id) VALUES (?,?,?,?,?)
             ON CONFLICT DO NOTHING",
        )
        .bind(&workspace)
        .bind(start.run_id.to_string())
        .bind(secret.as_slice())
        .bind(start.session_id.to_string())
        .bind(checkout)
        .execute(&mut *tx)
        .await?;
        require(inserted.rows_affected() == 1)?;
        record(
            &mut tx,
            &workspace,
            start.run_id,
            start.command_id,
            "start",
            &payload,
        )
        .await?;
    }
    let state = read_state(&mut tx, start.run_id)
        .await?
        .ok_or(Error::InvalidData)?;
    tx.commit().await?;
    Ok(state)
}

/// A duplicate Launch can confirm the same grant but can never spawn another task.
pub async fn launch(
    store: &Store,
    run_id: Uuid,
    command_id: Uuid,
    grant: bool,
) -> Result<Option<Launch>> {
    let (mut tx, workspace) = write(store).await?;
    let (payload, granted, used, native_ref): (String, Option<bool>, bool, Option<String>) =
        sqlx::query_as(
            "SELECT c.payload,c.launch,s.used,s.native_ref FROM command c
             JOIN run r ON r.workspace_id=c.workspace_id AND r.id=c.run_id
             JOIN runtime_session s ON s.workspace_id=r.workspace_id AND s.id=r.session_id
             WHERE c.workspace_id=? AND c.run_id=? AND c.id=? AND c.kind='start'",
        )
        .bind(&workspace)
        .bind(run_id.to_string())
        .bind(command_id.to_string())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::JournalConflict)?;
    if let Some(previous) = granted {
        require(grant == previous)?;
        tx.commit().await?;
        return Ok(None);
    }

    sqlx::query("UPDATE command SET completed=1, acked=1, launch=? WHERE workspace_id=? AND id=?")
        .bind(grant)
        .bind(&workspace)
        .bind(command_id.to_string())
        .execute(&mut *tx)
        .await?;
    let state = read_state(&mut tx, run_id)
        .await?
        .ok_or(Error::InvalidData)?;
    let mut claim = None;
    if state.phase == Phase::Journaled {
        if grant && !state.stopping {
            let start: Start = serde_json::from_str(&payload)?;
            require(start.run_id == run_id && start.command_id == command_id)?;
            start.validate().map_err(|_| Error::InvalidData)?;
            sqlx::query("UPDATE run SET phase='launched' WHERE workspace_id=? AND id=?")
                .bind(&workspace)
                .bind(run_id.to_string())
                .execute(&mut *tx)
                .await?;
            claim = Some(Launch {
                start,
                used,
                native_ref,
            });
        } else {
            finish(&mut tx, &workspace, run_id, Outcome::Canceled).await?;
        }
    }
    tx.commit().await?;
    Ok(claim)
}

pub async fn stop(store: &Store, run_id: Uuid, command_id: Uuid) -> Result<State> {
    let secret = random_secret()?;
    let (mut tx, workspace) = write(store).await?;
    if !repeated(&mut tx, &workspace, "stop", command_id, run_id, "{}").await? {
        let state = read_state(&mut tx, run_id).await?;
        if state.is_none() && !capacity(&mut tx, MAX_ACTIVE).await? {
            return Err(Error::JournalFull);
        }
        sqlx::query(
            "INSERT INTO run (workspace_id,id,secret,stopping) VALUES (?,?,?,1)
             ON CONFLICT(workspace_id,id) DO UPDATE SET stopping=1",
        )
        .bind(&workspace)
        .bind(run_id.to_string())
        .bind(secret.as_slice())
        .execute(&mut *tx)
        .await?;
        record(&mut tx, &workspace, run_id, command_id, "stop", "{}").await?;
        // Only a run that provably never began can be canceled on receipt alone.
        if state.is_none_or(|s| s.phase == Phase::Journaled) {
            finish(&mut tx, &workspace, run_id, Outcome::Canceled).await?;
        }
    }
    let state = read_state(&mut tx, run_id)
        .await?
        .ok_or(Error::InvalidData)?;
    tx.commit().await?;
    Ok(state)
}
