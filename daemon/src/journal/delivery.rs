//! The run task serializes native calls. A receipt describes what the runtime
//! actually accepted, even if it took longer than a deadline to return.

use akaito_protocol::{InputMode, Job, Server};
use serde_json::json;
use sqlx::SqliteConnection;
use uuid::Uuid;

use super::{Phase, read_state, record, require, write};
use crate::{Error, Result, Store, now_ms};

#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Deliver,
    Pending,
    Delivered,
}

/// A declined steer remains incomplete. A later prompt gets the same message.
pub async fn input(store: &Store, job: &Job) -> Result<Input> {
    let Job::Input {
        run_id,
        message_id,
        mode,
        body,
        notices,
    } = job
    else {
        return Err(Error::InvalidData);
    };
    Server::Work { job: job.clone() }
        .validate()
        .map_err(|_| Error::InvalidData)?;
    // A refused steer can acquire context on a later home prompt. Context
    // never changes the human body or grants another prompt claim.
    let payload = json!({"body": body}).to_string();
    let (mut tx, workspace) = write(store).await?;
    if !notices.is_empty() {
        let home: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM run r JOIN runtime_session s
               ON s.workspace_id = r.workspace_id AND s.id = r.session_id
             WHERE r.workspace_id = ? AND r.id = ? AND s.role = 'coordinator')",
        )
        .bind(&workspace)
        .bind(run_id.to_string())
        .fetch_one(&mut *tx)
        .await?;
        require(home)?;
    }
    let previous: Option<(bool, bool, bool)> = sqlx::query_as(
        "SELECT kind='input' AND run_id=? AND payload=?, delivered IS 1, prompt_after IS NOT NULL
         FROM command WHERE workspace_id=? AND id=?",
    )
    .bind(run_id.to_string())
    .bind(&payload)
    .bind(&workspace)
    .bind(message_id.to_string())
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((same, done, claimed)) = previous {
        require(same)?;
        if done || claimed || *mode == InputMode::Steer {
            tx.commit().await?;
            return Ok(if done {
                Input::Delivered
            } else {
                Input::Pending
            });
        }
    }
    let state = read_state(&mut tx, *run_id)
        .await?
        .ok_or(Error::JournalConflict)?;
    require(state.phase == Phase::Launched && !state.stopping)?;
    require(match mode {
        InputMode::Prompt => state.waiting_for_prompt(),
        InputMode::Steer => !state.between_turns(),
    })?;
    if previous.is_none() {
        record(&mut tx, &workspace, *run_id, *message_id, "input", &payload).await?;
    }
    if *mode == InputMode::Prompt {
        let claim = sqlx::query(
            "UPDATE command SET prompt_after=? WHERE workspace_id=? AND id=?
               AND kind='input' AND completed=0 AND prompt_after IS NULL",
        )
        .bind(state.acked)
        .bind(&workspace)
        .bind(message_id.to_string())
        .execute(&mut *tx)
        .await?;
        require(claim.rows_affected() == 1)?;
    }
    tx.commit().await?;
    Ok(Input::Deliver)
}

pub async fn delivered(store: &Store, run_id: Uuid, message_id: Uuid) -> Result<()> {
    let (mut tx, workspace) = write(store).await?;
    let updated = sqlx::query(
        "UPDATE command SET completed=1,delivered=1
         WHERE workspace_id=? AND run_id=? AND id=? AND kind='input'",
    )
    .bind(workspace)
    .bind(run_id.to_string())
    .bind(message_id.to_string())
    .execute(&mut *tx)
    .await?;
    require(updated.rows_affected() == 1)?;
    tx.commit().await?;
    Ok(())
}

pub enum ResponseState {
    Send(Response),
    Pending,
    Responded(bool),
}

/// Tied to one locally journaled native request. Do not log the native ID.
pub struct Response {
    workspace: String,
    run_id: Uuid,
    approval_id: Uuid,
    native_id: String,
    expires_at: i64,
    eligible: bool,
    submitted: Option<bool>,
}

impl Response {
    pub fn native_id(&self) -> &str {
        &self.native_id
    }

    /// The run task serializes this final check and native submission with
    /// Stop, revocation and terminal events. Never hold SQL across adapter I/O.
    pub async fn authorize(&mut self, store: &Store) -> Result<bool> {
        require(self.submitted.is_none())?;
        let (mut tx, workspace) = write(store).await?;
        require(workspace == self.workspace)?;
        let live_grant: bool = sqlx::query_scalar(
            "SELECT r.stopping=0 AND json_extract(c.payload,'$.allow') IS 1
             FROM command c JOIN approval a USING (workspace_id,id,run_id)
             JOIN run r ON r.workspace_id=c.workspace_id AND r.id=c.run_id
             WHERE c.workspace_id=? AND c.run_id=? AND c.id=? AND c.kind='respond'
               AND c.completed=0 AND a.responded=0 AND a.withdrawn_seq IS NULL AND a.native_id=? AND a.expires_at=?
               AND r.phase='launched'",
        )
        .bind(workspace)
        .bind(self.run_id.to_string())
        .bind(self.approval_id.to_string())
        .bind(&self.native_id)
        .bind(self.expires_at)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::JournalConflict)?;
        tx.commit().await?;
        let allow = self.eligible && live_grant && now_ms() < self.expires_at;
        self.submitted = Some(allow);
        Ok(allow)
    }
}

pub async fn respond(store: &Store, job: &Job) -> Result<ResponseState> {
    let Job::Respond {
        run_id,
        approval_id,
        allow,
    } = job
    else {
        return Err(Error::InvalidData);
    };
    let (mut tx, workspace) = write(store).await?;
    let result = claim(&mut tx, &workspace, *run_id, *approval_id, Some(*allow)).await?;
    tx.commit().await?;
    Ok(result)
}

