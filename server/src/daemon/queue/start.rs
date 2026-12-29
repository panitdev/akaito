use akaito_protocol::{IssueContext, Job, Role, Start};
use sqlx::{Row, Sqlite, SqliteConnection, Transaction};

use super::{Connection, ErrorCode, history, uuid};
use crate::product::{
    departments::Runtime,
    runs::{ReservedStart, reserve_start_in},
};

pub(super) async fn next_start(
    tx: &mut Transaction<'_, Sqlite>,
    connection: Connection,
) -> Result<Job, ErrorCode> {
    let workspace = connection.workspace_id.to_string();
    let daemon = connection.daemon_id.to_string();
    // Force the machine/status lookup. SQLite otherwise favors the unique
    // credential index, where every completed attempt has a NULL hash.
    let pending: Option<(String, String, String)> = sqlx::query_as(
        "SELECT c.id, c.run_id, c.payload FROM run r INDEXED BY machine_run
         CROSS JOIN command c ON c.workspace_id = r.workspace_id AND c.run_id = r.id
                             AND c.daemon_id = r.daemon_id AND c.kind = 'start'
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND c.acked_at IS NULL
           AND r.status = 'starting' AND r.ended_at IS NULL AND r.credential_hash IS NULL
         ORDER BY c.seq LIMIT 1",
    )
    .bind(&workspace)
    .bind(&daemon)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((command, run, payload)) = pending {
        let start: Start = serde_json::from_str(&payload).map_err(|_| ErrorCode::Internal)?;
        if start.command_id != uuid(&command)? || start.run_id != uuid(&run)? {
            return Err(ErrorCode::Internal);
        }
        start.validate().map_err(|_| ErrorCode::Internal)?;
        return Ok(Job::Start(Box::new(start)));
    }

    let Some(reserved) =
        reserve_start_in(tx, connection.workspace_id, connection.daemon_id).await?
    else {
        return Ok(Job::Idle {});
    };
    let start = context(tx, &workspace, &daemon, reserved).await?;
    start.validate().map_err(|_| ErrorCode::Internal)?;
    // Freeze the exact context in the same transaction as admission. A
    // subsequent rename, new comment or reconnect cannot rewrite this job.
    sqlx::query(
        "UPDATE command SET payload = ?
         WHERE workspace_id = ? AND daemon_id = ? AND id = ? AND run_id = ?
           AND kind = 'start' AND payload IS NULL AND acked_at IS NULL RETURNING 1",
    )
    .bind(serde_json::to_string(&start).map_err(|_| ErrorCode::Internal)?)
    .bind(workspace)
    .bind(daemon)
    .bind(start.command_id.to_string())
    .bind(start.run_id.to_string())
    .fetch_one(&mut **tx)
    .await?;
    Ok(Job::Start(Box::new(start)))
}

async fn context(
    db: &mut SqliteConnection,
    workspace: &str,
    daemon: &str,
    reserved: ReservedStart,
) -> Result<Start, ErrorCode> {
    // Only a bound prompt can supply input. For a worker question the
    // view projects the home destination while the message stays in log.
    let row = sqlx::query(
        "SELECT r.repository_id, r.session_id, r.department_id, d.name AS department_name,
                r.actor_id, a.name AS actor_name, s.runtime, s.conversation_id,
                r.issue_id, r.worktree_id, i.number, i.title, i.body, i.priority,
                EXISTS(SELECT 1 FROM activity e WHERE e.workspace_id = i.workspace_id
                       AND e.department_id = i.department_id AND e.issue_id = i.id
                       AND e.action IN ('priority_changed','label_added','label_removed','relation_added','relation_removed')) AS edited,
                r.origin_message_id,
                (SELECT origin.body FROM pending_run_input origin
                 WHERE origin.workspace_id = r.workspace_id AND origin.id = r.origin_message_id
                   AND origin.conversation_id = s.conversation_id AND origin.delivery_run_id = r.id
                   AND origin.delivery = 'prompt' AND origin.initiated_by = r.initiated_by) AS prompt,
                (SELECT m.body FROM message m
                 WHERE m.workspace_id = s.workspace_id AND m.conversation_id = s.conversation_id
                   AND m.kind = 'result' ORDER BY m.seq DESC LIMIT 1) AS last_result
         FROM run r
         JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         JOIN department d ON d.workspace_id = r.workspace_id AND d.id = r.department_id
         JOIN actor a ON a.workspace_id = r.workspace_id AND a.id = r.actor_id
         LEFT JOIN issue i ON i.workspace_id = r.workspace_id AND i.id = r.issue_id
         WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.id = ? AND r.status = 'starting'",
    )
    .bind(workspace)
    .bind(daemon)
    .bind(reserved.run_id.to_string())
    .fetch_one(&mut *db)
    .await?;
    let issue = if let Some(id) = row.try_get::<Option<&str>, _>("issue_id")? {
        Some(IssueContext {
            id: uuid(id)?,
            worktree_id: uuid(row.try_get("worktree_id")?)?,
            number: row.try_get("number")?,
            title: row.try_get("title")?,
            body: row.try_get("body")?,
        })
    } else {
        None
    };
    let origin: Option<&str> = row.try_get("origin_message_id")?;
    let department: &str = row.try_get("department_id")?;
    let mut recent = history::initial(
        db,
        workspace,
        row.try_get("conversation_id")?,
        reserved.run_id,
        issue.is_none().then_some(department),
        origin,
    )
    .await?;
    // v2 daemons reject additional IssueContext fields. Keep title, body
    // and prompt intact. Once edited, include even an empty set on resume.
    if let Some(target) = &issue
        && row.try_get::<bool, _>("edited")?
    {
        let labels =
            crate::product::issues::issue_labels(db, workspace, &target.id.to_string()).await?;
        let related_numbers =
            crate::product::issues::related_numbers(db, workspace, &target.id.to_string()).await?;
        let priority: &str = row.try_get("priority")?;
        if recent.len() == akaito_protocol::MAX_RECENT {
            recent.remove(0);
        }
        // Delivery receipts locate real messages by offset from the end.
        recent.insert(
            0,
            akaito_protocol::RecentMessage {
                role: akaito_protocol::ActorKind::System,
                name: "Akaito".into(),
                text: serde_json::json!({"priority":priority,"labels":labels, "related_numbers":related_numbers}).to_string(),
            },
        );
    }
    Ok(Start {
        command_id: reserved.command_id,
        run_id: reserved.run_id,
        repository_id: uuid(row.try_get("repository_id")?)?,
        session_id: uuid(row.try_get("session_id")?)?,
        department_id: uuid(department)?,
        department_name: row.try_get("department_name")?,
        actor_id: uuid(row.try_get("actor_id")?)?,
        actor_name: row.try_get("actor_name")?,
        runtime: row.try_get::<Runtime, _>("runtime")?.into(),
        role: if issue.is_some() {
            Role::Worker
        } else {
            Role::Coordinator
        },
        origin_message_id: origin.map(uuid).transpose()?,
        prompt: row
            .try_get::<Option<String>, _>("prompt")?
            .unwrap_or_else(|| "Work on the assigned issue.".into()),
        recent,
        last_result: row.try_get("last_result")?,
        issue,
    })
}
