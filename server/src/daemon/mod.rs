use pyratite::IdentityId;
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::product::ErrorCode;

pub mod api;
mod convert;
pub mod events;
pub(crate) mod link;
pub mod machines;
pub mod queue;

/// Assigned by the server after authenticating a daemon. Each new link
/// replaces the previous connection ID, even for the same machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    pub workspace_id: Uuid,
    pub daemon_id: Uuid,
    pub connection_id: Uuid,
}

impl Connection {
    /// Check inside the transaction that will read or change workspace data.
    pub async fn check(&self, db: &mut SqliteConnection) -> Result<(), ErrorCode> {
        sqlx::query(
            "SELECT 1 FROM daemon WHERE workspace_id = ? AND id = ? AND connection_id = ?
               AND paired_at IS NOT NULL AND credential_hash IS NOT NULL AND revoked_at IS NULL",
        )
        .bind(self.workspace_id.to_string())
        .bind(self.daemon_id.to_string())
        .bind(self.connection_id.to_string())
        .fetch_optional(db)
        .await?
        .ok_or(ErrorCode::Unauthorized)?;
        Ok(())
    }
}

/// Only M1 fixtures lack all pairing state. Disconnecting or revoking a
/// paired machine must never make the generation-free APIs available.
pub(crate) async fn is_unpaired(
    db: &mut SqliteConnection,
    workspace_id: Uuid,
    daemon_id: Uuid,
) -> Result<bool, ErrorCode> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM daemon WHERE workspace_id = ? AND id = ?
           AND paired_at IS NULL AND credential_hash IS NULL
           AND connection_id IS NULL AND revoked_at IS NULL)",
    )
    .bind(workspace_id.to_string())
    .bind(daemon_id.to_string())
    .fetch_one(db)
    .await?)
}

/// Resolve the verified Pyratite identity inside the caller's transaction.
pub async fn owner(
    db: &mut SqliteConnection,
    identity: IdentityId,
    workspace_id: Uuid,
) -> Result<Uuid, ErrorCode> {
    let actor: String = sqlx::query_scalar(
        "SELECT owner_actor_id FROM workspace WHERE workspace_id = ? AND owner_identity_id = ?",
    )
    .bind(workspace_id.to_string())
    .bind(identity.to_string())
    .fetch_one(db)
    .await?;
    actor.parse().map_err(|_| ErrorCode::Internal)
}
