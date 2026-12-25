use uuid::Uuid;

use super::{ActorKind, ErrorCode, Scope, name_key};

const WORDS: [&str; 8] = [
    "Juniper", "Tansy", "Alder", "Sorrel", "Rowan", "Clover", "Hazel", "Maple",
];

impl Scope {
    /// Select an identity inside the Start transaction. No session, run or
    /// daemon command is created here.
    pub async fn worker_for_issue(
        &mut self,
        department_id: &str,
        issue_id: &str,
        fresh: bool,
    ) -> Result<String, ErrorCode> {
        match self.kind {
            ActorKind::Human => {}
            ActorKind::Coordinator if !fresh => {
                if self.department_id.as_deref() != Some(department_id) {
                    return Err(ErrorCode::NotFound);
                }
            }
            _ => return Err(ErrorCode::Forbidden),
        }
        let (reserved, worker): (String, Option<String>) = sqlx::query_as(
            "SELECT d.name_key, a.id FROM issue i
             JOIN department d ON d.workspace_id = i.workspace_id AND d.id = i.department_id
             LEFT JOIN actor a ON a.workspace_id = i.workspace_id AND a.issue_id = i.id
               AND a.kind = 'worker' AND a.retired_at IS NULL
             WHERE i.workspace_id = ? AND i.department_id = ? AND i.id = ?",
        )
        .bind(&self.workspace_id)
        .bind(department_id)
        .bind(issue_id)
        .fetch_one(&mut *self.tx)
        .await?;
        if fresh {
            let active: Option<String> = sqlx::query_scalar(
                "SELECT r.status FROM worktree w JOIN run r
                   ON r.workspace_id = w.workspace_id AND r.worktree_id = w.id
                 WHERE w.workspace_id = ? AND w.issue_id = ?
                   AND r.status IN ('queued','starting','running','waiting_approval','canceling','unknown')",
            )
            .bind(&self.workspace_id)
            .bind(issue_id)
            .fetch_optional(&mut *self.tx)
            .await?;
            if let Some(status) = active {
                return Err(if status == "unknown" {
                    ErrorCode::RunUnknown
                } else {
                    ErrorCode::RunActive
                });
            }
        }
        if let Some(id) = worker {
            if !fresh {
                return Ok(id);
            }
            sqlx::query("UPDATE actor SET retired_at = ? WHERE workspace_id = ? AND id = ?")
                .bind(self.now)
                .bind(&self.workspace_id)
                .bind(&id)
                .execute(&mut *self.tx)
                .await?;
            self.activity(
                department_id,
                Some(issue_id),
                "worker_retired",
                Some(&id),
                None,
            )
            .await?;
        }

        let id = Uuid::new_v4().to_string();
        let name = self.worker_name(department_id, &reserved).await?;
        sqlx::query(
            "INSERT INTO actor (workspace_id, id, kind, department_id, issue_id, name, name_key)
             VALUES (?, ?, 'worker', ?, ?, ?, ?)",
        )
        .bind(&self.workspace_id)
        .bind(&id)
        .bind(department_id)
        .bind(issue_id)
        .bind(&name)
        .bind(name_key(&name))
        .execute(&mut *self.tx)
        .await?;
        self.activity(
            department_id,
            Some(issue_id),
            "worker_assigned",
            None,
            Some(&id),
        )
        .await?;
        Ok(id)
    }

    async fn worker_name(
        &mut self,
        department_id: &str,
        reserved: &str,
    ) -> Result<String, ErrorCode> {
        // Probe indexed groups of names, first the plain words, then groups
        // 2, 4, 8, ... . Bisect to keep suffixes small without walking the
        // history of a busy department. A rename can leave holes, so always
        // retain the actual free name found at the upper bound.
        let mut full = 0;
        let mut group = 1;
        let mut free = None;
        loop {
            let names = WORDS.map(|word| {
                if group == 1 {
                    word.to_owned()
                } else {
                    format!("{word} {group}")
                }
            });
            let keys = names.each_ref().map(|name| name_key(name));
            let index: Option<u8> = sqlx::query_scalar(
                "SELECT n.key FROM json_each(?) n
                 WHERE n.value <> ? AND NOT EXISTS (
                     SELECT 1 FROM actor
                     WHERE workspace_id = ? AND department_id = ? AND name_key = n.value
                 ) ORDER BY n.key LIMIT 1",
            )
            .bind(serde_json::to_string(&keys).map_err(|_| ErrorCode::Internal)?)
            .bind(reserved)
            .bind(&self.workspace_id)
            .bind(department_id)
            .fetch_optional(&mut *self.tx)
            .await?;
            if let Some(i) = index {
                free = Some((group, names[usize::from(i)].clone()));
            } else {
                full = group;
            }
            if let Some((upper, name)) = free.as_ref() {
                if *upper == full + 1 {
                    return Ok(name.clone());
                }
                group = u64::midpoint(full, *upper);
            } else {
                group = full.checked_mul(2).ok_or(ErrorCode::Internal)?;
            }
        }
    }
}
