use super::super::{ErrorCode, Receipt, scope::Scope};
use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub(crate) struct Machine {
    pub id: String,
    pub online: bool,
    pub last_seen: Option<i64>,
    pub disconnected: Option<i64>,
}

impl Scope {
    // Issue worktrees stay on their original repository after a settings change.
    pub(crate) async fn target_machine(
        &mut self,
        issue: Option<Uuid>,
    ) -> Result<Machine, ErrorCode> {
        Ok(sqlx::query_as(
            "SELECT m.id, m.connection_id IS NOT NULL AND m.last_seen_at >= ?4 AS online,
                    m.last_seen_at AS last_seen, m.disconnected_at AS disconnected
             FROM department d LEFT JOIN worktree t ON t.workspace_id=d.workspace_id AND t.issue_id=?3
             JOIN repository r ON r.workspace_id=d.workspace_id AND r.id=coalesce(t.repository_id,d.repository_id)
             JOIN daemon m ON m.workspace_id=d.workspace_id AND m.id=r.daemon_id
             WHERE d.workspace_id=?1 AND d.id=?2 AND d.coordinator_config IS NOT NULL AND m.revoked_at IS NULL",
        )
        .bind(&self.workspace_id)
        .bind(&self.department_id)
        .bind(issue.map(|v|v.to_string()))
        .bind(self.now-30_000)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub(crate) async fn end_wakeup(
        &mut self,
        department: &str,
        outcome: &str,
        request: Option<Uuid>,
    ) -> Result<(), ErrorCode> {
        sqlx::query(
            "UPDATE wakeup SET ended_at=min(?1,expires_at),
                outcome=CASE WHEN expires_at<=?1 THEN 'expired' ELSE ?2 END
            WHERE workspace_id=?3 AND department_id=?4 AND outcome IS NULL AND (?5 IS NULL OR request_id=?5)",
        )
        .bind(self.now)
        .bind(outcome)
        .bind(&self.workspace_id)
        .bind(department)
        .bind(request.map(|v|v.to_string()))
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub(crate) async fn notify(
        &mut self,
        key: Uuid,
        note: String,
        issue: Option<Uuid>,
    ) -> Result<Receipt, ErrorCode> {
        let department_id = self.department_id.clone().ok_or(ErrorCode::Forbidden)?;
        let machine = self.target_machine(issue).await?;
        if !machine.online {
            self.end_wakeup(&department_id, "replaced", None).await?;
            sqlx::query(
                "INSERT INTO wakeup(workspace_id,department_id,daemon_id,source_run_id,request_id,note,expires_at)
                VALUES(?,?,?,?,?,?,?)",
            )
            .bind(&self.workspace_id)
            .bind(&department_id)
            .bind(machine.id)
            .bind(&self.run_id)
            .bind(key.to_string())
            .bind(note)
            .bind(self.now+604_800_000)
            .execute(&mut *self.tx)
            .await?;
            self.activity(
                &department_id,
                None,
                "wakeup_requested",
                None,
                Some(&key.to_string()),
            )
            .await?;
        }
        Ok(Receipt {
            department_id,
            issue_id: None,
            message_id: None,
            run_id: if machine.online {
                None
            } else {
                self.run_id.clone()
            },
            delivery: None,
        })
    }
}

pub(crate) async fn queue(
    db: &mut SqliteConnection,
    w: &str,
    d: &str,
    human: &str,
    origin: Option<&str>,
    now: i64,
) -> Result<Option<String>, ErrorCode> {
    let Some((actor, home, config)) = sqlx::query_as::<_, (String, String, String)>(
        "SELECT coordinator_id,home_id,coordinator_config FROM department
         WHERE workspace_id=? AND id=? AND coordinator_config IS NOT NULL",
    )
    .bind(w)
    .bind(d)
    .fetch_optional(&mut *db)
    .await?
    else {
        return Ok(None);
    };
    sqlx::query(
        "INSERT INTO runtime_session(workspace_id,id,department_id,actor_id,conversation_id,runtime)
        VALUES (?,?,?,?,?,'builtin') ON CONFLICT(workspace_id,conversation_id) WHERE builtin DO NOTHING",
    )
    .bind(w)
    .bind(Uuid::new_v4().to_string())
    .bind(d)
    .bind(&actor)
    .bind(&home)
    .execute(&mut *db)
    .await?;
    let id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO run(workspace_id,id,department_id,actor_id,session_id,initiated_by,origin_message_id,status,created_at,coordinator_config)
        SELECT workspace_id,?,department_id,actor_id,id,?,?,'queued',?,? FROM runtime_session
        WHERE workspace_id=? AND conversation_id=? AND builtin",
    )
    .bind(&id)
    .bind(human)
    .bind(origin)
    .bind(now)
    .bind(config)
    .bind(w)
    .bind(home)
    .execute(db)
    .await?;
    Ok(Some(id))
}

// The timer merely requests a scan. The writer lock covers eligibility,
// creation and consumption, including after a reconnect or process restart.
pub(super) async fn scan(pool: &SqlitePool, now: i64, enabled: bool) -> Result<(), ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let now = now.max(super::now_ms());
    sqlx::query(
        "UPDATE wakeup SET outcome='expired',ended_at=expires_at WHERE outcome IS NULL AND expires_at<=?",
    )
    .bind(now)
    .execute(&mut *tx)
    .await?;
    if enabled {
        let ready: Vec<(i64, String, String, String)> = sqlx::query_as(
            "SELECT q.seq,q.workspace_id,q.department_id,r.initiated_by FROM wakeup q
             JOIN daemon m ON m.workspace_id=q.workspace_id AND m.id=q.daemon_id
             JOIN run r ON r.workspace_id=q.workspace_id AND r.id=q.source_run_id
             WHERE q.outcome IS NULL AND m.connection_id IS NOT NULL AND m.revoked_at IS NULL AND m.connected_at<=? AND m.last_seen_at>=?
             AND NOT EXISTS (SELECT 1 FROM run a WHERE a.workspace_id=q.workspace_id AND a.department_id=q.department_id
                AND a.issue_id IS NULL AND a.status IN ('queued','starting','running','waiting_approval','canceling','unknown'))
             ORDER BY q.seq LIMIT 16",
        )
        .bind(now-10000)
        .bind(now-30_000)
        .fetch_all(&mut *tx)
        .await?;
        for (seq, w, d, human) in ready {
            if let Some(run) = queue(&mut tx, &w, &d, &human, None, now).await? {
                sqlx::query(
                    "UPDATE wakeup SET outcome='fired',ended_at=?,run_id=? WHERE seq=? AND workspace_id=?",
                )
                .bind(now)
                .bind(&run)
                .bind(seq)
                .bind(&w)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO activity(workspace_id,id,department_id,actor_id,initiated_by,action,after,created_at)
                    SELECT workspace_id,?,?,system_actor_id,?,'wakeup_fired',?,? FROM workspace WHERE workspace_id=?",
                )
                .bind(Uuid::new_v4().to_string())
                .bind(d)
                .bind(human)
                .bind(run)
                .bind(now)
                .bind(w)
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}
