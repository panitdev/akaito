pub mod support;

use akaito_protocol::{Runtime, Secret, Server};
use akaito_server::{
    daemon::{Connection, machines::*},
    product::ErrorCode::{IdempotencyConflict, Internal, InvalidInput, Unauthorized},
};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use support::{TestWorkspace, database};
use uuid::Uuid;

async fn seed_code(pool: &SqlitePool, ws: &TestWorkspace, code: &str, expires: i64) {
    sqlx::query(
        "INSERT INTO pairing_code (workspace_id, code_hash, created_by, created_at, expires_at)
         VALUES (?, ?, ?, 1, ?)",
    )
    .bind(ws.workspace_id.to_string())
    .bind(Sha256::digest(code.as_bytes()).as_slice())
    .bind(ws.actor_id.to_string())
    .bind(expires)
    .execute(pool)
    .await
    .unwrap();
}

async fn machine(pool: &SqlitePool, ws: &TestWorkspace, code: &str) -> (Secret, Connection) {
    seed_code(pool, ws, code, i64::MAX).await;
    let Server::Paired {
        token,
        workspace_id,
        daemon_id,
    } = pair(pool, code, "노트북").await.unwrap()
    else {
        panic!("missing pairing");
    };
    assert_eq!(workspace_id, ws.workspace_id);
    let link = login(pool, &token, &[Runtime::Fake]).await.unwrap();
    assert_eq!(
        (link.workspace_id, link.daemon_id),
        (workspace_id, daemon_id)
    );
    (token, link)
}

#[tokio::test]
async fn only_one_pairing_can_commit_and_a_failed_insert_does_not_spend_the_code() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let code = "7KQ4-MX2P";
    seed_code(&pool, &ws, code, i64::MAX).await;
    seed_code(&pool, &ws, "AAAA-BBBB", 2).await;
    for invalid in ["AAAA-BBBB", "CCCC-DDDD"] {
        assert_eq!(pair(&pool, invalid, "PC").await.err(), Some(Unauthorized));
    }
    for name in ["", "   ", "desktop\n", &"한".repeat(121)] {
        assert_eq!(pair(&pool, code, name).await.err(), Some(InvalidInput));
    }
    for invalid in ["", "bad\tcode", &"A".repeat(65)] {
        assert_eq!(pair(&pool, invalid, "PC").await.err(), Some(InvalidInput));
    }
    sqlx::query(
        "CREATE TRIGGER fail_machine BEFORE INSERT ON daemon
         BEGIN SELECT RAISE(ABORT, 'private details'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(pair(&pool, code, "PC").await.err(), Some(Internal));
    sqlx::query("DROP TRIGGER fail_machine")
        .execute(&pool)
        .await
        .unwrap();

    let replies = tokio::join!(pair(&pool, code, "A"), pair(&pool, code, "B"));
    let paired = match replies {
        (Ok(success), Err(Unauthorized)) | (Err(Unauthorized), Ok(success)) => success,
        _ => panic!("exactly one machine must be paired"),
    };
    let Server::Paired {
        token,
        workspace_id,
        daemon_id,
    } = paired
    else {
        panic!("unexpected reply");
    };
    assert_eq!(workspace_id, ws.workspace_id);
    assert_eq!(pair(&pool, code, "C").await.err(), Some(Unauthorized));
    let stored: (i64, bool, bool, bool) = sqlx::query_as(
        "SELECT count(*), id = ?, credential_hash = ?, credential_hash <> ?
         FROM daemon WHERE workspace_id = ? AND paired_at IS NOT NULL",
    )
    .bind(daemon_id.to_string())
    .bind(Sha256::digest(token.0).as_slice())
    .bind(token.0.as_slice())
    .bind(workspace_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, (1, true, true, true));
}

#[tokio::test]
async fn replacement_login_fences_old_frames_and_disconnects() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let (token, old) = machine(&pool, &ws, "AAAA-BBBB").await;
    assert_eq!(login(&pool, &Secret([0; 32]), &[]).await, Err(Unauthorized));
    assert_eq!(
        login(&pool, &token, &[Runtime::Fake, Runtime::Fake]).await,
        Err(InvalidInput)
    );
    touch(&pool, old).await.unwrap();
    let current = login(&pool, &token, &[Runtime::Codex, Runtime::OpenCode])
        .await
        .unwrap();
    assert_ne!(old.connection_id, current.connection_id);
    sqlx::query("UPDATE daemon SET last_seen_at = 1 WHERE id = ?")
        .bind(current.daemon_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let repo = Uuid::new_v4();
    for stale in [
        old,
        Connection {
            workspace_id: Uuid::new_v4(),
            ..current
        },
        Connection {
            daemon_id: ws.daemon_id,
            ..current
        },
    ] {
        assert_eq!(touch(&pool, stale).await, Err(Unauthorized));
        assert_eq!(disconnect(&pool, stale).await, Err(Unauthorized));
        assert_eq!(
            register(&pool, stale, repo, "forged", None).await,
            Err(Unauthorized)
        );
    }
    let read = || {
        sqlx::query_as::<_, (i64, String, i64)>(
            "SELECT last_seen_at, runtimes, (SELECT count(*) FROM repository WHERE id = ?)
         FROM daemon WHERE connection_id = ?",
        )
        .bind(repo.to_string())
        .bind(current.connection_id.to_string())
        .fetch_one(&pool)
    };
    assert_eq!(
        read().await.unwrap(),
        (1, r#"["codex","opencode"]"#.into(), 0)
    );
    touch(&pool, current).await.unwrap();
    assert!(read().await.unwrap().0 > 1);
    disconnect(&pool, current).await.unwrap();
    assert_eq!(touch(&pool, current).await, Err(Unauthorized));
    assert_eq!(disconnect(&pool, current).await, Err(Unauthorized));
    let next = login(&pool, &token, &[]).await.unwrap();
    assert_ne!(current.connection_id, next.connection_id);
    assert_eq!(
        register(&pool, current, repo, "late", None).await,
        Err(Unauthorized)
    );
}

#[tokio::test]
async fn repository_registration_keeps_the_first_machine_binding_within_each_workspace() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let (_, first) = machine(&pool, &ws, "AAAA-BBBB").await;
    let (_, sibling) = machine(&pool, &ws, "BBBB-CCCC").await;
    let (_, foreign) = machine(&pool, &other, "CCCC-DDDD").await;
    let id = Uuid::new_v4();
    for (name, branch) in [
        (" ", None),
        ("\r", None),
        (&"a".repeat(121), None),
        ("name", Some("")),
        ("name", Some("bad\nbranch")),
        ("name", Some("한".repeat(1025).as_str())),
    ] {
        assert_eq!(
            register(&pool, first, id, name, branch).await,
            Err(InvalidInput)
        );
    }
    for _ in 0..2 {
        register(&pool, first, id, "old", None).await.unwrap();
    }
    register(&pool, first, id, "저장소", Some("개발/main"))
        .await
        .unwrap();
    register(&pool, foreign, id, "foreign", None).await.unwrap();
    assert_eq!(
        register(&pool, sibling, id, "takeover", Some("main")).await,
        Err(IdempotencyConflict)
    );
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT workspace_id, daemon_id, name, default_branch FROM repository WHERE id = ?
         ORDER BY name",
    )
    .bind(id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (
                other.workspace_id.to_string(),
                foreign.daemon_id.to_string(),
                "foreign".into(),
                None
            ),
            (
                ws.workspace_id.to_string(),
                first.daemon_id.to_string(),
                "저장소".into(),
                Some("개발/main".into())
            ),
        ]
    );
}
