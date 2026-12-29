use akaito_protocol::{MAX_NAME_CHARS, MAX_RECENT, RecentMessage};
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::product::{ErrorCode, views::ActorKind};

// A notice has an empty body. Resolve the original worker and public run
// status, never the native reason, private worker result or current assignee.
const HISTORY: &str =
    "SELECT m.seq, a.kind, substr(a.name, 1, ?1),
            CASE m.kind WHEN 'notice'
              THEN printf('#%d %s — %s (%s)', i.number, i.title, worker.name, source.status)
              ELSE m.body END
     FROM message m
     JOIN actor a ON a.workspace_id = m.workspace_id AND a.id = m.actor_id
     LEFT JOIN run source ON source.workspace_id = m.workspace_id AND source.id = m.source_run_id
     LEFT JOIN issue i ON i.workspace_id = source.workspace_id AND i.id = source.issue_id
     LEFT JOIN actor worker ON worker.workspace_id = source.workspace_id AND worker.id = source.actor_id
     WHERE m.workspace_id = ?2 AND m.conversation_id = ?3";

type ContextRow = (i64, ActorKind, String, String);

fn chronological(rows: Vec<ContextRow>) -> Vec<RecentMessage> {
    rows.into_iter()
        .rev()
        .map(|(_, role, name, text)| RecentMessage {
            role: role.into(),
            name,
            text,
        })
        .collect()
}

pub(super) async fn initial(
    db: &mut SqliteConnection,
    workspace: &str,
    conversation: &str,
    run_id: Uuid,
    home_department: Option<&str>,
    origin: Option<&str>,
) -> Result<Vec<RecentMessage>, ErrorCode> {
    let run = run_id.to_string();
    if let Some(department) = home_department {
        sqlx::query(
            "INSERT INTO home_notice_context (workspace_id, department_id, run_id, through_seq)
             SELECT ?1, ?2, ?3, coalesce(max(seq), 0) FROM message
             WHERE workspace_id = ?1 AND conversation_id = ?4 AND kind = 'notice'",
        )
        .bind(workspace)
        .bind(department)
        .bind(&run)
        .bind(conversation)
        .execute(&mut *db)
        .await?;
    }

    // A failed or canceled attempt may never have received the human's
    // correction. Preserve it in history without modifying the old receipt.
    let rows = sqlx::query_as(&format!(
        "{HISTORY} AND m.id IS NOT ?4 AND m.delivery_run_id IS NOT ?5
           AND NOT EXISTS (SELECT 1 FROM agent_call c WHERE c.workspace_id = m.workspace_id
               AND c.message_id = m.id AND c.target_run_id = ?5)
           AND (m.kind = 'notice' OR m.body <> '')
         ORDER BY m.seq DESC LIMIT ?6",
    ))
    .bind(MAX_NAME_CHARS as i64)
    .bind(workspace)
    .bind(conversation)
    .bind(origin)
    .bind(run)
    .bind(MAX_RECENT as i64)
    .fetch_all(db)
    .await?;
    Ok(chronological(rows))
}

pub(super) async fn continuation(
    db: &mut SqliteConnection,
    workspace: &str,
    conversation: &str,
    run: &str,
    message: &str,
) -> Result<Vec<RecentMessage>, ErrorCode> {
    let (through, replay, frozen): (i64, bool, String) = sqlx::query_as(
        "SELECT through_seq, message_id IS ?, notices FROM home_notice_context
         WHERE workspace_id = ? AND run_id = ?",
    )
    .bind(message)
    .bind(workspace)
    .bind(run)
    .fetch_one(&mut *db)
    .await?;
    if replay {
        return serde_json::from_str(&frozen).map_err(|_| ErrorCode::Internal);
    }

    let rows: Vec<ContextRow> = sqlx::query_as(&format!(
        "{HISTORY} AND m.kind = 'notice' AND a.kind = 'system' AND m.seq > ?4
         ORDER BY m.seq DESC LIMIT ?5",
    ))
    .bind(MAX_NAME_CHARS as i64)
    .bind(workspace)
    .bind(conversation)
    .bind(through)
    .bind(MAX_RECENT as i64)
    .fetch_all(&mut *db)
    .await?;
    let latest = rows.first().map_or(through, |row| row.0);
    let notices = chronological(rows);
    // Freeze empty lists too. A later completion belongs to the next turn.
    sqlx::query(
        "UPDATE home_notice_context SET through_seq = ?, message_id = ?, notices = ?
         WHERE workspace_id = ? AND run_id = ?",
    )
    .bind(latest)
    .bind(message)
    .bind(serde_json::to_string(&notices).map_err(|_| ErrorCode::Internal)?)
    .bind(workspace)
    .bind(run)
    .execute(db)
    .await?;
    Ok(notices)
}
