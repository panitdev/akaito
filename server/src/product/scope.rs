//! One authenticated transaction per call. Product operations use this same
//! transaction for all effects. Dropping the scope rolls those effects back.

use std::time::{SystemTime, UNIX_EPOCH};

use pyratite::IdentityId;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{Row, Sqlite, SqlitePool, Transaction};
use uuid::Uuid;

use super::{ErrorCode, HumanAction, Receipt, Tool, views::ActorKind};
use crate::daemon::{self, Connection};

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub(crate) fn credential_hash(secret: &[u8; 32]) -> [u8; 32] {
    Sha256::digest(secret).into()
}

/// A link supplies the authenticated machine. Only the local executor can
/// issue a machine-free credential. Neither comes from tool arguments.
pub struct RunCredential {
    workspace_id: Uuid,
    daemon_id: Option<Uuid>,
    pub(super) boot: i64,
    connection_id: Option<Uuid>,
    run_id: Uuid,
    hash: [u8; 32],
}

impl RunCredential {
    pub(super) fn builtin(workspace_id: Uuid, run_id: Uuid, secret: [u8; 32], boot: i64) -> Self {
        Self {
            workspace_id,
            run_id,
            hash: credential_hash(&secret),
            daemon_id: None,
            connection_id: None,
            boot,
        }
    }
    pub(super) fn is_builtin(&self) -> bool {
        self.daemon_id.is_none()
    }

    pub fn on_link(connection: Connection, run_id: Uuid, secret: [u8; 32]) -> Self {
        Self {
            workspace_id: connection.workspace_id,
            daemon_id: Some(connection.daemon_id),
            boot: 0,
            connection_id: Some(connection.connection_id),
            run_id,
            hash: credential_hash(&secret),
        }
    }

    /// Only valid for unpaired M1 fixtures.
    pub fn new(workspace_id: Uuid, daemon_id: Uuid, run_id: Uuid, secret: [u8; 32]) -> Self {
        Self {
            workspace_id,
            daemon_id: Some(daemon_id),
            boot: 0,
            connection_id: None,
            run_id,
            hash: credential_hash(&secret),
        }
    }
}

pub enum Authorized {
    Execute(Scope),
    Replay(Receipt),
}

pub struct Scope {
    pub(super) tx: Transaction<'static, Sqlite>,
    pub(super) workspace_id: String,
    pub(super) actor_id: String,
    pub(super) kind: ActorKind,
    pub(super) initiated_by: String,
    // Caller scope. For humans all three IDs are absent.
    pub(super) department_id: Option<String>,
    pub(super) issue_id: Option<String>,
    pub(super) run_id: Option<String>,
    // For CreateIssue use this checked origin and the caller's department
    // (the action's department for a human). Never take an agent-supplied origin.
    pub(super) origin_message_id: Option<String>,
    pub(super) now: i64,
    request: Option<(Uuid, [u8; 32])>,
}

impl Scope {
    /// Only call with the identity from the verified Pyratite session.
    pub async fn owner_read(
        pool: &SqlitePool,
        identity: IdentityId,
        workspace_id: Uuid,
    ) -> Result<Self, ErrorCode> {
        Self::owner(pool.begin().await?, identity, workspace_id).await
    }

    async fn owner(
        mut tx: Transaction<'static, Sqlite>,
        identity: IdentityId,
        workspace_id: Uuid,
    ) -> Result<Self, ErrorCode> {
        let actor_id = daemon::owner(&mut tx, identity, workspace_id)
            .await?
            .to_string();
        Ok(Self {
            tx,
            workspace_id: workspace_id.to_string(),
            initiated_by: actor_id.clone(),
            actor_id,
            kind: ActorKind::Human,
            department_id: None,
            issue_id: None,
            run_id: None,
            origin_message_id: None,
            now: now_ms(),
            request: None,
        })
    }

