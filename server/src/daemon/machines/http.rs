use axum::{
    Extension, Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response,
    routing::{get, post},
};
use pyratite::{Identity, IdentityId};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::{
    daemon::{
        api::{
            Empty, MachineStatus, MachineView, PAGE_SIZE, Page, PageQuery, PairingCode,
            RepositoryView, Revocation, mutation,
        },
        owner,
    },
    product::{
        ErrorCode,
        runs::{RunStatus, finish_run},
        scope::now_ms,
    },
};

pub(crate) fn routes() -> Router<SqlitePool> {
    Router::new()
        .route("/machines", get(machines))
        .route("/machines/{id}/repositories", get(repositories))
        .route("/pairing-codes", post(pairing_code))
        .route("/machines/{id}/revoke", post(revoke))
}

type Ids<T> = Result<Path<T>, PathRejection>;
type Params<T> = Result<Query<T>, QueryRejection>;

async fn machines(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<Uuid>,
    params: Params<PageQuery>,
) -> Result<Json<Page<MachineView>>, ErrorCode> {
    let Path(workspace) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut tx = pool.begin().await?;
    owner(&mut tx, identity.id, workspace).await?;
    let workspace = workspace.to_string();
    let before = query.before.map(|id| id.to_string());
    let paired_at: Option<i64> = match &before {
        Some(id) => Some(
            sqlx::query_scalar(
                "SELECT paired_at FROM daemon
                 WHERE workspace_id = ? AND id = ? AND paired_at IS NOT NULL",
            )
            .bind(&workspace)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?,
        ),
        None => None,
    };
    let rows = sqlx::query(
        "SELECT id, name, paired_at, last_seen_at, revoked_at, runtimes,
                connection_id IS NOT NULL AND last_seen_at IS NOT NULL
                    AND last_seen_at >= ?4 AS online
         FROM daemon WHERE workspace_id = ?1 AND paired_at IS NOT NULL
           AND (?2 IS NULL OR (paired_at, id) < (?2, ?3))
         ORDER BY paired_at DESC, id DESC LIMIT ?5",
    )
    .bind(&workspace)
    .bind(paired_at)
    .bind(before)
    .bind(now_ms() - 30_000)
    .bind(PAGE_SIZE + 1)
    .fetch_all(&mut *tx)
    .await?;
    let mut items = Vec::with_capacity(rows.len());
    let mut next_before = None;
    for row in rows {
        if items.len() == PAGE_SIZE as usize {
            next_before = items.last().map(|m: &MachineView| m.id.clone());
            break;
        }
        let id = row.try_get::<String, _>("id")?;
        let page = repository_page(&mut tx, &workspace, &id, None).await?;
        let revoked_at: Option<i64> = row.try_get("revoked_at")?;
        let status = if revoked_at.is_some() {
            MachineStatus::Revoked
        } else if row.try_get("online")? {
            MachineStatus::Online
        } else {
            MachineStatus::Offline
        };
        items.push(MachineView {
            id,
            name: row.try_get("name")?,
            paired_at: row.try_get("paired_at")?,
            last_seen_at: row.try_get("last_seen_at")?,
            revoked_at,
            status,
            runtimes: serde_json::from_str(row.try_get("runtimes")?)
                .map_err(|_| ErrorCode::Internal)?,
            repositories: page.items,
            repositories_next_before: page.next_before,
        });
    }
    Ok(Json(Page { items, next_before }))
}

