//! The link supplies protocol fields only. Workspace and machine IDs come
//! from consuming a pairing code or authenticating a machine credential.
mod http;
pub(crate) use http::routes;

use akaito_protocol::{Client, Runtime, Secret, Server};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use uuid::Uuid;

use super::Connection;
use crate::product::{
    ErrorCode,
    scope::{credential_hash, now_ms},
};

pub async fn pair(pool: &SqlitePool, code: &str, name: &str) -> Result<Server, ErrorCode> {
    Client::Pair {
        code: code.to_owned(),
        name: name.to_owned(),
    }
    .validate()
    .map_err(|_| ErrorCode::InvalidInput)?;

    let daemon_id = Uuid::new_v4();
    let mut token = Secret([0; 32]);
    getrandom::fill(&mut token.0).map_err(|_| ErrorCode::Internal)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let now = now_ms();
    let workspace_id: String = sqlx::query_scalar(
        "UPDATE pairing_code SET used_at = ?1
         WHERE code_hash = ?2 AND used_at IS NULL AND created_at <= ?1 AND ?1 < expires_at
         RETURNING workspace_id",
    )
    .bind(now)
    .bind(Sha256::digest(code.as_bytes()).as_slice())
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ErrorCode::Unauthorized)?;
    sqlx::query(
        "INSERT INTO daemon (workspace_id, id, name, paired_at, credential_hash)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&workspace_id)
    .bind(daemon_id.to_string())
    .bind(name)
    .bind(now)
    .bind(credential_hash(&token.0).as_slice())
    .execute(&mut *tx)
    .await?;
    let workspace_id = workspace_id.parse().map_err(|_| ErrorCode::Internal)?;
    tx.commit().await?;
    Ok(Server::Paired {
        workspace_id,
        daemon_id,
        token,
    })
}

pub async fn login(
    pool: &SqlitePool,
    token: &Secret,
    runtimes: &[Runtime],
) -> Result<Connection, ErrorCode> {
    Client::Login {
        token: token.clone(),
        runtimes: runtimes.to_vec(),
    }
    .validate()
    .map_err(|_| ErrorCode::InvalidInput)?;
    let advertised = serde_json::to_string(runtimes).map_err(|_| ErrorCode::Internal)?;
    let connection_id = Uuid::new_v4();
    let (workspace, daemon): (String, String) = sqlx::query_as(
        "UPDATE daemon SET connection_id = ?, last_seen_at = ?, runtimes = ?
         WHERE credential_hash = ? AND paired_at IS NOT NULL AND revoked_at IS NULL
         RETURNING workspace_id, id",
    )
    .bind(connection_id.to_string())
    .bind(now_ms())
    .bind(advertised)
    .bind(credential_hash(&token.0).as_slice())
    .fetch_optional(pool)
    .await?
    .ok_or(ErrorCode::Unauthorized)?;
    Ok(Connection {
        workspace_id: workspace.parse().map_err(|_| ErrorCode::Internal)?,
        daemon_id: daemon.parse().map_err(|_| ErrorCode::Internal)?,
        connection_id,
    })
}

pub async fn register(
    pool: &SqlitePool,
    connection: Connection,
    repository_id: Uuid,
    name: &str,
    default_branch: Option<&str>,
) -> Result<(), ErrorCode> {
    Client::Register {
        repository_id,
        name: name.to_owned(),
        default_branch: default_branch.map(str::to_owned),
    }
    .validate()
    .map_err(|_| ErrorCode::InvalidInput)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    connection.check(&mut tx).await?;
    let result = sqlx::query(
        "INSERT INTO repository (workspace_id, id, daemon_id, name, default_branch)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (workspace_id, id) DO UPDATE
             SET name = excluded.name, default_branch = excluded.default_branch
             WHERE repository.daemon_id = excluded.daemon_id",
    )
    .bind(connection.workspace_id.to_string())
    .bind(repository_id.to_string())
    .bind(connection.daemon_id.to_string())
    .bind(name)
    .bind(default_branch)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ErrorCode::IdempotencyConflict);
    }
    tx.commit().await?;
    Ok(())
}

pub async fn touch(pool: &SqlitePool, connection: Connection) -> Result<(), ErrorCode> {
    presence(pool, connection, true).await
}

pub async fn disconnect(pool: &SqlitePool, connection: Connection) -> Result<(), ErrorCode> {
    presence(pool, connection, false).await
}

// An old socket can outlive its replacement. Neither a delayed heartbeat
// nor its cleanup may update the new socket's presence.
async fn presence(
    pool: &SqlitePool,
    connection: Connection,
    online: bool,
) -> Result<(), ErrorCode> {
    let result = sqlx::query(
        "UPDATE daemon SET connection_id = CASE WHEN ?1 THEN connection_id END,
             last_seen_at = CASE WHEN ?1 THEN ?2 ELSE last_seen_at END
         WHERE workspace_id = ?3 AND id = ?4 AND connection_id = ?5
           AND paired_at IS NOT NULL AND credential_hash IS NOT NULL AND revoked_at IS NULL",
    )
    .bind(online)
    .bind(now_ms())
    .bind(connection.workspace_id.to_string())
    .bind(connection.daemon_id.to_string())
    .bind(connection.connection_id.to_string())
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ErrorCode::Unauthorized);
    }
    Ok(())
}
