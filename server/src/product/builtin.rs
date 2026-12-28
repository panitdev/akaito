//! The instance lock gives this process exclusive ownership of builtin runs.
//! Queued work survives restart. Claimed work never goes back in the queue.
mod keys;
mod turn;
mod wakeup;
pub(crate) use keys::{Keys, routes};
pub(crate) use wakeup::queue;

use super::{
    ErrorCode,
    departments::Coordinator,
    runs::{self, RunStatus},
    scope::{RunCredential, credential_hash, now_ms},
};
use akaito_protocol::{Outcome, RuntimeEvent};
use futures_util::{StreamExt, stream::FuturesUnordered};
use sqlx::{Row, SqliteConnection, SqlitePool};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

pub(crate) struct Executor(tokio::task::JoinHandle<()>);
impl Drop for Executor {
    fn drop(&mut self) {
        self.0.abort()
    }
}

pub(crate) async fn start(pool: SqlitePool, keys: Keys) -> Result<Arc<Executor>, ErrorCode> {
    let boot = now_ms();
    recover(&pool).await?;
    let task = tokio::spawn(async move {
        let mut jobs = FuturesUnordered::new();
        let mut tick = tokio::time::interval(Duration::from_millis(200));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = jobs.next(), if !jobs.is_empty() => {},
                _ = tick.tick() => {
                    if let Ok(Some(job)) = poll(&pool, boot, keys.enabled(), jobs.len() < 8).await {
                        jobs.push(job.execute(&pool, &keys));
                    }
                }
            }
        }
    });
    Ok(Arc::new(Executor(task)))
}

// Keep idle instances out of the SQLite writer queue. This read is only
// a hint. Each operation rechecks its predicate under the write lock.
async fn poll(
    pool: &SqlitePool,
    boot: i64,
    enabled: bool,
    capacity: bool,
) -> Result<Option<Job>, ErrorCode> {
    let (pending, stopping, queued): (bool, bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM wakeup WHERE outcome IS NULL),
                EXISTS(SELECT 1 FROM run WHERE builtin AND ended_at IS NULL AND status='canceling' AND started_at IS NULL),
                EXISTS(SELECT 1 FROM run WHERE builtin AND ended_at IS NULL AND status='queued')",
    )
    .fetch_one(pool)
    .await?;
    if stopping {
        cancel_queued(pool).await?;
    }
    if pending {
        wakeup::scan(pool, now_ms(), enabled).await?;
    }
    if capacity && (queued || pending) {
        return claim(pool, boot).await;
    }
    Ok(None)
}

struct Job {
    workspace: Uuid,
    id: Uuid,
    home: String,
    credential: RunCredential,
    config: Coordinator,
}

async fn claim(pool: &SqlitePool, boot: i64) -> Result<Option<Job>, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some(row) = sqlx::query(
        "SELECT r.workspace_id,r.id,r.coordinator_config,s.conversation_id
        FROM run r JOIN runtime_session s ON s.workspace_id=r.workspace_id AND s.id=r.session_id
        WHERE r.builtin AND r.ended_at IS NULL AND r.status='queued'
         AND NOT EXISTS(SELECT 1 FROM run busy WHERE busy.workspace_id=r.workspace_id AND busy.builtin
             AND busy.ended_at IS NULL AND busy.status IN ('running','canceling'))
        ORDER BY r.seq LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    let w: &str = row.try_get("workspace_id")?;
    let r: &str = row.try_get("id")?;
    let workspace = w.parse().map_err(|_| ErrorCode::Internal)?;
    let id = r.parse().map_err(|_| ErrorCode::Internal)?;
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|_| ErrorCode::Internal)?;
    let job = Job {
        workspace,
        id,
        home: row.try_get("conversation_id")?,
        credential: RunCredential::builtin(workspace, id, secret, boot),
        config: serde_json::from_str(row.try_get("coordinator_config")?)
            .map_err(|_| ErrorCode::Internal)?,
    };
    let now = now_ms();
    sqlx::query(
        "UPDATE run SET status='running',credential_hash=?,started_at=? WHERE workspace_id=? AND id=?",
    )
    .bind(credential_hash(&secret).as_slice())
    .bind(now)
    .bind(w)
    .bind(r)
    .execute(&mut *tx)
    .await?;
    runs::lifecycle::status_activity(&mut tx, w, r, "run_started", RunStatus::Queued, now).await?;
    tx.commit().await?;
    Ok(Some(job))
}

