use std::collections::HashMap;

use sqlx::{QueryBuilder, Row, Sqlite, sqlite::SqliteRow};
use uuid::Uuid;

use super::{
    ActivityView, MentionView, MessageView, PAGE_SIZE, Page, RUN_COLUMNS, RunView, Thread,
    ThreadQuery, actor, attempt, initiator, page,
};
use crate::product::{ErrorCode, scope::Scope};

impl Scope {
    pub(super) async fn thread(
        &mut self,
        department: &str,
        issue: Option<&str>,
        conversation: &str,
        query: ThreadQuery,
    ) -> Result<Thread, ErrorCode> {
        // Resolve each opaque cursor inside its own stream. The sequence
        // numbers are private and order inserts even if the clock moves back.
        let mut messages = self.messages(conversation, query.messages_before).await?;
        self.load_mentions(&mut messages.items).await?;
        let mut attempts = self
            .attempts(conversation, issue, query.attempts_before)
            .await?;
        let mut activity = self
            .activity_page(department, issue, query.activity_before)
            .await?;
        messages.items.reverse();
        attempts.items.reverse();
        activity.items.reverse();
        Ok(Thread {
            messages,
            attempts,
            activity,
        })
    }

    async fn messages(
        &mut self,
        conversation: &str,
        before: Option<Uuid>,
    ) -> Result<Page<MessageView>, ErrorCode> {
        let seq: Option<i64> = match before {
            Some(id) => Some(
                sqlx::query_scalar(
                    "SELECT seq FROM message WHERE workspace_id = ? AND conversation_id = ? AND id = ?",
                )
                .bind(&self.workspace_id)
                .bind(conversation)
                .bind(id.to_string())
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let range = if seq.is_some() { "AND m.seq < ?3" } else { "" };
        let rows = sqlx::query(&format!(
            "SELECT m.id, m.actor_id, a.name AS actor_name, a.kind AS actor_kind,
                    a.department_id AS actor_department_id, m.initiated_by, h.name AS initiator_name,
                    m.run_id, m.kind, m.body, m.linked_issue_id, m.source_run_id,
                    m.delivery, m.delivery_run_id, m.created_at
             FROM message m
             JOIN actor a ON a.workspace_id = m.workspace_id AND a.id = m.actor_id
             JOIN actor h ON h.workspace_id = m.workspace_id AND h.id = m.initiated_by
             WHERE m.workspace_id = ?1 AND m.conversation_id = ?2 {range}
             ORDER BY m.seq DESC LIMIT ?4"
        ))
        .bind(&self.workspace_id)
        .bind(conversation)
        .bind(seq)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(page(rows, message)?)
    }

    async fn load_mentions(&mut self, messages: &mut [MessageView]) -> Result<(), ErrorCode> {
        if messages.is_empty() {
            return Ok(());
        }
        let mut mentions: HashMap<_, _> = messages
            .iter_mut()
            .map(|m| (m.id.as_str(), &mut m.mentions))
            .collect();
        let mut query = QueryBuilder::<Sqlite>::new(
            "SELECT m.message_id, m.start, m.end, m.kind, m.actor_id,
                    CASE WHEN m.kind = 'department' THEN d.name ELSE a.name END AS name
             FROM message_mention m
             JOIN actor a ON a.workspace_id = m.workspace_id AND a.id = m.actor_id
             JOIN department d ON d.workspace_id = a.workspace_id AND d.id = a.department_id
             WHERE m.workspace_id = ",
        );
        query
            .push_bind(&self.workspace_id)
            .push(" AND m.message_id IN (");
        let mut ids = query.separated(", ");
        for id in mentions.keys() {
            ids.push_bind(*id);
        }
        query.push(") ORDER BY m.message_id, m.start");
        for row in query.build().fetch_all(&mut *self.tx).await? {
            let id: &str = row.try_get("message_id")?;
            mentions
                .get_mut(id)
                .ok_or(ErrorCode::Internal)?
                .push(MentionView {
                    start: row.try_get("start")?,
                    end: row.try_get("end")?,
                    kind: row.try_get("kind")?,
                    actor_id: row.try_get("actor_id")?,
                    name: row.try_get("name")?,
                });
        }
        Ok(())
    }

    async fn attempts(
        &mut self,
        conversation: &str,
        issue: Option<&str>,
        before: Option<Uuid>,
    ) -> Result<Page<RunView>, ErrorCode> {
        let seq: Option<i64> = match before {
            Some(id) => Some(
                sqlx::query_scalar(
                    "SELECT r.seq FROM run r
                     JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
                     WHERE r.workspace_id = ? AND s.conversation_id = ? AND r.issue_id IS ? AND r.id = ?",
                )
                .bind(&self.workspace_id)
                .bind(conversation)
                .bind(issue)
                .bind(id.to_string())
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let range = if seq.is_some() { "AND r.seq < ?4" } else { "" };
        let rows = sqlx::query(&format!(
            "SELECT r.id, {RUN_COLUMNS}
             FROM run r
             JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
             JOIN actor runner ON runner.workspace_id = r.workspace_id AND runner.id = r.actor_id
             JOIN actor human ON human.workspace_id = r.workspace_id AND human.id = r.initiated_by
             WHERE r.workspace_id = ?1 AND s.conversation_id = ?2 AND r.issue_id IS ?3 {range}
             ORDER BY r.seq DESC LIMIT ?5"
        ))
        .bind(&self.workspace_id)
        .bind(conversation)
        .bind(issue)
        .bind(seq)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(page(rows, attempt)?)
    }

    async fn activity_page(
        &mut self,
        department: &str,
        issue: Option<&str>,
        before: Option<Uuid>,
    ) -> Result<Page<ActivityView>, ErrorCode> {
        // IS also matches NULL for the department-only activity stream.
        let seq: Option<i64> = match before {
            Some(id) => Some(
                sqlx::query_scalar(
                    "SELECT seq FROM activity
                     WHERE workspace_id = ? AND department_id = ? AND issue_id IS ? AND id = ?",
                )
                .bind(&self.workspace_id)
                .bind(department)
                .bind(issue)
                .bind(id.to_string())
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let range = if seq.is_some() { "AND e.seq < ?4" } else { "" };
        let rows = sqlx::query(&format!(
            "SELECT e.id, e.issue_id, e.actor_id, a.name AS actor_name, a.kind AS actor_kind,
                    a.department_id AS actor_department_id, e.initiated_by, h.name AS initiator_name,
                    e.run_id, e.action, e.before, e.after, e.created_at
             FROM activity e
             JOIN actor a ON a.workspace_id = e.workspace_id AND a.id = e.actor_id
             JOIN actor h ON h.workspace_id = e.workspace_id AND h.id = e.initiated_by
             WHERE e.workspace_id = ?1 AND e.department_id = ?2 AND e.issue_id IS ?3 {range}
             ORDER BY e.seq DESC LIMIT ?5"
        ))
        .bind(&self.workspace_id)
        .bind(department)
        .bind(issue)
        .bind(seq)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(page(rows, activity)?)
    }
}

fn message(row: &SqliteRow) -> sqlx::Result<MessageView> {
    Ok(MessageView {
        id: row.try_get("id")?,
        actor: actor(row)?,
        run_id: row.try_get("run_id")?,
        initiated_by: initiator(row)?,
        kind: row.try_get("kind")?,
        body: row.try_get("body")?,
        linked_issue_id: row.try_get("linked_issue_id")?,
        source_run_id: row.try_get("source_run_id")?,
        delivery: row.try_get("delivery")?,
        delivery_run_id: row.try_get("delivery_run_id")?,
        mentions: Vec::new(),
        created_at: row.try_get("created_at")?,
    })
}

fn activity(row: &SqliteRow) -> sqlx::Result<ActivityView> {
    Ok(ActivityView {
        id: row.try_get("id")?,
        issue_id: row.try_get("issue_id")?,
        actor: actor(row)?,
        run_id: row.try_get("run_id")?,
        initiated_by: initiator(row)?,
        action: row.try_get("action")?,
        before: row.try_get("before")?,
        after: row.try_get("after")?,
        created_at: row.try_get("created_at")?,
    })
}
