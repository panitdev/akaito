use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use super::{
    ActorKind, ActorView, DepartmentDetail, DepartmentQuery, DepartmentView, IssueDetail,
    IssueQuery, IssueView, PAGE_SIZE, Page, RUN_COLUMNS, RepositoryView, ThreadQuery, actor,
    attempt, initiator, page,
};
use crate::product::{ErrorCode, scope::Scope};

// Home runs have an empty issue_key. Testing it keeps the live count on
// the department/status index instead of scanning all non-null issue IDs.
const DEPARTMENT: &str = "
    SELECT d.id, d.name, d.home_id,d.coordinator_config, d.runtime, d.run_limit, c.name_overridden,
           c.id AS actor_id, c.name AS actor_name, c.kind AS actor_kind,
           c.department_id AS actor_department_id,
           repo.id AS repository_id, repo.name AS repository_name,
           machine.id AS daemon_id, machine.name AS daemon_name,
           (SELECT count(*) FROM run r
            WHERE r.workspace_id = d.workspace_id AND r.department_id = d.id
              AND r.issue_key <> ''
              AND r.status IN ('starting', 'running', 'waiting_approval', 'canceling')
              AND (r.status <> 'canceling' OR r.started_at IS NOT NULL)) AS active_runs
    FROM department d
    JOIN actor c ON c.workspace_id = d.workspace_id AND c.id = d.coordinator_id
    JOIN repository repo ON repo.workspace_id = d.workspace_id AND repo.id = d.repository_id
    JOIN daemon machine ON machine.workspace_id = repo.workspace_id AND machine.id = repo.daemon_id
    WHERE d.workspace_id = ?1";

impl Scope {
    pub async fn list_departments(
        &mut self,
        query: DepartmentQuery,
    ) -> Result<Page<DepartmentView>, ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        let before = query.before.map(|id| id.to_string());
        let created_at: Option<i64> = match &before {
            Some(id) => Some(
                sqlx::query_scalar(
                    "SELECT created_at FROM department WHERE workspace_id = ? AND id = ?",
                )
                .bind(&self.workspace_id)
                .bind(id)
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let range = if before.is_some() {
            "AND (d.created_at, d.id) < (?2, ?3)"
        } else {
            ""
        };
        let rows = sqlx::query(&format!(
            "{DEPARTMENT} {range} ORDER BY d.created_at DESC, d.id DESC LIMIT ?4"
        ))
        .bind(&self.workspace_id)
        .bind(created_at)
        .bind(before)
        .bind(PAGE_SIZE + 1)
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(page(rows, department)?)
    }

    pub async fn department_detail(
        &mut self,
        id: Uuid,
        query: ThreadQuery,
    ) -> Result<DepartmentDetail, ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        let row = sqlx::query(&format!("{DEPARTMENT} AND d.id = ?2"))
            .bind(&self.workspace_id)
            .bind(id.to_string())
            .fetch_one(&mut *self.tx)
            .await?;
        let department = department(&row)?;
        let thread = self
            .thread(&department.id, None, row.try_get("home_id")?, query)
            .await?;
        let wakeup = "SELECT * FROM wakeup WHERE workspace_id=? AND department_id=? AND (outcome IS NULL)=? ORDER BY seq DESC LIMIT 1";
        let pending_wakeup = sqlx::query_as(wakeup)
            .bind(&self.workspace_id)
            .bind(&department.id)
            .bind(true)
            .fetch_optional(&mut *self.tx)
            .await?;
        let last_wakeup = sqlx::query_as(wakeup)
            .bind(&self.workspace_id)
            .bind(&department.id)
            .bind(false)
            .fetch_optional(&mut *self.tx)
            .await?;
        Ok(DepartmentDetail {
            department,
            thread,
            pending_wakeup,
            last_wakeup,
        })
    }