/// Claim one expiry or cancellation at a time, even with the link offline.
/// Set authority_lost on revocation. An ordinary disconnect is not revocation.
pub async fn due_denial(
    store: &Store,
    run_id: Uuid,
    authority_lost: bool,
) -> Result<Option<Response>> {
    let (mut tx, workspace) = write(store).await?;
    if authority_lost {
        // Fence outstanding claims and later work even if there are no
        // unclaimed approvals left to deny.
        sqlx::query(
            "UPDATE run SET stopping=1 WHERE workspace_id=? AND id=?
               AND phase IN ('journaled','launched','finishing')",
        )
        .bind(&workspace)
        .bind(run_id.to_string())
        .execute(&mut *tx)
        .await?;
    }
    let id: Option<String> = sqlx::query_scalar(
        "SELECT a.id FROM approval a JOIN run r ON r.workspace_id=a.workspace_id AND r.id=a.run_id
         WHERE a.workspace_id=? AND a.run_id=? AND a.responded=0 AND a.withdrawn_seq IS NULL AND r.phase='launched'
           AND (a.expires_at<=? OR r.stopping=1)
           AND NOT EXISTS (SELECT 1 FROM command c WHERE c.workspace_id=a.workspace_id AND c.id=a.id)
         ORDER BY a.expires_at,a.id LIMIT 1",
    )
    .bind(&workspace)
    .bind(run_id.to_string())
    .bind(now_ms())
    .fetch_optional(&mut *tx)
    .await?;
    let response = if let Some(id) = id {
        let ResponseState::Send(response) =
            claim(&mut tx, &workspace, run_id, id.parse()?, None).await?
        else {
            return Err(Error::InvalidData);
        };
        Some(response)
    } else {
        None
    };
    tx.commit().await?;
    Ok(response)
}

async fn claim(
    db: &mut SqliteConnection,
    workspace: &str,
    run_id: Uuid,
    approval_id: Uuid,
    requested: Option<bool>,
) -> Result<ResponseState> {
    // Null means the daemon acted locally without seeing a server decision.
    let payload = json!({"allow": requested}).to_string();
    let prior: Option<(bool, Option<bool>)> = sqlx::query_as(
        "SELECT c.run_id=? AND (c.payload=? OR json_type(c.payload,'$.allow')='null'
                 OR (? AND (a.expires_at<=? OR r.stopping=1 OR r.phase<>'launched'))), c.allowed
         FROM command c JOIN approval a USING (workspace_id,id,run_id)
         JOIN run r ON r.workspace_id=c.workspace_id AND r.id=c.run_id
         WHERE c.workspace_id=? AND c.id=? AND c.kind='respond'",
    )
    .bind(run_id.to_string())
    .bind(&payload)
    .bind(requested == Some(false))
    .bind(now_ms())
    .bind(workspace)
    .bind(approval_id.to_string())
    .fetch_optional(&mut *db)
    .await?;
    if let Some((same, actual)) = prior {
        require(same)?;
        return Ok(actual.map_or(ResponseState::Pending, ResponseState::Responded));
    }
    let (native_id, expires_at, stopping): (String, i64, bool) = sqlx::query_as(
        "SELECT a.native_id,a.expires_at,r.stopping FROM approval a
         JOIN run r ON r.workspace_id=a.workspace_id AND r.id=a.run_id
         WHERE a.workspace_id=? AND a.run_id=? AND a.id=? AND a.responded=0 AND a.withdrawn_seq IS NULL AND r.phase='launched'",
    )
    .bind(workspace)
    .bind(run_id.to_string())
    .bind(approval_id.to_string())
    .fetch_optional(&mut *db)
    .await?
    .ok_or(Error::JournalConflict)?;
    sqlx::query(
        "INSERT INTO command (workspace_id,id,run_id,kind,payload) VALUES (?,?,?,'respond',?)",
    )
    .bind(workspace)
    .bind(approval_id.to_string())
    .bind(run_id.to_string())
    .bind(payload)
    .execute(db)
    .await?;
    Ok(ResponseState::Send(Response {
        workspace: workspace.to_owned(),
        run_id,
        approval_id,
        native_id,
        expires_at,
        eligible: requested == Some(true) && !stopping && now_ms() < expires_at,
        submitted: None,
    }))
}

/// An actual denial can downgrade an allow, never the reverse.
pub async fn responded(store: &Store, response: &Response, allowed: bool) -> Result<()> {
    // Preserve the actual result even if a Stop arrived after submission.
    require(response.submitted.is_some_and(|grant| !allowed || grant))?;
    let (mut tx, workspace) = write(store).await?;
    require(workspace == response.workspace)?;
    let updated = sqlx::query(
        "UPDATE approval SET responded=1,allowed=?
         WHERE workspace_id=? AND run_id=? AND id=? AND native_id=? AND expires_at=?
           AND withdrawn_seq IS NULL AND (responded=0 OR allowed=?)",
    )
    .bind(allowed)
    .bind(&workspace)
    .bind(response.run_id.to_string())
    .bind(response.approval_id.to_string())
    .bind(&response.native_id)
    .bind(response.expires_at)
    .bind(allowed)
    .execute(&mut *tx)
    .await?;
    require(updated.rows_affected() == 1)?;
    let updated = sqlx::query(
        "UPDATE command SET completed=1,allowed=?
         WHERE workspace_id=? AND run_id=? AND id=? AND kind='respond'",
    )
    .bind(allowed)
    .bind(workspace)
    .bind(response.run_id.to_string())
    .bind(response.approval_id.to_string())
    .execute(&mut *tx)
    .await?;
    require(updated.rows_affected() == 1)?;
    tx.commit().await?;
    Ok(())
}
