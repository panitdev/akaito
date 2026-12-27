use super::*;

use akaito_protocol::Secret;
use axum::serve::Listener;
use futures_util::StreamExt;
use std::future::pending;
use tokio::io::{AsyncReadExt, DuplexStream, duplex};
use tokio_tungstenite::{client_async, tungstenite::Message as Frame};
use uuid::Uuid;

struct SingleConnection(Option<DuplexStream>);

impl Listener for SingleConnection {
    type Io = DuplexStream;
    type Addr = ();

    async fn accept(&mut self) -> (DuplexStream, ()) {
        match self.0.take() {
            Some(stream) => (stream, ()),
            None => pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_stalled_welcome_is_never_flushed_after_disconnect() {
    stall_response(false).await;
}

#[tokio::test]
async fn a_stalled_sync_reply_releases_database_access_for_other_links() {
    stall_response(true).await;
}

async fn stall_response(sync: bool) {
    let root = tempfile::tempdir().unwrap();
    let pool = crate::open_database(root.path().join("app.db"))
        .await
        .unwrap();
    let workspace = Uuid::new_v4();
    let daemon = Uuid::new_v4();
    let token = Secret([17; 32]);
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(&format!(
        "INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
         VALUES ('{workspace}', 'identity', 'Test', 'owner', 'system');
         INSERT INTO actor (workspace_id, id, kind, name, name_key)
         VALUES ('{workspace}', 'owner', 'human', 'Owner', 'owner'),
                ('{workspace}', 'system', 'system', 'System', 'system');"
    ))
    .execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO daemon (workspace_id, id, name, paired_at, credential_hash)
         VALUES (?, ?, 'Test machine', 1, ?)",
    )
    .bind(workspace.to_string())
    .bind(daemon.to_string())
    .bind(crate::product::scope::credential_hash(&token.0).as_slice())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Only eight bytes can reach the wire until we start reading again.
    // Wait for login and generation cleanup before releasing backpressure.
    let (client, server) = duplex(8);
    let listener = SingleConnection(Some(server));
    let links = Arc::new(Links {
        _instance: tempfile::tempfile().unwrap(),
        database: AsyncMutex::new(pool.clone()),
        slots: Arc::new(Semaphore::new(MAX_LINKS)),
        attempts: Mutex::new(VecDeque::new()),
    });
    let app = Router::new()
        .route(LINK_PATH, get(upgrade))
        .with_state(links.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    timeout(Duration::from_secs(5), async {
        let (mut socket, _) = client_async(format!("ws://localhost{LINK_PATH}"), client)
            .await
            .unwrap();
        let login = Client::Login {
            token,
            runtimes: vec![],
        };
        socket
            .send(Frame::text(login.encode().unwrap()))
            .await
            .unwrap();
        if sync {
            let Some(Ok(Frame::Text(welcome))) = socket.next().await else {
                panic!("expected welcome")
            };
            assert!(matches!(
                Server::decode(&welcome),
                Ok(Server::Welcome { .. })
            ));
            assert!(links.database.try_lock().is_ok());
            let sync = Client::Sync {
                local: vec![],
                after: None,
            };
            socket
                .send(Frame::text(sync.encode().unwrap()))
                .await
                .unwrap();
            // The first byte proves dispatch completed, and the remaining
            // frame cannot fit. Another link must still be able to write.
            assert_eq!(socket.get_mut().read_u8().await.unwrap(), 0x81);
            assert!(links.database.try_lock().is_ok());
        }
        while !sqlx::query_scalar::<_, bool>(
            "SELECT last_seen_at IS NOT NULL AND connection_id IS NULL FROM daemon",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let mut bytes = Vec::new();
        socket.get_mut().read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes.len(), 8);
    })
    .await
    .unwrap();
    task.abort();
}