    pub async fn list_issues(&mut self, query: IssueQuery) -> Result<Page<IssueView>, ErrorCode> {
        let requested = query.department_id.map(|id| id.to_string());
        let department = match self.kind {
            ActorKind::Human => requested.as_deref(),
            ActorKind::Coordinator => {
                let own = self.department_id.as_deref().ok_or(ErrorCode::Forbidden)?;
                if requested.as_deref().is_some_and(|id| id != own) {
                    return Err(ErrorCode::NotFound);
                }
                Some(own)
            }
            _ => return Err(ErrorCode::Forbidden),
        };
        if let Some(id) = department {
            sqlx::query("SELECT 1 FROM department WHERE workspace_id = ? AND id = ?")
                .bind(&self.workspace_id)
                .bind(id)
                .fetch_one(&mut *self.tx)
                .await?;
        }
        let before = query.before.map(|id| id.to_string());
        let created_at: Option<i64> = match &before {
            Some(id) => Some(
                sqlx::query_scalar(&format!(
                    "SELECT created_at FROM issue WHERE {} AND id = ?3",
                    issue_scope(department)
                ))
                .bind(&self.workspace_id)
                .bind(department)
                .bind(id)
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let range = if before.is_some() {
            "AND (created_at, id) < (?3, ?4)"
        } else {
            ""
        };
        let selection = format!("{range} ORDER BY created_at DESC, id DESC LIMIT ?5");
        let rows = sqlx::query(&issue_query(department, &selection))
            .bind(&self.workspace_id)
            .bind(department)
            .bind(created_at)
            .bind(before)
            .bind(PAGE_SIZE + 1)
            .fetch_all(&mut *self.tx)
            .await?;
        Ok(page(rows, issue)?)
    }

    pub async fn candidates(
        &mut self,
        id: Uuid,
        query: super::CandidateQuery,
    ) -> Result<Page<IssueView>, ErrorCode> {
        if self.kind != ActorKind::Human {
            return Err(ErrorCode::Forbidden);
        }
        let id = id.to_string();
        sqlx::query("SELECT 1 FROM issue WHERE workspace_id = ? AND id = ?")
            .bind(&self.workspace_id)
            .bind(&id)
            .fetch_one(&mut *self.tx)
            .await?;
        let q = query.q.trim();
        if q.chars().count() > 240 || q.contains(char::is_control) {
            return Err(ErrorCode::InvalidInput);
        }
        let number = q.strip_prefix('#').unwrap_or(q).parse::<i64>().ok();
        let filter = "AND id <> ?2 AND id NOT IN (
            SELECT related_id FROM related_issue WHERE workspace_id = ?1 AND issue_id = ?2
        ) AND (number = ?3 OR instr(lower(title), lower(?4)) > 0)";
        let before = query.before.map(|value| value.to_string());
        let created_at: Option<i64> = match &before {
            Some(cursor) => Some(
                sqlx::query_scalar(&format!(
                    "SELECT created_at FROM issue WHERE workspace_id = ?1 {filter} AND id = ?5"
                ))
                .bind(&self.workspace_id)
                .bind(&id)
                .bind(number)
                .bind(q)
                .bind(cursor)
                .fetch_one(&mut *self.tx)
                .await?,
            ),
            None => None,
        };
        let range = if before.is_some() {
            "AND (created_at,id) < (?5,?6)"
        } else {
            ""
        };
        let selection = format!("{filter} {range} ORDER BY created_at DESC, id DESC LIMIT ?7");
        let rows = sqlx::query(&issue_query(None, &selection))
            .bind(&self.workspace_id)
            .bind(&id)
            .bind(number)
            .bind(q)
            .bind(created_at)
            .bind(before)
            .bind(PAGE_SIZE + 1)
            .fetch_all(&mut *self.tx)
            .await?;
        Ok(page(rows, issue)?)
    }

    pub async fn issue_detail(
        &mut self,
        id: Uuid,
        query: ThreadQuery,
    ) -> Result<IssueDetail, ErrorCode> {
        let id = id.to_string();
        let department = match self.kind {
            ActorKind::Human => None,
            ActorKind::Worker if self.issue_id.as_ref() != Some(&id) => {
                return Err(ErrorCode::NotFound);
            }
            ActorKind::Coordinator | ActorKind::Worker => {
                Some(self.department_id.as_deref().ok_or(ErrorCode::Forbidden)?)
            }
            ActorKind::System => return Err(ErrorCode::Forbidden),
        };
        let row = sqlx::query(&issue_query(department, "AND id = ?3"))
            .bind(&self.workspace_id)
            .bind(department)
            .bind(id)
            .fetch_one(&mut *self.tx)
            .await?;
        let issue = issue(&row)?;

        // Settings may have changed since the first attempt. The retained
        // worktree stays bound to the repository actually used for this issue.
        let detail = sqlx::query(
            "SELECT i.body, i.conversation_id, w.branch, repo.id AS repository_id,
                    repo.name AS repository_name, machine.id AS daemon_id, machine.name AS daemon_name
             FROM issue i
             JOIN department d ON d.workspace_id = i.workspace_id AND d.id = i.department_id
             LEFT JOIN worktree w ON w.workspace_id = i.workspace_id AND w.issue_id = i.id
             JOIN repository repo ON repo.workspace_id = i.workspace_id
               AND repo.id = coalesce(w.repository_id, d.repository_id)
             JOIN daemon machine ON machine.workspace_id = repo.workspace_id AND machine.id = repo.daemon_id
             WHERE i.workspace_id = ? AND i.department_id = ? AND i.id = ?",
        )
        .bind(&self.workspace_id)
        .bind(&issue.department_id)
        .bind(&issue.id)
        .fetch_one(&mut *self.tx)
        .await?;
        let mut thread = self
            .thread(
                &issue.department_id,
                Some(&issue.id),
                detail.try_get("conversation_id")?,
                query,
            )
            .await?;
        let (related, related_numbers) = if self.kind == ActorKind::Human {
            let rows = sqlx::query(&issue_query(
                None,
                "AND id IN (SELECT related_id FROM related_issue
                            WHERE workspace_id = ?1 AND issue_id = ?2)",
            ))
            .bind(&self.workspace_id)
            .bind(&issue.id)
            .fetch_all(&mut *self.tx)
            .await?;
            (Some(page(rows, self::issue)?.items), None)
        } else {
            // A relationship never widens the caller's read scope, even
            // through a title snapshot retained after removing the link.
            for event in &mut thread.activity.items {
                if matches!(event.action.as_str(), "relation_added" | "relation_removed") {
                    for value in event.before.iter_mut().chain(event.after.iter_mut()) {
                        if let Some(end) = value.find(' ') {
                            value.truncate(end);
                        }
                    }
                }
            }
            let numbers = crate::product::issues::related_numbers(
                &mut self.tx,
                &self.workspace_id,
                &issue.id,
            )
            .await?;
            (None, Some(numbers))
        };
        let known_labels = if self.kind == ActorKind::Human {
            Some(
                sqlx::query_scalar(
                    "SELECT name FROM label WHERE workspace_id = ? ORDER BY name_key",
                )
                .bind(&self.workspace_id)
                .fetch_all(&mut *self.tx)
                .await?,
            )
        } else {
            None
        };
        Ok(IssueDetail {
            labels: crate::product::issues::issue_labels(
                &mut self.tx,
                &self.workspace_id,
                &issue.id,
            )
            .await?,
            known_labels,
            related,
            related_numbers,
            issue,
            body: detail.try_get("body")?,
            repository: repository(&detail)?,
            branch: detail.try_get("branch")?,
            thread,
        })
    }
}

