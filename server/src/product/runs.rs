use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::{ErrorCode, Receipt, scope::Scope, views::ActorKind};

pub(super) mod lifecycle;
pub use lifecycle::{
    ReservedStart, finish_run, mark_running, mark_running_in, reserve_start, reserve_start_in,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Starting,
    Running,
    WaitingApproval,
    Canceling,
    Succeeded,
    Failed,
    Canceled,
    Interrupted,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Delivery {
    None,
    Prompt,
    Queued,
    Steer,
    Delivered,
    Included,
    Missed,
}

impl Scope {
    /// Look up the conversation itself, not the department's current session.
    /// Changing the repository or runtime must not hide an outstanding attempt.
    pub async fn active_run(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
    ) -> Result<Option<(String, RunStatus)>, ErrorCode> {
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
        self.find_active_run(department_id, issue_id).await
    }

    async fn find_active_run(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
    ) -> Result<Option<(String, RunStatus)>, ErrorCode> {
        Ok(sqlx::query_as(
            "SELECT id, status FROM run
             WHERE workspace_id = ? AND department_id = ? AND issue_id IS ?
               AND status IN ('queued','starting','running','waiting_approval','canceling','unknown')
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(&self.workspace_id)
        .bind(department_id)
        .bind(issue_id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// The caller assigns the worker before queueing and commits the receipt
    /// alongside the start command. On any error drop the whole scope.
    pub async fn queue_run(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
        origin_message_id: Option<&str>,
    ) -> Result<String, ErrorCode> {
        match self.kind {
            ActorKind::Human => {}
            ActorKind::Coordinator if issue_id.is_some() => {}
            _ => return Err(ErrorCode::Forbidden),
        }
        match self.active_run(department_id, issue_id).await? {
            Some((_, RunStatus::Unknown)) => return Err(ErrorCode::RunUnknown),
            Some((id, _)) => return Ok(id),
            None => {}
        }
        // A proven interruption frees the checkout, but only a new human
        // action may authorize a retry. Never requeue the interrupted run.
        if self.kind == ActorKind::Coordinator {
            let last: Option<RunStatus> = sqlx::query_scalar(
                "SELECT status FROM run WHERE workspace_id = ? AND department_id = ?
                 AND issue_id = ? ORDER BY seq DESC LIMIT 1",
            )
            .bind(&self.workspace_id)
            .bind(department_id)
            .bind(issue_id)
            .fetch_optional(&mut *self.tx)
            .await?;
            if last == Some(RunStatus::Interrupted) {
                return Err(ErrorCode::Forbidden);
            }
        }

        self.queue_idle(department_id, issue_id, origin_message_id)
            .await
    }

    // Workers have no general access to home runs. This path takes only
    // the question just posted to the worker's own issue.
    pub(super) async fn question_target(
        &mut self,
        message: &str,
    ) -> Result<(String, Option<Delivery>), ErrorCode> {
        if self.kind != ActorKind::Worker {
            return Err(ErrorCode::Forbidden);
        }
        let department = self.department_id.clone().ok_or(ErrorCode::Forbidden)?;
        match self.find_active_run(&department, None).await? {
            Some((id, RunStatus::Unknown | RunStatus::Canceling)) => Ok((id, None)),
            Some((id, _)) => Ok((id, Some(Delivery::Queued))),
            None => Ok((
                self.queue_idle(&department, None, Some(message)).await?,
                Some(Delivery::Prompt),
            )),
        }
    }

    async fn queue_idle(
        &mut self,
        department_id: &str,
        issue_id: Option<&str>,
        origin_message_id: Option<&str>,
    ) -> Result<String, ErrorCode> {
        if issue_id.is_none()
            && let Some(id) = super::builtin::queue(
                &mut self.tx,
                &self.workspace_id,
                department_id,
                &self.initiated_by,
                origin_message_id,
                self.now,
            )
            .await?
        {
            self.run_queued(department_id, None, &id).await?;
            return Ok(id);
        }

        let target = sqlx::query(
            "SELECT a.id AS actor_id, c.id AS conversation_id, d.runtime,
                    repo.id AS repository_id, repo.daemon_id, t.id AS worktree_id,
                    s.id AS session_id
             FROM department d
             JOIN conversation c ON c.workspace_id = d.workspace_id AND c.department_id = d.id
                                 AND c.issue_id IS ?3
             JOIN actor a ON a.workspace_id = d.workspace_id AND a.department_id = d.id
                          AND a.issue_id IS ?3 AND a.retired_at IS NULL
             LEFT JOIN worktree t ON t.workspace_id = d.workspace_id AND t.issue_id = c.issue_id
             JOIN repository repo ON repo.workspace_id = d.workspace_id
                                 AND repo.id = coalesce(t.repository_id, d.repository_id)
             JOIN daemon machine ON machine.workspace_id = repo.workspace_id
                                AND machine.id = repo.daemon_id AND machine.revoked_at IS NULL
             LEFT JOIN runtime_session s ON s.workspace_id = d.workspace_id
                 AND s.conversation_id = c.id AND s.actor_id = a.id
                 AND s.repository_id = repo.id AND s.runtime = d.runtime
             WHERE d.workspace_id = ?1 AND d.id = ?2
               AND (?4 IS NULL OR EXISTS (
                   SELECT 1 FROM message m JOIN conversation origin
                     ON origin.workspace_id = m.workspace_id AND origin.id = m.conversation_id
                   WHERE m.workspace_id = d.workspace_id AND m.id = ?4
                     AND origin.department_id = d.id))",
        )
        .bind(&self.workspace_id)
        .bind(department_id)
        .bind(issue_id)
        .bind(origin_message_id)
        .fetch_one(&mut *self.tx)
        .await?;
        let actor_id: &str = target.try_get("actor_id")?;
        let repository_id: &str = target.try_get("repository_id")?;
        let daemon_id: &str = target.try_get("daemon_id")?;
        let mut worktree_id: Option<String> = target.try_get("worktree_id")?;
        if let Some(issue_id) = issue_id
            && worktree_id.is_none()
        {
            let id = Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO worktree (workspace_id, id, issue_id, repository_id)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(&self.workspace_id)
            .bind(&id)
            .bind(issue_id)
            .bind(repository_id)
            .execute(&mut *self.tx)
            .await?;
            worktree_id = Some(id);
        }

        let session_id = if let Some(id) = target.try_get::<Option<String>, _>("session_id")? {
            id
        } else {
            let id = Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO runtime_session (workspace_id, id, department_id, issue_id, actor_id,
                     conversation_id, repository_id, daemon_id, runtime)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&self.workspace_id)
            .bind(&id)
            .bind(department_id)
            .bind(issue_id)
            .bind(actor_id)
            .bind(target.try_get::<&str, _>("conversation_id")?)
            .bind(repository_id)
            .bind(daemon_id)
            .bind(target.try_get::<&str, _>("runtime")?)
            .execute(&mut *self.tx)
            .await?;
            id
        };

        let run_id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id, session_id,
                 daemon_id, repository_id, worktree_id, initiated_by, parent_run_id,
                 origin_message_id, status, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'queued', ?)",
        )
        .bind(&self.workspace_id)
        .bind(&run_id)
        .bind(department_id)
        .bind(issue_id)
        .bind(actor_id)
        .bind(&session_id)
        .bind(daemon_id)
        .bind(repository_id)
        .bind(worktree_id)
        .bind(&self.initiated_by)
        // Home runs have no coordinator parent. The question's
        // agent_call carries the worker run that initiated the start.
        .bind(issue_id.and(self.run_id.as_deref()))
        .bind(origin_message_id)
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        self.command(&run_id, daemon_id, "start").await?;
        self.run_queued(department_id, issue_id, &run_id).await?;
        Ok(run_id)
    }

    pub async fn stop_run(&mut self, target_run_id: Uuid) -> Result<Receipt, ErrorCode> {
        if !matches!(self.kind, ActorKind::Human | ActorKind::Coordinator) {
            return Err(ErrorCode::Forbidden);
        }
        let id = target_run_id.to_string();
        let (department_id, issue_id, daemon_id, status): (
            String,
            Option<String>,
            Option<String>,
            RunStatus,
        ) = sqlx::query_as(
            "SELECT department_id, issue_id, daemon_id, status FROM run
                 WHERE workspace_id = ?1 AND id = ?2 AND (?3 IS NULL OR department_id = ?3)",
        )
        .bind(&self.workspace_id)
        .bind(&id)
        .bind(&self.department_id)
        .fetch_one(&mut *self.tx)
        .await?;
        match status {
            RunStatus::Unknown => return Err(ErrorCode::RunUnknown),
            RunStatus::Queued
            | RunStatus::Starting
            | RunStatus::Running
            | RunStatus::WaitingApproval => {
                sqlx::query(
                    "UPDATE run SET status = 'canceling' WHERE workspace_id = ? AND id = ?",
                )
                .bind(&self.workspace_id)
                .bind(&id)
                .execute(&mut *self.tx)
                .await?;
                lifecycle::close_pending(&mut self.tx, &self.workspace_id, &id, self.now).await?;
                if let Some(machine) = daemon_id {
                    self.command(&id, &machine, "stop").await?;
                }
                self.activity(
                    &department_id,
                    issue_id.as_deref(),
                    "run_stopping",
                    None,
                    Some(&id),
                )
                .await?;
            }
            // A second request cannot change a pending stop or a final result.
            _ => {}
        }
        Ok(Receipt {
            department_id,
            issue_id,
            message_id: None,
            run_id: Some(id),
            delivery: None,
        })
    }

    async fn command(
        &mut self,
        run_id: &str,
        daemon_id: &str,
        kind: &str,
    ) -> Result<(), ErrorCode> {
        sqlx::query(
            "INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(Uuid::new_v4().to_string())
        .bind(run_id)
        .bind(daemon_id)
        .bind(kind)
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}

// Consume a bound human or agent prompt in the TurnStarted transaction.
// An origin used only for attribution has no matching delivery.
pub(crate) async fn deliver_prompt(
    db: &mut SqliteConnection,
    workspace: &str,
    run: &str,
    conversation: &str,
    message: &str,
    now: i64,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE message SET delivery = 'delivered'
         WHERE workspace_id = ? AND conversation_id = ? AND delivery_run_id = ?
           AND id = ? AND delivery = 'prompt' AND kind = 'comment'
           AND run_id IS NULL AND actor_id = initiated_by",
    )
    .bind(workspace)
    .bind(conversation)
    .bind(run)
    .bind(message)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE agent_call SET state = 'delivered', finished_at = ?
         WHERE workspace_id = ? AND target_run_id = ? AND message_id = ?
           AND state = 'pending' AND mode = 'prompt'",
    )
    .bind(now)
    .bind(workspace)
    .bind(run)
    .bind(message)
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn next_prompt(
    db: &mut SqliteConnection,
    workspace: &str,
    run: &str,
    conversation: &str,
) -> Result<bool, ErrorCode> {
    // Accept the next success only after input_ack confirms delivery
    // of the previous prompt. Leave the cursor unchanged for retry.
    let next: Option<(String, bool, bool)> = sqlx::query_as(
        "SELECT id, is_call, delivery = 'prompt' AS outstanding FROM pending_run_input
             WHERE workspace_id = ?1 AND delivery_run_id = ?2 AND conversation_id = ?3
               AND NOT EXISTS (
                   SELECT 1 FROM approval WHERE workspace_id = ?1 AND run_id = ?2
                     AND responded_at IS NULL AND withdrawn_at IS NULL
               )
             ORDER BY outstanding DESC, seq LIMIT 1",
    )
    .bind(workspace)
    .bind(run)
    .bind(conversation)
    .fetch_optional(&mut *db)
    .await?;
    let Some((message, is_call, outstanding)) = next else {
        return Ok(false);
    };
    if outstanding {
        return Err(ErrorCode::InvalidInput);
    }
    set_input_mode(db, workspace, run, &message, is_call, Delivery::Prompt).await?;
    Ok(true)
}

pub(crate) async fn set_input_mode(
    db: &mut SqliteConnection,
    workspace: &str,
    run: &str,
    message: &str,
    is_call: bool,
    mode: Delivery,
) -> Result<(), ErrorCode> {
    let sql = if is_call {
        "UPDATE agent_call SET mode = ?
         WHERE workspace_id = ? AND target_run_id = ? AND message_id = ? AND state = 'pending'
         RETURNING 1"
    } else {
        "UPDATE message SET delivery = ?
         WHERE workspace_id = ? AND delivery_run_id = ? AND id = ? RETURNING 1"
    };
    sqlx::query(sql)
        .bind(mode)
        .bind(workspace)
        .bind(run)
        .bind(message)
        .fetch_one(db)
        .await?;
    Ok(())
}