async fn repositories(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    params: Params<PageQuery>,
) -> Result<Json<Page<RepositoryView>>, ErrorCode> {
    let Path((workspace, daemon)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut tx = pool.begin().await?;
    owner(&mut tx, identity.id, workspace).await?;
    let workspace = workspace.to_string();
    let daemon = daemon.to_string();
    sqlx::query("SELECT 1 FROM daemon WHERE workspace_id = ? AND id = ? AND paired_at IS NOT NULL")
        .bind(&workspace)
        .bind(&daemon)
        .fetch_one(&mut *tx)
        .await?;
    repository_page(&mut tx, &workspace, &daemon, query.before)
        .await
        .map(Json)
}

async fn repository_page(
    db: &mut SqliteConnection,
    workspace: &str,
    daemon: &str,
    before: Option<Uuid>,
) -> Result<Page<RepositoryView>, ErrorCode> {
    let before = before.map(|id| id.to_string());
    if let Some(id) = &before {
        sqlx::query("SELECT 1 FROM repository WHERE workspace_id = ? AND daemon_id = ? AND id = ?")
            .bind(workspace)
            .bind(daemon)
            .bind(id)
            .fetch_one(&mut *db)
            .await?;
    }
    let mut items = sqlx::query_as::<_, RepositoryView>(
        "SELECT id, name, default_branch FROM repository
         WHERE workspace_id = ?1 AND daemon_id = ?2 AND (?3 IS NULL OR id < ?3)
         ORDER BY id DESC LIMIT ?4",
    )
    .bind(workspace)
    .bind(daemon)
    .bind(before)
    .bind(PAGE_SIZE + 1)
    .fetch_all(db)
    .await?;
    let next_before = if items.len() > PAGE_SIZE as usize {
        items.pop();
        items.last().map(|r| r.id.clone())
    } else {
        None
    };
    Ok(Page { items, next_before })
}

async fn pairing_code(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<Uuid>,
    headers: HeaderMap,
    params: Params<Empty>,
    body: Result<Json<Empty>, JsonRejection>,
) -> response::Result<(StatusCode, Json<PairingCode>)> {
    mutation(&headers, &identity, params, body)?;
    let Path(workspace) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let code = issue_code(&pool, identity.id, workspace).await?;
    Ok((StatusCode::CREATED, Json(code)))
}

async fn issue_code(
    pool: &SqlitePool,
    identity: IdentityId,
    workspace: Uuid,
) -> Result<PairingCode, ErrorCode> {
    // Eight independent five-bit symbols per code. Draw enough for four
    // attempts before taking the SQLite write lock.
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| ErrorCode::Internal)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let actor = owner(&mut tx, identity, workspace).await?.to_string();
    let workspace = workspace.to_string();
    let now = now_ms();
    let expires_at = now + 600_000;
    // Collect expired digests even for inactive workspaces, with a
    // bounded amount of work under the writer lock.
    sqlx::query(
        "DELETE FROM pairing_code WHERE rowid IN (
             SELECT rowid FROM pairing_code WHERE expires_at <= ? ORDER BY expires_at LIMIT 64
         )",
    )
    .bind(now)
    .execute(&mut *tx)
    .await?;
    // Reserve superseded digests through expiry. Clamp the invalidation
    // marker to the code's lifetime, including expired codes outside this
    // batch, so a clock adjustment cannot revive them.
    sqlx::query(
        "UPDATE pairing_code SET used_at = min(expires_at - 1, max(created_at, ?))
         WHERE workspace_id = ? AND used_at IS NULL",
    )
    .bind(now)
    .bind(&workspace)
    .execute(&mut *tx)
    .await?;
    for bytes in random.as_chunks::<8>().0 {
        let mut code: String = bytes
            .iter()
            .map(|b| ALPHABET[(b & 31) as usize] as char)
            .collect();
        code.insert(4, '-');
        let inserted = sqlx::query(
            "INSERT INTO pairing_code (workspace_id, code_hash, created_by, created_at, expires_at)
             SELECT ?1, ?2, ?3, ?4, ?5
             WHERE NOT EXISTS (SELECT 1 FROM pairing_code WHERE code_hash = ?2)",
        )
        .bind(&workspace)
        .bind(Sha256::digest(code.as_bytes()).as_slice())
        .bind(&actor)
        .bind(now)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 1 {
            tx.commit().await?;
            return Ok(PairingCode { code, expires_at });
        }
    }
    Err(ErrorCode::Internal)
}