// Keep bind positions stable while omitting unused predicates so SQLite
// can seek against either the workspace or department ordering index.
fn issue_scope(department: Option<&str>) -> &'static str {
    if department.is_some() {
        "workspace_id = ?1 AND department_id = ?2"
    } else {
        "workspace_id = ?1"
    }
}

// Select the page before joining. A single indexed lookup per summary
// finds the latest attempt across all worker generations.
fn issue_query(department: Option<&str>, selection: &str) -> String {
    let scope = issue_scope(department);
    format!(
        "WITH selected AS (
             SELECT workspace_id, id, department_id, number, title, status, priority, opened_by,
                    run_id, initiated_by, origin_message_id, created_at, updated_at
             FROM issue
             WHERE {scope} {selection}
         )
         SELECT i.id, i.department_id, d.name AS department_name, i.number, i.title,
                i.status, i.priority, i.run_id, i.origin_message_id, i.created_at, i.updated_at,
                a.id AS actor_id, a.kind AS actor_kind, a.name AS actor_name,
                a.department_id AS actor_department_id, i.initiated_by, h.name AS initiator_name,
                w.id AS worker_id, w.name AS worker_name, {RUN_COLUMNS}
         FROM selected i
         JOIN department d ON d.workspace_id = i.workspace_id AND d.id = i.department_id
         JOIN actor a ON a.workspace_id = i.workspace_id AND a.id = i.opened_by
         JOIN actor h ON h.workspace_id = i.workspace_id AND h.id = i.initiated_by
         LEFT JOIN actor w ON w.workspace_id = i.workspace_id AND w.issue_id = i.id
           AND w.kind = 'worker' AND w.retired_at IS NULL
         LEFT JOIN run r ON r.workspace_id = i.workspace_id AND r.seq = (
             SELECT max(prior.seq) FROM run prior
             WHERE prior.workspace_id = i.workspace_id AND prior.issue_id = i.id
         )
         LEFT JOIN actor runner ON runner.workspace_id = r.workspace_id AND runner.id = r.actor_id
         LEFT JOIN actor human ON human.workspace_id = r.workspace_id AND human.id = r.initiated_by
         ORDER BY i.created_at DESC, i.id DESC"
    )
}

