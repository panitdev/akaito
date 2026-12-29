use std::collections::HashMap;

use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use super::{
    ActivityView, MentionView, MessageStream, MessageView, PAGE_SIZE, Page, RUN_COLUMNS, RunView,
    Thread, ThreadQuery, actor, attempt, initiator, page,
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
        let mut messages = self
            .messages(conversation, query.stream, query.messages_before)
            .await?;
        if !messages.items.is_empty() {
            let ids: Vec<_> = messages.items.iter().map(|m| m.id.as_str()).collect();
            let mut mentions = self.mentions(&ids).await?;
            let mut recipients = self.recipients(&ids).await?;
            for message in &mut messages.items {
                message.mentions = mentions.remove(&message.id).unwrap_or_default();
                message.addressed_to = recipients.remove(&message.id).unwrap_or_default();
            }
        }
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
        stream: Option<MessageStream>,
        before: Option<Uuid>,
    ) -> Result<Page<MessageView>, ErrorCode> {
        let seq: Option<i64> = match before {
            Some(id) => Some(
                sqlx::query_scalar(
                    "SELECT seq FROM message WHERE workspace_id = ? AND conversation_id = ? AND id = ?
                       AND (?4 IS NULL OR stream = ?4)",
                )
                .bind(&self.workspace_id)
                .bind(conversation)
                .bind(id.to_string())
                .bind(stream)
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let filter = if stream.is_some() {
            "AND m.stream = ?3"
        } else {
            ""
        };
        let range = if seq.is_some() { "AND m.seq < ?4" } else { "" };
        // Frozen recent entries have no IDs. Locate this message by its reverse
        // position at admission (history::initial), then verify the actual
        // payload at that position. Equal text alone cannot prove inclusion.
        let rows = sqlx::query(&format!(
            "SELECT m.id, m.actor_id, a.name AS actor_name, a.kind AS actor_kind,
                    a.department_id AS actor_department_id, m.initiated_by, h.name AS initiator_name,
                    m.run_id, m.kind, m.stream, m.body, m.linked_issue_id, m.source_run_id,
                    worker.name AS source_worker_name, source.status AS source_status,
                    CASE WHEN local.mode IS NOT NULL THEN
                           CASE WHEN local.state = 'pending' THEN local.mode ELSE local.state END
                         WHEN target.ended_at IS NULL OR m.delivery NOT IN ('prompt','queued','steer')
                         THEN m.delivery
                         WHEN EXISTS (
                           SELECT 1 FROM run later
                           JOIN runtime_session s ON s.workspace_id = later.workspace_id AND s.id = later.session_id
                           JOIN command c ON c.workspace_id = later.workspace_id AND c.run_id = later.id
                             AND c.kind = 'start' AND c.acked_at IS NOT NULL
                           JOIN json_each(c.payload, '$.recent') entry
                           WHERE later.workspace_id = m.workspace_id AND later.seq > target.seq
                             AND s.conversation_id = m.conversation_id AND m.id IS NOT later.origin_message_id
                             AND entry.value ->> '$.role' = 'human' AND entry.value ->> '$.text' = m.body
                             AND json_array_length(c.payload, '$.recent') - entry.key = (
                               SELECT count(*) FROM message h
                               WHERE h.workspace_id = m.workspace_id AND h.conversation_id = m.conversation_id
                                 AND h.seq >= m.seq AND h.created_at <= later.started_at
                                 AND h.id IS NOT later.origin_message_id AND h.delivery_run_id IS NOT later.id
                                 AND NOT EXISTS (SELECT 1 FROM agent_call ac WHERE ac.workspace_id = h.workspace_id
                                     AND ac.message_id = h.id AND ac.target_run_id = later.id)
                                 AND (h.kind = 'notice' OR h.body <> '')
                             )
                         ) THEN 'included' ELSE 'missed' END AS delivery,
                    coalesce(m.delivery_run_id, local.target_run_id) AS delivery_run_id, m.created_at
             FROM message m
             LEFT JOIN agent_call local ON local.workspace_id = m.workspace_id AND local.message_id = m.id
               AND local.caller_run_id IS NULL AND local.mode IS NOT NULL AND EXISTS (
                   SELECT 1 FROM run r JOIN runtime_session s
                     ON s.workspace_id = r.workspace_id AND s.id = r.session_id
                   WHERE r.workspace_id = m.workspace_id AND r.id = local.target_run_id
                     AND s.conversation_id = m.conversation_id
               )
             LEFT JOIN run target ON target.workspace_id = m.workspace_id AND target.id = m.delivery_run_id
             LEFT JOIN run source ON source.workspace_id = m.workspace_id AND source.id = m.source_run_id
             LEFT JOIN actor worker ON worker.workspace_id = source.workspace_id AND worker.id = source.actor_id
             JOIN actor a ON a.workspace_id = m.workspace_id AND a.id = m.actor_id
             JOIN actor h ON h.workspace_id = m.workspace_id AND h.id = m.initiated_by
             WHERE m.workspace_id = ?1 AND m.conversation_id = ?2 {filter} {range}
             ORDER BY m.seq DESC LIMIT ?5"
        ))
        .bind(&self.workspace_id)
        .bind(conversation)
        .bind(stream)
        .bind(seq)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(page(rows, message)?)
    }

    pub(super) async fn mentions(
        &mut self,
        ids: &[&str],
    ) -> Result<HashMap<String, Vec<MentionView>>, ErrorCode> {
        let rows = sqlx::query(
            "SELECT m.message_id, m.start, m.end, m.kind, m.actor_id,
                    CASE WHEN m.kind = 'department' THEN d.name ELSE a.name END AS name
             FROM message_mention m
             JOIN actor a ON a.workspace_id = m.workspace_id AND a.id = m.actor_id
             JOIN department d ON d.workspace_id = a.workspace_id AND d.id = a.department_id
             WHERE m.workspace_id = ? AND m.message_id IN (SELECT value FROM json_each(?))
             ORDER BY m.message_id, m.start",
        )
        .bind(&self.workspace_id)
        .bind(serde_json::to_string(ids).map_err(|_| ErrorCode::Internal)?)
        .fetch_all(&mut *self.tx)
        .await?;
        let mut mentions: HashMap<String, Vec<MentionView>> = HashMap::new();
        for row in rows {
            mentions
                .entry(row.try_get("message_id")?)
                .or_default()
                .push(MentionView {
                    start: row.try_get("start")?,
                    end: row.try_get("end")?,
                    kind: row.try_get("kind")?,
                    actor_id: row.try_get("actor_id")?,
                    name: row.try_get("name")?,
                });
        }
        Ok(mentions)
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
        stream: row.try_get("stream")?,
        body: row.try_get("body")?,
        linked_issue_id: row.try_get("linked_issue_id")?,
        source_run_id: row.try_get("source_run_id")?,
        source_worker_name: row.try_get("source_worker_name")?,
        source_status: row.try_get("source_status")?,
        delivery: row.try_get("delivery")?,
        delivery_run_id: row.try_get("delivery_run_id")?,
        mentions: Vec::new(),
        addressed_to: Vec::new(),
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
