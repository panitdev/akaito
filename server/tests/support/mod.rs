//! M1 SQL fixtures. Only the test transport can arrange a paired machine
//! or start a queued attempt without the daemon.

use akaito_server::{open_database, product::scope::RunCredential};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tempfile::{TempDir, tempdir};
use uuid::Uuid;

pub async fn database() -> (TempDir, SqlitePool) {
    let dir = tempdir().unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    (dir, pool)
}

pub struct TestWorkspace {
    pub identity: IdentityId,
    pub workspace_id: Uuid,
    pub actor_id: Uuid,
    pub daemon_id: Uuid,
    pub repository_id: Uuid,
}

impl TestWorkspace {
    pub async fn create(pool: &SqlitePool, identity: IdentityId) -> Self {
        let workspace_id = Uuid::new_v4();
        let actor_id = Uuid::new_v4();
        let system_id = Uuid::new_v4();
        let daemon_id = Uuid::new_v4();
        let repository_id = Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(&format!(
            "INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
             VALUES ('{workspace_id}', '{identity}', 'Studio', '{actor_id}', '{system_id}');
             INSERT INTO actor (workspace_id, id, kind, name, name_key) VALUES
               ('{workspace_id}', '{actor_id}', 'human', 'Mina', 'mina'),
               ('{workspace_id}', '{system_id}', 'system', 'Akaito', 'akaito');
             INSERT INTO daemon (workspace_id, id, name) VALUES ('{workspace_id}', '{daemon_id}', 'Desktop');
             INSERT INTO repository (workspace_id, id, daemon_id, name)
             VALUES ('{workspace_id}', '{repository_id}', '{daemon_id}', 'orders-api');"
        ))
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        Self {
            identity,
            workspace_id,
            actor_id,
            daemon_id,
            repository_id,
        }
    }

    pub async fn activate(
        &self,
        pool: &SqlitePool,
        run_id: Uuid,
        secret: [u8; 32],
    ) -> RunCredential {
        let result = sqlx::query(
            "UPDATE run SET status = 'running', started_at = created_at, credential_hash = ?
             WHERE workspace_id = ? AND daemon_id = ? AND id = ? AND status IN ('queued', 'starting')",
        )
        .bind(Sha256::digest(secret).as_slice())
        .bind(self.workspace_id.to_string())
        .bind(self.daemon_id.to_string())
        .bind(run_id.to_string())
        .execute(pool)
        .await
        .unwrap();
        assert_eq!(result.rows_affected(), 1);
        RunCredential::new(self.workspace_id, self.daemon_id, run_id, secret)
    }
}

pub struct Team {
    pub id: Uuid,
    pub home: Uuid,
    pub thread: Uuid,
    pub tree: Uuid,
    pub chat_session: Uuid,
    pub session: Uuid,
    pub origin: Uuid,
    pub issue: Uuid,
    pub coordinator_id: Uuid,
    pub worker_id: Uuid,
    pub coordinator_run: Uuid,
    pub worker_run: Uuid,
    pub coordinator: RunCredential,
    pub worker: RunCredential,
}