async fn revoke(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    headers: HeaderMap,
    params: Params<Empty>,
    body: Result<Json<Empty>, JsonRejection>,
) -> response::Result<Json<Revocation>> {
    mutation(&headers, &identity, params, body)?;
    let Path((workspace, daemon)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    Ok(Json(
        revoke_machine(&pool, identity.id, workspace, daemon).await?,
    ))
}

async fn revoke_machine(
    pool: &SqlitePool,
    identity: IdentityId,
    workspace: Uuid,
    daemon: Uuid,
) -> Result<Revocation, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let actor = owner(&mut tx, identity, workspace).await?.to_string();
    let workspace_id = workspace.to_string();
    let id = daemon.to_string();
    let revoked_at: Option<i64> = sqlx::query_scalar(
        "SELECT revoked_at FROM daemon WHERE workspace_id = ? AND id = ? AND paired_at IS NOT NULL",
    )
    .bind(&workspace_id)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    if let Some(revoked_at) = revoked_at {
        return Ok(Revocation { id, revoked_at });
    }
    let revoked_at = now_ms();
    sqlx::query(
        "UPDATE daemon SET credential_hash = NULL, connection_id = NULL, revoked_at = ?
         WHERE workspace_id = ? AND id = ?",
    )
    .bind(revoked_at)
    .bind(&workspace_id)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE approval
         SET decision = CASE WHEN expires_at <= ?1 THEN 'expired' ELSE 'canceled' END,
             decided_at = min(expires_at, ?1)
         WHERE workspace_id = ?2 AND decision IS NULL AND EXISTS (
             SELECT 1 FROM run WHERE workspace_id = ?2 AND daemon_id = ?3 AND id = approval.run_id)",
    )
    .bind(revoked_at)
    .bind(&workspace_id)
    .bind(&id)
    .execute(&mut *tx)
    .await?;

    // Only a durable Start with a null acknowledgement proves that the
    // daemon never received launch authority. Keep an uncertain writer's
    // checkout and session reserved, including when a stop was pending.
    let mut after = 0;
    loop {
        let runs: Vec<(i64, String, bool)> = sqlx::query_as(
            "SELECT r.seq, r.id, c.id IS NOT NULL AND c.acked_at IS NULL
             FROM run r LEFT JOIN command c ON c.workspace_id = r.workspace_id
               AND c.run_id = r.id AND c.daemon_id = r.daemon_id AND c.kind = 'start'
             WHERE r.workspace_id = ? AND r.daemon_id = ? AND r.seq > ?
               AND r.status IN ('queued','starting','running','waiting_approval','canceling')
             ORDER BY r.seq LIMIT ?",
        )
        .bind(&workspace_id)
        .bind(&id)
        .bind(after)
        .bind(PAGE_SIZE)
        .fetch_all(&mut *tx)
        .await?;
        if runs.is_empty() {
            break;
        }
        for (seq, run, unlaunched) in runs {
            after = seq;
            // Attribute the human action before the run changes state.
            // Human actions leave run_id null and store the target in after.
            sqlx::query(
                "INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id,
                     initiated_by, action, before, after, created_at)
                 SELECT workspace_id, ?1, department_id, issue_id, ?2,
                        ?2, 'machine_revoked', status, id, ?3
                 FROM run WHERE workspace_id = ?4 AND daemon_id = ?5 AND id = ?6",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(&actor)
            .bind(revoked_at)
            .bind(&workspace_id)
            .bind(&id)
            .bind(&run)
            .execute(&mut *tx)
            .await?;
            let outcome = if unlaunched {
                sqlx::query(
                    "UPDATE run SET status = 'canceling'
                     WHERE workspace_id = ? AND daemon_id = ? AND id = ?",
                )
                .bind(&workspace_id)
                .bind(&id)
                .bind(&run)
                .execute(&mut *tx)
                .await?;
                RunStatus::Canceled
            } else {
                RunStatus::Unknown
            };
            let run_id = run.parse().map_err(|_| ErrorCode::Internal)?;
            finish_run(&mut tx, workspace, daemon, run_id, outcome, None, "").await?;
        }
    }
    tx.commit().await?;
    Ok(Revocation { id, revoked_at })
}
