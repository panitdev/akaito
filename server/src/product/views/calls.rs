use std::collections::HashMap;

use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use super::{
    ActorKind, CallActor, CallIssue, CallQuery, CallView, PAGE_SIZE, Page, Recipient, page,
};
use crate::product::{ErrorCode, scope::Scope};

impl Scope {
    pub(super) async fn recipients(
        &mut self,
        ids: &[&str],
    ) -> Result<HashMap<String, Vec<Recipient>>, ErrorCode> {
        let rows = sqlx::query(
            "SELECT c.message_id, c.state, c.target_actor_id, t.name AS target_name, t.kind AS target_kind
             FROM agent_call c
             LEFT JOIN actor t ON t.workspace_id = c.workspace_id AND t.id = c.target_actor_id
             WHERE c.workspace_id = ? AND c.message_id IN (SELECT value FROM json_each(?))
             ORDER BY c.message_id, c.seq",
        )
        .bind(&self.workspace_id)
        .bind(serde_json::to_string(ids).map_err(|_| ErrorCode::Internal)?)
        .fetch_all(&mut *self.tx)
        .await?;
        let mut recipients: HashMap<String, Vec<Recipient>> = HashMap::new();
        for row in rows {
            recipients
                .entry(row.try_get("message_id")?)
                .or_default()
                .push(Recipient {
                    actor: target(&row)?,
                    state: row.try_get("state")?,
                });
        }
        Ok(recipients)
    }

    pub async fn department_calls(
        &mut self,
        department: Uuid,
        query: CallQuery,
    ) -> Result<Page<CallView>, ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        self.department(department).await?;
        let department = department.to_string();
        // A message can have several targets. Resolve the exact delivery
        // inside this department without exposing the global sequence.
        let before: Option<i64> = if let Some(id) = query.before {
            let uuid = |s: &str| Uuid::parse_str(s).map_err(|_| ErrorCode::InvalidInput);
            let (message, target) = match id.split_once('.') {
                Some((message, target)) => (uuid(message)?, Some(uuid(target)?.to_string())),
                None => (uuid(&id)?, None),
            };
            Some(
                sqlx::query_scalar(
                    "SELECT seq FROM agent_call WHERE workspace_id = ? AND department_id = ?
                   AND message_id = ? AND target_actor_id IS ?",
                )
                .bind(&self.workspace_id)
                .bind(&department)
                .bind(message.to_string())
                .bind(target)
                .fetch_one(&mut *self.tx)
                .await?,
            )
        } else {
            None
        };
        let range = if before.is_some() {
            "AND c.seq < ?3"
        } else {
            ""
        };
        let rows = sqlx::query(&format!(
            "SELECT c.message_id || coalesce('.' || c.target_actor_id, '') AS id,
                    c.message_id, c.state, c.created_at, m.body,
                    coalesce(CASE WHEN s.kind = 'coordinator' THEN c.caller_run_id
                                  WHEN s.kind = 'worker' THEN c.target_run_id END, c.message_id) AS exchange_id,
                    s.id AS sender_id, s.name AS sender_name, s.kind AS sender_kind,
                    c.target_actor_id, t.name AS target_name, t.kind AS target_kind,
                    i.id AS issue_id, i.number, i.title
             FROM agent_call c
             JOIN message m ON m.workspace_id = c.workspace_id AND m.id = c.message_id
             JOIN conversation v ON v.workspace_id = m.workspace_id AND v.id = m.conversation_id
               AND v.department_id = c.department_id
             JOIN issue i ON i.workspace_id = v.workspace_id AND i.id = v.issue_id
             JOIN actor s ON s.workspace_id = m.workspace_id AND s.id = m.actor_id
             LEFT JOIN actor t ON t.workspace_id = c.workspace_id AND t.id = c.target_actor_id
             WHERE c.workspace_id = ?1 AND c.department_id = ?2 {range}
             ORDER BY c.seq DESC LIMIT ?4"
        ))
        .bind(&self.workspace_id)
        .bind(department)
        .bind(before)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *self.tx)
        .await?;
        let mut calls = page(rows, call)?;
        if !calls.items.is_empty() {
            let ids: Vec<_> = calls.items.iter().map(|c| c.message_id.as_str()).collect();
            let mentions = self.mentions(&ids).await?;
            for call in &mut calls.items {
                if let Some(items) = mentions.get(&call.message_id) {
                    call.mentions = items.clone();
                }
            }
        }
        Ok(calls)
    }
}

// A limit can block a call before the issue has its first worker.
fn target(row: &SqliteRow) -> sqlx::Result<Option<CallActor>> {
    let Some(id) = row.try_get("target_actor_id")? else {
        return Ok(None);
    };
    Ok(Some(CallActor {
        id,
        name: row.try_get("target_name")?,
        kind: row.try_get("target_kind")?,
    }))
}

fn call(row: &SqliteRow) -> sqlx::Result<CallView> {
    Ok(CallView {
        id: row.try_get("id")?,
        message_id: row.try_get("message_id")?,
        exchange_id: row.try_get("exchange_id")?,
        sender: CallActor {
            id: row.try_get("sender_id")?,
            name: row.try_get("sender_name")?,
            kind: row.try_get("sender_kind")?,
        },
        target: target(row)?,
        issue: CallIssue {
            id: row.try_get("issue_id")?,
            number: row.try_get("number")?,
            title: row.try_get("title")?,
        },
        body: row.try_get("body")?,
        mentions: Vec::new(),
        state: row.try_get("state")?,
        created_at: row.try_get("created_at")?,
    })
}