impl Team {
    pub async fn create(pool: &SqlitePool, ws: &TestWorkspace, seed: u8) -> Self {
        let TestWorkspace {
            workspace_id,
            actor_id,
            daemon_id,
            repository_id,
            ..
        } = ws;
        let id = Uuid::new_v4();
        let home = Uuid::new_v4();
        let origin = Uuid::new_v4();
        let coordinator_id = Uuid::new_v4();
        let worker_id = Uuid::new_v4();
        let coordinator_run = Uuid::new_v4();
        let worker_run = Uuid::new_v4();
        let chat_session = Uuid::new_v4();
        let session = Uuid::new_v4();
        let issue = Uuid::new_v4();
        let thread = Uuid::new_v4();
        let tree = Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(&format!(
            "INSERT INTO department (workspace_id, id, name, name_key, coordinator_id, home_id,
                                     repository_id, runtime, created_at)
             VALUES ('{workspace_id}', '{id}', '개발{seed}', '개발{seed}', '{coordinator_id}',
                     '{home}', '{repository_id}', 'fake', 1);
             INSERT INTO actor (workspace_id, id, kind, department_id, name, name_key)
             VALUES ('{workspace_id}', '{coordinator_id}', 'coordinator', '{id}', '개발{seed}', '개발{seed}');
             INSERT INTO conversation (workspace_id, id, department_id, kind, issue_id) VALUES
               ('{workspace_id}', '{home}', '{id}', 'home', NULL),
               ('{workspace_id}', '{thread}', '{id}', 'issue', '{issue}');
             INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body, created_at)
             VALUES ('{workspace_id}', '{origin}', '{home}', '{actor_id}', '{actor_id}', 'Fix', 2);
             INSERT INTO issue (workspace_id, id, department_id, number, title, body, opened_by,
                                initiated_by, conversation_id, created_at, updated_at)
             VALUES ('{workspace_id}', '{issue}', '{id}', 1, 'Fix', '', '{actor_id}', '{actor_id}', '{thread}', 3, 3);
             INSERT INTO actor (workspace_id, id, kind, department_id, issue_id, name, name_key)
             VALUES ('{workspace_id}', '{worker_id}', 'worker', '{id}', '{issue}', 'Tansy', 'tansy');
             INSERT INTO worktree (workspace_id, id, issue_id, repository_id)
             VALUES ('{workspace_id}', '{tree}', '{issue}', '{repository_id}');
             INSERT INTO runtime_session (workspace_id, id, department_id, issue_id, actor_id, conversation_id,
                                           repository_id, daemon_id, runtime) VALUES
               ('{workspace_id}', '{chat_session}', '{id}', NULL, '{coordinator_id}', '{home}',
                '{repository_id}', '{daemon_id}', 'fake'),
               ('{workspace_id}', '{session}', '{id}', '{issue}', '{worker_id}', '{thread}',
                '{repository_id}', '{daemon_id}', 'fake');
             INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id, repository_id,
                              worktree_id, initiated_by, origin_message_id, status, created_at) VALUES
               ('{workspace_id}', '{coordinator_run}', '{id}', NULL, '{coordinator_id}', '{chat_session}',
                '{daemon_id}', '{repository_id}', NULL, '{actor_id}', '{origin}', 'queued', 4),
               ('{workspace_id}', '{worker_run}', '{id}', '{issue}', '{worker_id}', '{session}',
                '{daemon_id}', '{repository_id}', '{tree}', '{actor_id}', NULL, 'queued', 5);"
        ))
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        // Predictable per-run secrets let tests forge transport coordinates in isolation.
        Self {
            id,
            home,
            thread,
            tree,
            chat_session,
            session,
            origin,
            issue,
            coordinator_id,
            worker_id,
            coordinator_run,
            worker_run,
            coordinator: ws
                .activate(
                    pool,
                    coordinator_run,
                    Sha256::digest(coordinator_run.as_bytes()).into(),
                )
                .await,
            worker: ws
                .activate(
                    pool,
                    worker_run,
                    Sha256::digest(worker_run.as_bytes()).into(),
                )
                .await,
        }
    }

    pub async fn add_issue(&self, pool: &SqlitePool, ws: &TestWorkspace, id: Uuid, number: i64) {
        let thread = Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query(
            "INSERT INTO conversation (workspace_id, id, department_id, kind, issue_id)
             VALUES (?, ?, ?, 'issue', ?)",
        )
        .bind(ws.workspace_id.to_string())
        .bind(thread.to_string())
        .bind(self.id.to_string())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO issue (workspace_id, id, department_id, number, title, body, opened_by, run_id,
                                initiated_by, conversation_id, origin_message_id, created_at, updated_at)
             SELECT workspace_id, ?, department_id, ?, 'Issue', '', actor_id, id, initiated_by, ?,
                    origin_message_id, 6, 6 FROM run WHERE workspace_id = ? AND id = ?",
        )
        .bind(id.to_string())
        .bind(number)
        .bind(thread.to_string())
        .bind(ws.workspace_id.to_string())
        .bind(self.coordinator_run.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
}