async fn record(
    db: &mut SqliteConnection,
    w: Uuid,
    r: Uuid,
    event: RuntimeEvent,
    continues: bool,
) -> Result<(), ErrorCode> {
    event.validate().map_err(|_| ErrorCode::InvalidInput)?;
    let data = serde_json::to_string(&event).map_err(|_| ErrorCode::Internal)?;
    sqlx::query(
        "INSERT INTO run_event(workspace_id,run_id,seq,payload,created_at,turn_continues)
        SELECT workspace_id,id,event_cursor+1,?,?,? FROM run WHERE workspace_id=? AND id=? AND builtin",
    )
    .bind(data)
    .bind(now_ms())
    .bind(continues)
    .bind(w.to_string())
    .bind(r.to_string())
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE run SET event_cursor=event_cursor+1 WHERE workspace_id=? AND id=? AND builtin",
    )
    .bind(w.to_string())
    .bind(r.to_string())
    .execute(db)
    .await?;
    Ok(())
}

async fn recover(pool: &SqlitePool) -> Result<(), ErrorCode> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT workspace_id,id FROM run WHERE builtin AND ended_at IS NULL AND status IN ('running','starting','canceling')",
    )
    .fetch_all(pool)
    .await?;
    for (w, r) in rows {
        finish(
            pool,
            w.parse().map_err(|_| ErrorCode::Internal)?,
            r.parse().map_err(|_| ErrorCode::Internal)?,
            Outcome::Interrupted,
            "interrupted",
            "Interrupted. 실행이 중단되었습니다.",
        )
        .await?;
    }
    Ok(())
}

async fn finish(
    pool: &SqlitePool,
    w: Uuid,
    r: Uuid,
    mut outcome: Outcome,
    mut reason: &str,
    mut result: &str,
) -> Result<bool, ErrorCode> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some((status, home, admitted)) = sqlx::query_as::<_, (RunStatus, String, bool)>(
        "SELECT r.status,s.conversation_id,r.started_at IS NOT NULL FROM run r
         JOIN runtime_session s ON r.workspace_id=s.workspace_id AND s.id=r.session_id
         WHERE r.workspace_id=? AND r.id=? AND r.builtin AND r.ended_at IS NULL",
    )
    .bind(w.to_string())
    .bind(r.to_string())
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };
    if status == RunStatus::Canceling && (!admitted || outcome != Outcome::Interrupted) {
        outcome = Outcome::Canceled;
        reason = "canceled";
        result = "";
    }
    let more = outcome == Outcome::Succeeded
        && runs::next_prompt(&mut tx, &w.to_string(), &r.to_string(), &home).await?;
    let result = akaito_protocol::terminal_text(result);
    if !more {
        runs::finish_run(&mut tx, w, None, r, outcome.into(), Some(reason), &result).await?;
    }
    record(
        &mut tx,
        w,
        r,
        RuntimeEvent::TurnFinished {
            outcome,
            native_stop_reason: Some(reason.to_owned()),
            result,
        },
        more,
    )
    .await?;
    tx.commit().await?;
    Ok(more)
}

async fn cancel_queued(pool: &SqlitePool) -> Result<(), ErrorCode> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT workspace_id,id FROM run WHERE builtin AND ended_at IS NULL AND status='canceling' AND started_at IS NULL LIMIT 16",
    )
    .fetch_all(pool)
    .await?;
    for (w, r) in rows {
        finish(
            pool,
            w.parse().map_err(|_| ErrorCode::Internal)?,
            r.parse().map_err(|_| ErrorCode::Internal)?,
            Outcome::Canceled,
            "canceled",
            "",
        )
        .await?;
    }
    Ok(())
}