fn repository(row: &SqliteRow) -> sqlx::Result<RepositoryView> {
    Ok(RepositoryView {
        id: row.try_get("repository_id")?,
        name: row.try_get("repository_name")?,
        daemon_id: row.try_get("daemon_id")?,
        daemon_name: row.try_get("daemon_name")?,
    })
}

fn department(row: &SqliteRow) -> sqlx::Result<DepartmentView> {
    Ok(DepartmentView {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        coordinator: actor(row)?,
        coordinator_config: row
            .try_get::<Option<&str>, _>("coordinator_config")?
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
        name_overridden: row.try_get("name_overridden")?,
        repository: repository(row)?,
        runtime: row.try_get("runtime")?,
        run_limit: row.try_get("run_limit")?,
        active_runs: row.try_get("active_runs")?,
    })
}

fn issue(row: &SqliteRow) -> sqlx::Result<IssueView> {
    let worker = match row.try_get("worker_id")? {
        Some(id) => Some(ActorView {
            id,
            kind: ActorKind::Worker,
            name: row.try_get("worker_name")?,
            department_id: row.try_get("department_id")?,
        }),
        None => None,
    };
    let latest_run = match row.try_get::<Option<&str>, _>("attempt_id")? {
        Some(_) => Some(attempt(row)?),
        None => None,
    };
    Ok(IssueView {
        id: row.try_get("id")?,
        department_id: row.try_get("department_id")?,
        department_name: row.try_get("department_name")?,
        number: row.try_get("number")?,
        title: row.try_get("title")?,
        priority: row.try_get("priority")?,
        status: row.try_get("status")?,
        opened_by: actor(row)?,
        run_id: row.try_get("run_id")?,
        initiated_by: initiator(row)?,
        origin_message_id: row.try_get("origin_message_id")?,
        worker,
        latest_run,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}