    /// The write lock covers authorization, replay checks and all effects.
    pub async fn human(
        pool: &SqlitePool,
        identity: IdentityId,
        workspace_id: Uuid,
        key: Uuid,
        action: &HumanAction,
    ) -> Result<Authorized, ErrorCode> {
        let tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut scope = Self::owner(tx, identity, workspace_id).await?;
        match action {
            HumanAction::CreateDepartment { settings }
            | HumanAction::SaveDepartment { settings, .. }
            | HumanAction::UpdateDepartment { settings, .. } => {
                let revoked: bool = sqlx::query_scalar(
                    "SELECT d.revoked_at IS NOT NULL FROM repository r
                     JOIN daemon d ON d.workspace_id = r.workspace_id AND d.id = r.daemon_id
                     WHERE r.workspace_id = ? AND r.id = ?",
                )
                .bind(&scope.workspace_id)
                .bind(settings.repository_id.to_string())
                .fetch_one(&mut *scope.tx)
                .await?;
                if let HumanAction::UpdateDepartment { department_id, .. }
                | HumanAction::SaveDepartment { department_id, .. } = action
                {
                    scope.department(*department_id).await?;
                }
                // A lost response may still be retrieved after revocation,
                // but a new request cannot assign this repository.
                if revoked {
                    return match scope.receipt(key, action).await? {
                        replay @ Authorized::Replay(_) => Ok(replay),
                        Authorized::Execute(_) => Err(ErrorCode::NotFound),
                    };
                }
            }
            HumanAction::CancelWakeup { department_id, .. }
            | HumanAction::Chat { department_id, .. } => scope.department(*department_id).await?,
            HumanAction::CreateIssue {
                department_id,
                origin_message_id,
                ..
            } => {
                scope.department(*department_id).await?;
                scope.origin_message_id = origin_message_id.map(|id| id.to_string());
                scope.check_origin(&department_id.to_string()).await?;
            }
            HumanAction::AddRelation {
                issue_id,
                related_id,
            }
            | HumanAction::RemoveRelation {
                issue_id,
                related_id,
            } => {
                scope.issue(*issue_id).await?;
                scope.issue(*related_id).await?;
                if issue_id == related_id {
                    return Err(ErrorCode::InvalidInput);
                }
            }
            HumanAction::Comment { issue_id, .. }
            | HumanAction::SetPriority { issue_id, .. }
            | HumanAction::AddLabel { issue_id, .. }
            | HumanAction::RemoveLabel { issue_id, .. }
            | HumanAction::UpdateIssue { issue_id, .. }
            | HumanAction::ThreadComment { issue_id, .. }
            | HumanAction::StartIssue { issue_id, .. }
            | HumanAction::StartFresh { issue_id, .. }
            | HumanAction::MarkDone { issue_id, .. }
            | HumanAction::SetStatus { issue_id, .. } => scope.issue(*issue_id).await?,
            HumanAction::StopRun { target_run_id } => scope.target_run(*target_run_id).await?,
        }

        // A committed retry returns its original receipt even if the first
        // write itself changed the target. New writes check the reviewed
        // state under the same writer lock that protects the mutation.
        let mut authorized = scope.receipt(key, action).await?;
        let Authorized::Execute(scope) = &mut authorized else {
            return Ok(authorized);
        };
        let current: bool = match action {
            HumanAction::StartFresh { issue_id, expected_worker_id } => sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM actor WHERE workspace_id = ? AND issue_id = ?
                    AND kind = 'worker' AND retired_at IS NULL AND id = ?)",
            )
            .bind(&scope.workspace_id)
            .bind(issue_id.to_string())
            .bind(expected_worker_id.to_string())
            .fetch_one(&mut *scope.tx)
            .await?,
            HumanAction::MarkDone { issue_id, reviewed_run_id } => sqlx::query_scalar(
                "SELECT i.status = 'in_review' AND r.id IS ?3
                    AND (r.id IS NULL OR r.status IN ('succeeded','failed','interrupted','canceled'))
                 FROM issue i LEFT JOIN run r ON r.workspace_id = i.workspace_id AND r.issue_id = i.id
                 WHERE i.workspace_id = ?1 AND i.id = ?2 ORDER BY r.seq DESC LIMIT 1",
            )
            .bind(&scope.workspace_id)
            .bind(issue_id.to_string())
            .bind(reviewed_run_id.map(|id|id.to_string()))
            .fetch_one(&mut *scope.tx)
            .await?,
            HumanAction::SaveDepartment { department_id, expected_settings: old, .. } => sqlx::query_scalar(
                "SELECT d.name = ?3 AND (CASE WHEN a.name_overridden THEN a.name END) IS ?4
                    AND d.repository_id = ?5 AND d.runtime = ?6 AND d.run_limit = ?7 AND (?8 OR d.coordinator_config IS ?9)
                 FROM department d JOIN actor a ON a.workspace_id = d.workspace_id AND a.id = d.coordinator_id
                 WHERE d.workspace_id = ?1 AND d.id = ?2",
            )
            .bind(&scope.workspace_id)
            .bind(department_id.to_string())
            .bind(&old.name)
            .bind(&old.coordinator_name)
            .bind(old.repository_id.to_string())
            .bind(old.runtime)
            .bind(old.run_limit.get())
            .bind(old.coordinator.is_none())
            .bind(old.coordinator.as_ref().and_then(Option::as_ref).map(|v|serde_json::json!(v).to_string()))
            .fetch_one(&mut *scope.tx)
            .await?,
            _ => true,
        };
        if !current {
            return Err(ErrorCode::IdempotencyConflict);
        }
        Ok(authorized)
    }

    pub async fn agent(
        pool: &SqlitePool,
        credential: &RunCredential,
        key: Uuid,
        tool: &Tool,
    ) -> Result<Authorized, ErrorCode> {
        let read = matches!(tool, Tool::ListIssues { .. } | Tool::ReadIssue { .. });
        let mut tx = if read {
            pool.begin().await?
        } else {
            pool.begin_with("BEGIN IMMEDIATE").await?
        };
        if let Some(daemon_id) = credential.daemon_id {
            if let Some(connection_id) = credential.connection_id {
                Connection {
                    workspace_id: credential.workspace_id,
                    daemon_id,
                    connection_id,
                }
                .check(&mut tx)
                .await?;
            } else if !daemon::is_unpaired(&mut tx, credential.workspace_id, daemon_id).await? {
                return Err(ErrorCode::Unauthorized);
            }
        }
        let workspace_id = credential.workspace_id.to_string();
        let run_id = credential.run_id.to_string();
        let row = sqlx::query(
            "SELECT a.kind, a.id, a.department_id, a.issue_id, r.initiated_by, r.origin_message_id
             FROM run r JOIN actor a ON a.workspace_id = r.workspace_id AND a.id = r.actor_id
             WHERE r.workspace_id = ? AND r.daemon_id IS ? AND r.id = ? AND r.credential_hash = ?
               AND r.status = 'running' AND r.ended_at IS NULL AND a.retired_at IS NULL",
        )
        .bind(&workspace_id)
        .bind(credential.daemon_id.map(|d| d.to_string()))
        .bind(&run_id)
        .bind(credential.hash.as_slice())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ErrorCode::Unauthorized)?;

        let department_id: String = row.try_get("department_id")?;
        let mut scope = Self {
            tx,
            workspace_id,
            actor_id: row.try_get("id")?,
            kind: row.try_get("kind")?,
            initiated_by: row.try_get("initiated_by")?,
            department_id: Some(department_id.clone()),
            issue_id: row.try_get("issue_id")?,
            run_id: Some(run_id),
            origin_message_id: row.try_get("origin_message_id")?,
            now: now_ms(),
            request: None,
        };
        use ActorKind::{Coordinator, Worker};
        match (scope.kind, tool) {
            (Coordinator, Tool::NotifyWhenOnline { issue_id, .. }) if credential.is_builtin() => {
                if let Some(id) = issue_id {
                    scope.issue(*id).await?;
                }
            }
            (Worker, Tool::AskCoordinator { .. }) => {}
            (Coordinator, Tool::ListIssues { before }) => {
                if let Some(issue_id) = before {
                    scope.issue(*issue_id).await?;
                }
            }
            (Coordinator, Tool::CreateIssue { .. }) => scope.check_origin(&department_id).await?,
            (Coordinator, Tool::StopRun { target_run_id }) => {
                scope.target_run(*target_run_id).await?
            }
            (
                Coordinator,
                Tool::StartIssue { issue_id }
                | Tool::MessageWorker { issue_id, .. }
                | Tool::SetStatus { issue_id, .. },
            )
            | (Worker, Tool::RequestReview { issue_id })
            | (
                Coordinator | Worker,
                Tool::ReadIssue { issue_id, .. } | Tool::Comment { issue_id, .. },
            ) => {
                scope.issue(*issue_id).await?;
            }
            _ => return Err(ErrorCode::Forbidden),
        }
        if read {
            return Ok(Authorized::Execute(scope));
        }
        let mut result = scope.receipt(key, tool).await?;
        // Count only new attempts. The fifth creation must remain replayable.
        if let (Tool::CreateIssue { .. }, Authorized::Execute(scope)) = (tool, &mut result) {
            let limit_reached: bool = sqlx::query_scalar(
                "SELECT count(*) >= 5 FROM issue WHERE workspace_id = ? AND run_id = ?",
            )
            .bind(&scope.workspace_id)
            .bind(&scope.run_id)
            .fetch_one(&mut *scope.tx)
            .await?;
            if limit_reached {
                return Err(ErrorCode::IssueLimitReached);
            }
        }
        Ok(result)
    }

    pub(super) async fn department(&mut self, department_id: Uuid) -> Result<(), ErrorCode> {
        sqlx::query("SELECT 1 FROM department WHERE workspace_id = ? AND id = ?")
            .bind(&self.workspace_id)
            .bind(department_id.to_string())
            .fetch_one(&mut *self.tx)
            .await?;
        Ok(())
    }

    async fn check_origin(&mut self, department_id: &str) -> Result<(), ErrorCode> {
        if let Some(id) = &self.origin_message_id {
            sqlx::query(
                "SELECT 1 FROM message m JOIN conversation c
                   ON c.workspace_id = m.workspace_id AND c.id = m.conversation_id
                 WHERE m.workspace_id = ? AND m.id = ? AND c.department_id = ?",
            )
            .bind(&self.workspace_id)
            .bind(id)
            .bind(department_id)
            .fetch_one(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    async fn issue(&mut self, issue_id: Uuid) -> Result<(), ErrorCode> {
        let issue_id = issue_id.to_string();
        let department_id: String =
            sqlx::query_scalar("SELECT department_id FROM issue WHERE workspace_id = ? AND id = ?")
                .bind(&self.workspace_id)
                .bind(&issue_id)
                .fetch_one(&mut *self.tx)
                .await?;
        self.check_target(&department_id, Some(&issue_id))
    }

    async fn target_run(&mut self, target_run_id: Uuid) -> Result<(), ErrorCode> {
        let department_id: String =
            sqlx::query_scalar("SELECT department_id FROM run WHERE workspace_id = ? AND id = ?")
                .bind(&self.workspace_id)
                .bind(target_run_id.to_string())
                .fetch_one(&mut *self.tx)
                .await?;
        self.check_target(&department_id, None)
    }

    fn check_target(&self, department_id: &str, issue_id: Option<&str>) -> Result<(), ErrorCode> {
        if self
            .department_id
            .as_deref()
            .is_some_and(|id| id != department_id)
            || self
                .issue_id
                .as_deref()
                .is_some_and(|id| Some(id) != issue_id)
        {
            return Err(ErrorCode::NotFound);
        }
        Ok(())
    }

    async fn receipt(
        mut self,
        key: Uuid,
        payload: &impl Serialize,
    ) -> Result<Authorized, ErrorCode> {
        let json = serde_json::to_vec(payload).map_err(|_| ErrorCode::Internal)?;
        let hash: [u8; 32] = Sha256::digest(json).into();
        let saved: Option<(Vec<u8>, String)> = sqlx::query_as(
            "SELECT payload_hash, response FROM action_receipt
             WHERE workspace_id = ? AND actor_id = ?
               AND coalesce(caller_run_id, '') = coalesce(?, '') AND request_id = ?",
        )
        .bind(&self.workspace_id)
        .bind(&self.actor_id)
        .bind(&self.run_id)
        .bind(key.to_string())
        .fetch_optional(&mut *self.tx)
        .await?;
        if let Some((stored_hash, response)) = saved {
            if stored_hash != hash {
                return Err(ErrorCode::IdempotencyConflict);
            }
            let receipt = serde_json::from_str(&response).map_err(|_| ErrorCode::Internal)?;
            return Ok(Authorized::Replay(receipt));
        }
        self.request = Some((key, hash));
        Ok(Authorized::Execute(self))
    }

    pub async fn activity(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
        action: &str,
        before: Option<&str>,
        after: Option<&str>,
    ) -> Result<(), ErrorCode> {
        if self.request.is_none() {
            return Err(ErrorCode::Forbidden);
        }
        self.check_target(department_id, issue_id)?;
        self.record_activity(department_id, issue_id, action, before, after)
            .await
    }

    pub(super) async fn run_queued(
        &mut self,
        department: &str,
        issue: Option<&str>,
        run: &str,
    ) -> Result<(), ErrorCode> {
        // Only a question can attribute a home start to its worker.
        // Keep the ordinary activity and read scopes issue-local.
        if self.kind == ActorKind::Worker && issue.is_none() {
            if self.request.is_none() || self.department_id.as_deref() != Some(department) {
                return Err(ErrorCode::Forbidden);
            }
            self.record_activity(department, None, "run_queued", None, Some(run))
                .await
        } else {
            self.activity(department, issue, "run_queued", None, Some(run))
                .await
        }
    }

    async fn record_activity(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
        action: &str,
        before: Option<&str>,
        after: Option<&str>,
    ) -> Result<(), ErrorCode> {
        sqlx::query(
            "INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id, run_id,
                initiated_by, action, before, after, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(Uuid::new_v4().to_string())
        .bind(department_id)
        .bind(issue_id)
        .bind(&self.actor_id)
        .bind(&self.run_id)
        .bind(&self.initiated_by)
        .bind(action)
        .bind(before)
        .bind(after)
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn commit(mut self, receipt: Receipt) -> Result<Receipt, ErrorCode> {
        let (key, hash) = self.request.ok_or(ErrorCode::Forbidden)?;
        self.check_target(&receipt.department_id, receipt.issue_id.as_deref())?;
        let response = serde_json::to_string(&receipt).map_err(|_| ErrorCode::Internal)?;
        sqlx::query(
            "INSERT INTO action_receipt (workspace_id, actor_id, caller_run_id, request_id,
                 payload_hash, response, run_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(&self.actor_id)
        .bind(&self.run_id)
        .bind(key.to_string())
        .bind(hash.as_slice())
        .bind(response)
        .bind(&receipt.run_id)
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        self.tx.commit().await?;
        Ok(receipt)
    }
}
