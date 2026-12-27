use akaito_protocol::RuntimeEvent;
use axum::{
    Extension, Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
    response,
    routing::{get, post},
};
use pyratite::{Identity, IdentityId};
use sqlx::SqlitePool;
use uuid::Uuid;

use super::{
    ApprovalQuery, ApprovalView, Decision, DecisionInput, Empty, EventPage, EventView, EventsQuery,
    PAGE_SIZE, Page, RecordedDecision, mutation,
};
use crate::{
    daemon::{events::expire_pending, owner},
    product::{ErrorCode, scope::now_ms},
};

pub(crate) fn routes() -> Router<SqlitePool> {
    Router::new()
        .route("/runs/{id}/events", get(events))
        .route("/approvals", get(approvals))
        .route("/approvals/{id}/decision", post(decision))
}

type Ids<T> = Result<Path<T>, PathRejection>;
type Params<T> = Result<Query<T>, QueryRejection>;

async fn events(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    params: Params<EventsQuery>,
) -> Result<Json<EventPage>, ErrorCode> {
    let Path((workspace, run)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(EventsQuery { after }) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut tx = pool.begin().await?;
    owner(&mut tx, identity.id, workspace).await?;
    let workspace = workspace.to_string();
    let run = run.to_string();
    let through: i64 = sqlx::query_scalar(
        "SELECT event_cursor FROM run WHERE workspace_id = ? AND id = ? AND event_cursor >= ?",
    )
    .bind(&workspace)
    .bind(&run)
    .bind(after)
    .fetch_one(&mut *tx)
    .await?;
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT seq, created_at, payload FROM run_event
         WHERE workspace_id = ? AND run_id = ? AND seq > ? AND seq <= ?
         ORDER BY seq LIMIT ?",
    )
    .bind(workspace)
    .bind(run)
    .bind(after)
    .bind(through)
    .bind(PAGE_SIZE)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut next_after = after;
    let mut items = Vec::with_capacity(rows.len());
    for (seq, created_at, payload) in rows {
        let event: RuntimeEvent =
            serde_json::from_str(&payload).map_err(|_| ErrorCode::Internal)?;
        event.validate().map_err(|_| ErrorCode::Internal)?;
        items.push(EventView {
            seq,
            created_at,
            event: event.into(),
        });
        next_after = seq;
    }
    Ok(Json(EventPage { items, next_after }))
}

const FIELDS: &str = "
    a.id, a.run_id, r.issue_id, r.department_id, r.actor_id, a.kind, a.summary,
    a.created_at, a.expires_at, a.decision, a.decided_by, a.decided_at, a.withdrawn_at, a.responded_at, a.allowed";

const APPROVALS: &str = "
    FROM approval a JOIN run r ON r.workspace_id = a.workspace_id AND r.id = a.run_id
    WHERE a.workspace_id = ?1";

// The owner can decide while the machine is offline. Delivery will
// require a fresh check of the deadline and the run's authority.
const WAITING: &str = "
    r.status = 'waiting_approval' AND r.ended_at IS NULL AND r.credential_hash IS NOT NULL";

async fn approvals(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<Uuid>,
    params: Params<ApprovalQuery>,
) -> Result<Json<Page<ApprovalView>>, ErrorCode> {
    let Path(workspace) = path.map_err(|_| ErrorCode::InvalidInput)?;
    let Query(query) = params.map_err(|_| ErrorCode::InvalidInput)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    owner(&mut tx, identity.id, workspace).await?;
    let workspace_id = workspace.to_string();
    let run = query.run_id.map(|id| id.to_string());
    if let Some(id) = &run {
        sqlx::query("SELECT 1 FROM run WHERE workspace_id = ? AND id = ?")
            .bind(&workspace_id)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    }
    let now = now_ms();
    expire_pending(&mut tx, workspace, None, now).await?;

    // Resolve the cursor under the exact same filter as the page. An
    // approval can leave the inbox between requests but remains in history.
    let scope = if run.is_some() {
        format!("{APPROVALS} AND a.run_id = ?2")
    } else {
        format!("{APPROVALS} AND a.decision IS NULL AND a.expires_at > ?3 AND {WAITING}")
    };
    let before = query.before.map(|id| id.to_string());
    let created_at: Option<i64> = if let Some(id) = &before {
        let cursor = sqlx::query_scalar(&format!("SELECT a.created_at {scope} AND a.id = ?4"))
            .bind(&workspace_id)
            .bind(&run)
            .bind(now)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        if cursor.is_none() {
            tx.commit().await?;
            return Err(ErrorCode::NotFound);
        }
        cursor
    } else {
        None
    };
    let mut items = sqlx::query_as::<_, ApprovalView>(&format!(
        "SELECT {FIELDS} {scope} AND (?4 IS NULL OR (a.created_at, a.id) < (?4, ?5))
         ORDER BY a.created_at DESC, a.id DESC LIMIT ?6"
    ))
    .bind(workspace_id)
    .bind(run)
    .bind(now)
    .bind(created_at)
    .bind(before)
    .bind(PAGE_SIZE + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let next_before = if items.len() > PAGE_SIZE as usize {
        items.pop();
        items.last().map(|item| item.id.clone())
    } else {
        None
    };
    Ok(Json(Page { items, next_before }))
}

async fn decision(
    Extension(identity): Extension<Identity>,
    State(pool): State<SqlitePool>,
    path: Ids<(Uuid, Uuid)>,
    headers: HeaderMap,
    params: Params<Empty>,
    body: Result<Json<DecisionInput>, JsonRejection>,
) -> response::Result<Json<ApprovalView>> {
    let input = mutation(&headers, &identity, params, body)?;
    let Path((workspace, id)) = path.map_err(|_| ErrorCode::InvalidInput)?;
    Ok(Json(
        decide(&pool, identity.id, workspace, id, input.decision).await?,
    ))
}

async fn decide(
    pool: &SqlitePool,
    identity: IdentityId,
    workspace: Uuid,
    id: Uuid,
    decision: Decision,
) -> Result<ApprovalView, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let actor = owner(&mut tx, identity, workspace).await?.to_string();
    let now = now_ms();
    expire_pending(&mut tx, workspace, None, now).await?;
    let workspace = workspace.to_string();
    let id = id.to_string();
    let requested = match decision {
        Decision::AllowOnce => RecordedDecision::AllowOnce,
        Decision::Deny => RecordedDecision::Deny,
    };
    sqlx::query(&format!(
        "UPDATE approval SET decision = ?3, decided_by = ?4, decided_at = ?5
         WHERE workspace_id = ?1 AND id = ?2 AND decision IS NULL AND expires_at > ?5
           AND EXISTS (
               SELECT 1 FROM run r WHERE r.workspace_id = ?1 AND r.id = approval.run_id
                 AND {WAITING}
           )"
    ))
    .bind(&workspace)
    .bind(&id)
    .bind(requested)
    .bind(&actor)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let approval: ApprovalView =
        sqlx::query_as(&format!("SELECT {FIELDS} {APPROVALS} AND a.id = ?2"))
            .bind(workspace)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    // Keep an automatic expiry even when the submitted decision conflicts.
    // Replays of a human decision return the current receipt after closure.
    tx.commit().await?;
    if approval.decision != Some(requested) || approval.decided_by.as_ref() != Some(&actor) {
        return Err(ErrorCode::IdempotencyConflict);
    }
    Ok(approval)
}
