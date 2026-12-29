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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Priority {
    None,
    Urgent,
    High,
    Medium,
    Low,
}

pub(crate) async fn issue_labels(
    db: &mut sqlx::SqliteConnection,
    workspace: &str,
    id: &str,
) -> Result<Vec<String>, ErrorCode> {
    Ok(sqlx::query_scalar(
        "SELECT l.name FROM issue_label i JOIN label l USING (workspace_id, name_key)
       WHERE i.workspace_id = ? AND i.issue_id = ? ORDER BY i.name_key",
    )
    .bind(workspace)
    .bind(id)
    .fetch_all(db)
    .await?)
}

pub(crate) async fn related_numbers(
    db: &mut sqlx::SqliteConnection,
    workspace: &str,
    id: &str,
) -> Result<Vec<i64>, ErrorCode> {
    Ok(sqlx::query_scalar(
        "SELECT i.number FROM related_issue r JOIN issue i
           ON i.workspace_id = r.workspace_id AND i.id = r.related_id
         WHERE r.workspace_id = ? AND r.issue_id = ? ORDER BY i.number",
    )
    .bind(workspace)
    .bind(id)
    .fetch_all(db)
    .await?)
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

    async fn editable_issue(&mut self, id: Uuid) -> Result<Issue, ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        self.issue_target(id).await
    }

    pub(super) async fn set_priority(
        &mut self,
        id: Uuid,
        priority: Priority,
    ) -> Result<Receipt, ErrorCode> {
        let issue = self.editable_issue(id).await?;
        let old: String =
            sqlx::query_scalar("SELECT priority FROM issue WHERE workspace_id = ? AND id = ?")
                .bind(&self.workspace_id)
                .bind(&issue.id)
                .fetch_one(&mut *self.tx)
                .await?;
        let changed: Option<String> = sqlx::query_scalar(
            "UPDATE issue SET priority = ?1, updated_at = ?2
            WHERE workspace_id = ?3 AND id = ?4 AND priority <> ?1 RETURNING priority",
        )
        .bind(priority)
        .bind(self.now)
        .bind(&self.workspace_id)
        .bind(&issue.id)
        .fetch_optional(&mut *self.tx)
        .await?;
        if let Some(next) = changed {
            self.activity(
                &issue.department_id,
                Some(&issue.id),
                "priority_changed",
                Some(&old),
                Some(&next),
            )
            .await?;
        }
        Ok(issue.receipt(None))
    }

    pub(super) async fn change_label(
        &mut self,
        id: Uuid,
        label: &str,
        add: bool,
    ) -> Result<Receipt, ErrorCode> {
        let issue = self.editable_issue(id).await?;
        let name = label.trim();
        if name.is_empty()
            || name.chars().count() > 40
            || name.contains(char::is_control)
            || name.contains(['\u{2028}', '\u{2029}'])
        {
            return Err(ErrorCode::InvalidInput);
        }
        let key = crate::workspace::name_key(name);
        if key.is_empty() {
            return Err(ErrorCode::InvalidInput);
        }
        // The same writer lock covers both counts, the spelling chosen by
        // the first user, and cleanup when the last issue drops the label.
        let (known, attached): (Option<String>, bool) = sqlx::query_as(
            "SELECT (SELECT name FROM label WHERE workspace_id = ?1 AND name_key = ?2),
                    EXISTS(SELECT 1 FROM issue_label
                           WHERE workspace_id = ?1 AND name_key = ?2 AND issue_id = ?3)",
        )
        .bind(&self.workspace_id)
        .bind(&key)
        .bind(&issue.id)
        .fetch_one(&mut *self.tx)
        .await?;
        if attached == add {
            return Ok(issue.receipt(None));
        }
        let display = known.as_deref().unwrap_or(name);
        if add {
            let (total, count): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM label WHERE workspace_id = ?1),
                        (SELECT count(*) FROM issue_label
                         WHERE workspace_id = ?1 AND issue_id = ?2)",
            )
            .bind(&self.workspace_id)
            .bind(&issue.id)
            .fetch_one(&mut *self.tx)
            .await?;
            if count >= 16 || (known.is_none() && total >= 256) {
                return Err(ErrorCode::LabelLimitReached);
            }
            if known.is_none() {
                sqlx::query("INSERT INTO label (workspace_id, name_key, name) VALUES (?, ?, ?)")
                    .bind(&self.workspace_id)
                    .bind(&key)
                    .bind(name)
                    .execute(&mut *self.tx)
                    .await?;
            }
            sqlx::query(
                "INSERT INTO issue_label (workspace_id, issue_id, name_key) VALUES (?, ?, ?)",
            )
            .bind(&self.workspace_id)
            .bind(&issue.id)
            .bind(&key)
            .execute(&mut *self.tx)
            .await?;
            self.activity(
                &issue.department_id,
                Some(&issue.id),
                "label_added",
                None,
                Some(display),
            )
            .await?;
        } else {
            sqlx::query(
                "DELETE FROM issue_label WHERE workspace_id = ? AND issue_id = ? AND name_key = ?",
            )
            .bind(&self.workspace_id)
            .bind(&issue.id)
            .bind(&key)
            .execute(&mut *self.tx)
            .await?;
            sqlx::query("DELETE FROM label WHERE workspace_id = ?1 AND name_key = ?2
                AND NOT EXISTS(SELECT 1 FROM issue_label WHERE workspace_id = ?1 AND name_key = ?2)")
                .bind(&self.workspace_id).bind(&key).execute(&mut *self.tx).await?;
            self.activity(
                &issue.department_id,
                Some(&issue.id),
                "label_removed",
                Some(display),
                None,
            )
            .await?;
        }
        self.touch_issue(&issue.id).await?;
        Ok(issue.receipt(None))
    }

    pub(super) async fn change_relation(
        &mut self,
        id: Uuid,
        related_id: Uuid,
        add: bool,
    ) -> Result<Receipt, ErrorCode> {
        let issue = self.editable_issue(id).await?;
        let other = self.editable_issue(related_id).await?;
        let mut pair = [&issue.id, &other.id];
        pair.sort();
        let sql = if add {
            "INSERT INTO issue_relation (workspace_id, first_id, second_id) VALUES (?, ?, ?)
             ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM issue_relation WHERE workspace_id = ? AND first_id = ? AND second_id = ?"
        };
        let changed = sqlx::query(sql)
            .bind(&self.workspace_id)
            .bind(pair[0])
            .bind(pair[1])
            .execute(&mut *self.tx)
            .await?;
        if changed.rows_affected() == 0 {
            return Ok(issue.receipt(None));
        }

        for (target, linked) in [(&issue, &other), (&other, &issue)] {
            if add {
                let count: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM related_issue WHERE workspace_id = ? AND issue_id = ?",
                )
                .bind(&self.workspace_id)
                .bind(&target.id)
                .fetch_one(&mut *self.tx)
                .await?;
                if count > super::views::PAGE_SIZE {
                    return Err(ErrorCode::RelationLimitReached);
                }
            }
            let summary: String = sqlx::query_scalar(
                "SELECT printf('#%d %s',number,title) FROM issue WHERE workspace_id = ? AND id = ?",
            )
            .bind(&self.workspace_id)
            .bind(&linked.id)
            .fetch_one(&mut *self.tx)
            .await?;
            self.touch_issue(&target.id).await?;
            self.activity(
                &target.department_id,
                Some(&target.id),
                if add {
                    "relation_added"
                } else {
                    "relation_removed"
                },
                (!add).then_some(summary.as_str()),
                add.then_some(summary.as_str()),
            )
            .await?;
        }
        Ok(issue.receipt(None))
    }

    async fn touch_issue(&mut self, id: &str) -> Result<(), ErrorCode> {
        sqlx::query("UPDATE issue SET updated_at = ? WHERE workspace_id = ? AND id = ?")
            .bind(self.now)
            .bind(&self.workspace_id)
            .bind(id)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub(super) async fn update_issue(
        &mut self,
        id: Uuid,
        title: Option<&str>,
        body: Option<&str>,
    ) -> Result<Receipt, ErrorCode> {
        if title.is_none() && body.is_none() {
            return Err(ErrorCode::InvalidInput);
        }
        let issue = self.editable_issue(id).await?;
        let (old_title, old_body): (String, String) =
            sqlx::query_as("SELECT title, body FROM issue WHERE workspace_id = ? AND id = ?")
                .bind(&self.workspace_id)
                .bind(&issue.id)
                .fetch_one(&mut *self.tx)
                .await?;
        let title = title.unwrap_or(&old_title);
        let body = body.unwrap_or(&old_body);
        if title == old_title && body == old_body {
            return Ok(issue.receipt(None));
        }
        sqlx::query("UPDATE issue SET title = ?, body = ?, updated_at = ? WHERE workspace_id = ? AND id = ?")
            .bind(title).bind(body).bind(self.now).bind(&self.workspace_id).bind(&issue.id)
            .execute(&mut *self.tx).await?;
        if title != old_title {
            self.activity(
                &issue.department_id,
                Some(&issue.id),
                "title_changed",
                Some(&old_title),
                Some(title),
            )
            .await?;
        }
        if body != old_body {
            self.activity(
                &issue.department_id,
                Some(&issue.id),
                "body_changed",
                None,
                None,
            )
            .await?;
        }
        Ok(issue.receipt(None))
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

        let mut receipt = Receipt {
            department_id: department_id.to_owned(),
            issue_id: issue_id.map(str::to_owned),
            message_id: Some(message_id.clone()),
            run_id: None,
            delivery: Some(Delivery::None),
        };
        if self.kind != ActorKind::Human || thread_only {
            return Ok(receipt);
        }

        if stream == Some(MessageStream::Comments) || (issue.is_none() && mentioned) {
            // One current worker per issue. The department and coordinator
            // names both resolve to the home target (a null issue ID).
            let mut targets: Vec<Option<String>> = sqlx::query_scalar(
                "SELECT a.issue_id FROM message_mention n JOIN actor a
                   ON a.workspace_id = n.workspace_id AND a.id = n.actor_id
                 WHERE n.workspace_id = ? AND n.message_id = ? AND a.department_id = ?
                   AND a.retired_at IS NULL
                 GROUP BY a.id ORDER BY min(n.start)",
            )
            .bind(&self.workspace_id)
            .bind(&message_id)
            .bind(department_id)
            .fetch_all(&mut *self.tx)
            .await?;
            if targets.is_empty() {
                targets.push(None);
            }
            for (index, target) in targets.iter().enumerate() {
                let worker = match target {
                    Some(id) => Some(
                        self.issue_target(id.parse().map_err(|_| ErrorCode::Internal)?)
                            .await?,
                    ),
                    None => None,
                };
                let (run, mode) = self
                    .human_input(
                        department_id,
                        worker.as_ref(),
                        &message_id,
                        true,
                        targets.len() > 1,
                    )
                    .await?;
                let mut prefix = String::new();
                if let Some(source) = issue_id
                    && target.is_none()
                {
                    // Preserve the entire human body even at the wire limit.
                    let source = format!("issue_id: {source}\n");
                    if source.len() + body.chars().count() <= akaito_protocol::MAX_TEXT_CHARS {
                        prefix = source;
                    }
                }
                let input_id = (index > 0 && mode == Some(Delivery::Queued))
                    .then(|| Uuid::new_v4().to_string());
                self.record_call(
                    &receipt,
                    target.as_deref(),
                    run.as_deref(),
                    mode,
                    &prefix,
                    input_id,
                )
                .await?;
                // The legacy fields describe only this conversation's run.
                if target.as_deref() == issue_id && mode.is_some() {
                    receipt.run_id = run;
                    receipt.delivery = mode;
                }
            }
            return Ok(receipt);
        }

        // Plain chat, explicit work log and legacy comments keep their
        // original delivery binding. Only a mention starts idle legacy work.
        let start = issue.is_none() || mentioned || stream == Some(MessageStream::Log);
        let (run, mode) = self
            .human_input(department_id, issue, &message_id, start, false)
            .await?;
        if let Some(delivery) = mode {
            sqlx::query(
                "UPDATE message SET delivery = ?, delivery_run_id = ?
                 WHERE workspace_id = ? AND conversation_id = ? AND id = ?",
            )
            .bind(delivery)
            .bind(&run)
            .bind(&self.workspace_id)
            .bind(conversation_id)
            .bind(&message_id)
            .execute(&mut *self.tx)
            .await?;
            receipt.run_id = run;
            receipt.delivery = mode;
        }
        Ok(receipt)
    }

    async fn human_input(
        &mut self,
        department: &str,
        issue: Option<&Issue>,
        message: &str,
        start: bool,
        multiple: bool,
    ) -> Result<(Option<String>, Option<Delivery>), ErrorCode> {
        Ok(
            match self
                .active_run(department, issue.map(|i| i.id.as_str()))
                .await?
            {
                Some((id, RunStatus::Unknown)) => {
                    if start {
                        // A revoked machine cannot receive input. For a group
                        // message keep the missed call and deliver to the others.
                        self.check_run_machine(&id, multiple).await?;
                    }
                    (Some(id), None)
                }
                Some((id, RunStatus::Canceling)) => (Some(id), None),
                Some((id, _)) => (Some(id), Some(Delivery::Queued)),
                None if !start => (None, None),
                None => {
                    let id = match issue {
                        Some(issue) => self.start_attempt(issue, false, Some(message)).await?,
                        None => self.queue_run(department, None, Some(message)).await?,
                    };
                    (Some(id), Some(Delivery::Prompt))
                }
            },
        )
    }

    // Count admitted calls, including those later missed by the target.
    // Message sequence, unlike the wall clock, orders simultaneous writes.
    pub(super) async fn call_limit_reached(&mut self) -> Result<bool, ErrorCode> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM agent_call WHERE workspace_id = ?1 AND caller_run_id = ?2
                   AND mode IS NOT NULL LIMIT 1 OFFSET (?4 - 1)
             ) OR EXISTS (
                 SELECT 1 FROM open_worker_question
                 WHERE workspace_id = ?1 AND department_id = ?3 AND worker_id = ?5
             ) OR EXISTS (
                 SELECT 1 FROM (
                     SELECT message_id FROM agent_call
                     WHERE workspace_id = ?1 AND department_id = ?3 AND caller_run_id IS NOT NULL AND mode IS NOT NULL
                     ORDER BY seq DESC LIMIT 1 OFFSET 3
                 ) fourth JOIN message m ON m.workspace_id = ?1 AND m.id = fourth.message_id
                 WHERE NOT EXISTS (
                     SELECT 1 FROM message h CROSS JOIN conversation t
                       ON t.workspace_id = h.workspace_id AND t.id = h.conversation_id
                     WHERE h.workspace_id = ?1 AND t.department_id = ?3 AND h.seq > m.seq
                       AND h.actor_id = h.initiated_by
                 )
             )",
        )
        .bind(&self.workspace_id)
        .bind(&self.run_id)
        .bind(&self.department_id)
        .bind(if self.kind == ActorKind::Worker {
            3
        } else {
            10
        })
        .bind(&self.actor_id)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub(super) async fn agent_call(
        &mut self,
        target_issue: Option<Uuid>,
        body: &str,
        limited: bool,
    ) -> Result<Receipt, ErrorCode> {
        let issue_id = match (self.kind, target_issue) {
            (ActorKind::Coordinator, Some(id)) => id,
            (ActorKind::Worker, None) => self
                .issue_id
                .as_deref()
                .ok_or(ErrorCode::Forbidden)?
                .parse()
                .map_err(|_| ErrorCode::Internal)?,
            _ => return Err(ErrorCode::Forbidden),
        };
        let question = target_issue.is_none();
        let issue = self.issue_target(issue_id).await?;
        let mut prefix: String = sqlx::query_scalar(
            "SELECT name || ' (' || kind || ')' || char(10) FROM actor WHERE workspace_id = ? AND id = ?",
        )
        .bind(&self.workspace_id)
        .bind(&self.actor_id)
        .fetch_one(&mut *self.tx)
        .await?;
        if question {
            prefix.push_str(&format!("issue_id: {}\n", issue.id));
        }
        if prefix.chars().count() + body.chars().count() > akaito_protocol::MAX_TEXT_CHARS {
            return Err(ErrorCode::InvalidInput);
        }
        let mut receipt = self
            .post(
                &issue.department_id,
                &issue.conversation_id,
                Some(&issue),
                body,
                Some(MessageStream::Log),
                true,
            )
            .await?;
        let message = receipt.message_id.as_deref().ok_or(ErrorCode::Internal)?;
        if limited {
            self.change_status(&issue, IssueStatus::InReview).await?;
        }
        let (run, mode) = if question {
            if limited {
                (None, None)
            } else {
                let (id, mode) = self.question_target(message).await?;
                (Some(id), mode)
            }
        } else {
            let active = self
                .active_run(&issue.department_id, Some(&issue.id))
                .await?;
            match active {
                // Keep the binding so a queued start excludes this missed
                // message from its recent history.
                _ if limited => (active.map(|(id, _)| id), None),
                Some((id, RunStatus::Unknown | RunStatus::Canceling)) => (Some(id), None),
                Some((id, _)) => (Some(id), Some(Delivery::Queued)),
                None => (
                    Some(self.start_attempt(&issue, false, Some(message)).await?),
                    Some(Delivery::Prompt),
                ),
            }
        };
        // Only an admitted reply from the receiving home run can answer.
        if !question && mode.is_some() {
            sqlx::query(
                "UPDATE agent_call SET open_question = 0 WHERE seq IN (
                     SELECT q.seq FROM open_worker_question q JOIN run r
                       ON r.workspace_id = q.workspace_id AND r.actor_id = q.worker_id
                     WHERE q.workspace_id = ? AND q.department_id = ? AND q.target_run_id = ?
                       AND q.state = 'delivered' AND r.id = ?
                 )",
            )
            .bind(&self.workspace_id)
            .bind(&issue.department_id)
            .bind(&self.run_id)
            .bind(&run)
            .execute(&mut *self.tx)
            .await?;
        }
        self.record_call(
            &receipt,
            target_issue.map(|_| issue.id.as_str()),
            run.as_deref(),
            mode,
            &prefix,
            None,
        )
        .await?;
        receipt.run_id = mode.and(run);
        receipt.delivery = Some(mode.unwrap_or(Delivery::Missed));
        Ok(receipt)
    }

    async fn record_call(
        &mut self,
        receipt: &Receipt,
        target_issue: Option<&str>,
        run: Option<&str>,
        mode: Option<Delivery>,
        prefix: &str,
        input_id: Option<String>,
    ) -> Result<(), ErrorCode> {
        // An over-limit call can precede the first assignment. Do not
        // create a worker or a run just to record a missed delivery.
        sqlx::query(
            "INSERT INTO agent_call (workspace_id, department_id, message_id, caller_run_id,
                target_actor_id, target_run_id, state, input_prefix, mode, created_at, finished_at,
                open_question, input_id)
             VALUES (?1, ?2, ?3, ?4,
                 (SELECT id FROM actor WHERE workspace_id = ?1 AND department_id = ?2
                    AND issue_id IS ?5 AND retired_at IS NULL),
                 ?6, CASE WHEN ?8 IS NULL THEN 'missed' ELSE 'pending' END, ?7, ?8, ?9,
                 CASE WHEN ?8 IS NULL THEN ?9 END, ?4 IS NOT NULL AND ?5 IS NULL AND ?8 IS NOT NULL, ?10)",
        )
        .bind(&self.workspace_id)
        .bind(&receipt.department_id)
        .bind(&receipt.message_id)
        .bind(&self.run_id)
        .bind(target_issue)
        .bind(run)
        .bind(prefix)
        .bind(mode)
        .bind(self.now)
        .bind(input_id)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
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
                self.check_run_machine(&id, false).await?;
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
    async fn check_run_machine(
        &mut self,
        run_id: &str,
        allow_revoked: bool,
    ) -> Result<(), ErrorCode> {
        sqlx::query(
            "SELECT 1 FROM run r
             JOIN daemon d ON d.workspace_id = r.workspace_id AND d.id = r.daemon_id
             WHERE r.workspace_id = ? AND r.id = ? AND (d.revoked_at IS NULL OR ?)",
        )
        .bind(&self.workspace_id)
        .bind(run_id)
        .bind(allow_revoked)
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
