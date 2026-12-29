use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ErrorCode, Receipt,
    runs::{Delivery, RunStatus},
    scope::Scope,
    views::ActorKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum IssueStatus {
    Open,
    InProgress,
    InReview,
    Done,
    Canceled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum MessageStream {
    Comments,
    Log,
}

#[derive(sqlx::FromRow)]
struct Issue {
    id: String,
    department_id: String,
    conversation_id: String,
    status: String,
}

impl Issue {
    fn receipt(self, run_id: Option<String>) -> Receipt {
        Receipt {
            department_id: self.department_id,
            issue_id: Some(self.id),
            message_id: None,
            run_id,
            delivery: None,
        }
    }
}

impl Scope {
    /// The caller's run supplies the coordinator's department and origin.
    /// Scope::agent has checked the quota after checking for a replay.
    pub async fn create_issue(
        &mut self,
        department_id: Option<Uuid>,
        title: &str,
        body: &str,
    ) -> Result<Receipt, ErrorCode> {
        let department_id = match (self.kind, department_id) {
            (ActorKind::Human, Some(id)) => id.to_string(),
            (ActorKind::Coordinator, None) => {
                self.department_id.clone().ok_or(ErrorCode::Forbidden)?
            }
            _ => return Err(ErrorCode::Forbidden),
        };
        // The writer lock serializes allocation. The department number
        // index supplies the previous maximum and enforces uniqueness.
        let issue: Issue = sqlx::query_as(
            "INSERT INTO issue (workspace_id, id, department_id, number, title, body, opened_by,
                                run_id, initiated_by, conversation_id, origin_message_id, created_at, updated_at)
             SELECT d.workspace_id, ?3, d.id, (
                 SELECT coalesce(max(number), 0) + 1 FROM issue
                 WHERE workspace_id = d.workspace_id AND department_id = d.id
             ), ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11
             FROM department d WHERE d.workspace_id = ?1 AND d.id = ?2
               AND (?10 IS NULL OR EXISTS (
                   SELECT 1 FROM message m JOIN conversation c
                     ON c.workspace_id = m.workspace_id AND c.id = m.conversation_id
                   WHERE m.workspace_id = d.workspace_id AND m.id = ?10 AND c.department_id = d.id))
             RETURNING id, department_id, conversation_id, status",
        )
        .bind(&self.workspace_id)
        .bind(&department_id)
        .bind(Uuid::new_v4().to_string())
        .bind(title)
        .bind(body)
        .bind(&self.actor_id)
        .bind(&self.run_id)
        .bind(&self.initiated_by)
        .bind(Uuid::new_v4().to_string())
        .bind(&self.origin_message_id)
        .bind(self.now)
        .fetch_one(&mut *self.tx)
        .await?;
        sqlx::query(
            "INSERT INTO conversation (workspace_id, id, department_id, kind, issue_id)
             VALUES (?, ?, ?, 'issue', ?)",
        )
        .bind(&self.workspace_id)
        .bind(&issue.conversation_id)
        .bind(&department_id)
        .bind(&issue.id)
        .execute(&mut *self.tx)
        .await?;
        self.activity(
            &department_id,
            Some(&issue.id),
            "issue_opened",
            None,
            Some(title),
        )
        .await?;
        Ok(issue.receipt(None))
    }

    async fn issue_target(&mut self, id: Uuid) -> Result<Issue, ErrorCode> {
        Ok(sqlx::query_as(
            "SELECT id, department_id, conversation_id, status FROM issue
             WHERE workspace_id = ?1 AND id = ?2 AND (?3 IS NULL OR department_id = ?3)
               AND (?4 IS NULL OR id = ?4)",
        )
        .bind(&self.workspace_id)
        .bind(id.to_string())
        .bind(&self.department_id)
        .bind(&self.issue_id)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn chat(&mut self, department_id: Uuid, body: &str) -> Result<Receipt, ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        let department_id = department_id.to_string();
        let home: String =
            sqlx::query_scalar("SELECT home_id FROM department WHERE workspace_id = ? AND id = ?")
                .bind(&self.workspace_id)
                .bind(&department_id)
                .fetch_one(&mut *self.tx)
                .await?;
        self.post(&department_id, &home, None, body, None, false)
            .await
    }

    pub async fn comment(
        &mut self,
        issue_id: Uuid,
        body: &str,
        stream: Option<MessageStream>,
        thread_only: bool,
    ) -> Result<Receipt, ErrorCode> {
        let issue = self.issue_target(issue_id).await?;
        self.post(
            &issue.department_id,
            &issue.conversation_id,
            Some(&issue),
            body,
            stream,
            thread_only,
        )
        .await
    }

    async fn post(
        &mut self,
        department_id: &str,
        conversation_id: &str,
        issue: Option<&Issue>,
        body: &str,
        stream: Option<MessageStream>,
        thread_only: bool,
    ) -> Result<Receipt, ErrorCode> {
        let issue_id = issue.map(|i| i.id.as_str());
        let message_id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO message (workspace_id, id, conversation_id, actor_id, run_id, initiated_by,
                                  body, stream, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(&message_id)
        .bind(conversation_id)
        .bind(&self.actor_id)
        .bind(&self.run_id)
        .bind(&self.initiated_by)
        .bind(body)
        .bind(stream.unwrap_or(MessageStream::Log))
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        let mentioned = self
            .store_mentions(department_id, issue_id, &message_id, body)
            .await?;
        self.activity(
            department_id,
            issue_id,
            "message_posted",
            None,
            Some(&message_id),
        )
        .await?;

        // Legacy comments are stored in log, but only an explicit log post
        // addresses an idle worker without a mention.
        let start_idle = mentioned || stream == Some(MessageStream::Log);
        // A delivery target differs from the run that authored a comment.
        // Only human input can be a prompt or a queued follow-up.
        // Honor a thread-only post even if Stop finished or a new run began.
        let (delivery, run_id) = if self.kind == ActorKind::Human && !thread_only {
            match self.active_run(department_id, issue_id).await? {
                Some((id, RunStatus::Unknown)) => {
                    if issue.is_none() || start_idle {
                        self.check_run_machine(&id).await?;
                    }
                    (Delivery::None, None)
                }
                Some((_, RunStatus::Canceling)) => (Delivery::None, None),
                Some((id, _)) => (Delivery::Queued, Some(id)),
                None => match issue {
                    Some(_) if !start_idle => (Delivery::None, None),
                    Some(issue) => {
                        let id = self.start_attempt(issue, false, Some(&message_id)).await?;
                        (Delivery::Prompt, Some(id))
                    }
                    None => {
                        let id = self
                            .queue_run(department_id, None, Some(&message_id))
                            .await?;
                        (Delivery::Prompt, Some(id))
                    }
                },
            }
        } else {
            (Delivery::None, None)
        };
        if let Some(id) = &run_id {
            sqlx::query(
                "UPDATE message SET delivery = ?, delivery_run_id = ?
                 WHERE workspace_id = ? AND conversation_id = ? AND id = ?",
            )
            .bind(delivery)
            .bind(id)
            .bind(&self.workspace_id)
            .bind(conversation_id)
            .bind(&message_id)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(Receipt {
            department_id: department_id.to_owned(),
            issue_id: issue_id.map(str::to_owned),
            message_id: Some(message_id),
            run_id,
            delivery: Some(delivery),
        })
    }

    pub async fn start_issue(&mut self, issue_id: Uuid, fresh: bool) -> Result<Receipt, ErrorCode> {
        match self.kind {
            ActorKind::Human => {}
            ActorKind::Coordinator if !fresh => {}
            _ => return Err(ErrorCode::Forbidden),
        }
        let issue = self.issue_target(issue_id).await?;
        let run_id = match self
            .active_run(&issue.department_id, Some(&issue.id))
            .await?
        {
            Some((id, RunStatus::Unknown)) => {
                self.check_run_machine(&id).await?;
                return Err(ErrorCode::RunUnknown);
            }
            Some(_) if fresh => return Err(ErrorCode::RunActive),
            Some((id, _)) => id,
            None => {
                let origin = self.origin_message_id.clone();
                self.start_attempt(&issue, fresh, origin.as_deref()).await?
            }
        };
        Ok(issue.receipt(Some(run_id)))
    }

    // An unknown run still owns its session and checkout. Its machine
    // can differ from the department's current repository setting.
    async fn check_run_machine(&mut self, run_id: &str) -> Result<(), ErrorCode> {
        sqlx::query(
            "SELECT 1 FROM run r
             JOIN daemon d ON d.workspace_id = r.workspace_id AND d.id = r.daemon_id
             WHERE r.workspace_id = ? AND r.id = ? AND d.revoked_at IS NULL",
        )
        .bind(&self.workspace_id)
        .bind(run_id)
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(())
    }

    // Called only after proving inactivity in this same write transaction.
    // Button, coordinator, work log and human mention all start work here.
    async fn start_attempt(
        &mut self,
        issue: &Issue,
        fresh: bool,
        origin: Option<&str>,
    ) -> Result<String, ErrorCode> {
        self.worker_for_issue(&issue.department_id, &issue.id, fresh)
            .await?;
        let run_id = self
            .queue_run(&issue.department_id, Some(&issue.id), origin)
            .await?;
        self.change_status(issue, IssueStatus::InProgress).await?;
        Ok(run_id)
    }

    pub async fn set_status(
        &mut self,
        issue_id: Uuid,
        status: IssueStatus,
    ) -> Result<Receipt, ErrorCode> {
        if !matches!(self.kind, ActorKind::Human | ActorKind::Coordinator) {
            return Err(ErrorCode::Forbidden);
        }
        let issue = self.issue_target(issue_id).await?;
        self.change_status(&issue, status).await?;
        Ok(issue.receipt(None))
    }

    pub async fn request_review(&mut self, issue_id: Uuid) -> Result<Receipt, ErrorCode> {
        if self.kind != ActorKind::Worker {
            return Err(ErrorCode::Forbidden);
        }
        let issue = self.issue_target(issue_id).await?;
        if matches!(issue.status.as_str(), "done" | "canceled") {
            return Err(ErrorCode::Forbidden);
        }
        self.change_status(&issue, IssueStatus::InReview).await?;
        Ok(issue.receipt(None))
    }

    async fn change_status(&mut self, issue: &Issue, status: IssueStatus) -> Result<(), ErrorCode> {
        let changed: Option<String> = sqlx::query_scalar(
            "UPDATE issue SET status = ?1, updated_at = ?2
             WHERE workspace_id = ?3 AND department_id = ?4 AND id = ?5 AND status <> ?1
             RETURNING status",
        )
        .bind(status)
        .bind(self.now)
        .bind(&self.workspace_id)
        .bind(&issue.department_id)
        .bind(&issue.id)
        .fetch_optional(&mut *self.tx)
        .await?;
        if let Some(after) = changed {
            self.activity(
                &issue.department_id,
                Some(&issue.id),
                "status_changed",
                Some(&issue.status),
                Some(&after),
            )
            .await?;
        }
        Ok(())
    }
}
