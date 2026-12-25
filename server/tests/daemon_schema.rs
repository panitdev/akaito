use akaito_server::open_database;
use sqlx::{
    Connection, SqliteConnection, SqlitePool,
    error::ErrorKind::{self, CheckViolation, ForeignKeyViolation, UniqueViolation},
    migrate::Migrate,
    sqlite::SqliteConnectOptions,
};
use tempfile::{TempDir, tempdir};

// Two M1 workspaces of the same account. One run ID exists in both so
// duplicate checks and cursor tests must use the workspace, too.
const LEGACY: &str = "
    INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
    VALUES ('$', 'mina', '개발', '$owner', '$system');
    INSERT INTO actor (workspace_id, id, kind, name, name_key)
    VALUES ('$', '$owner', 'human', 'Mina', 'mina'), ('$', '$system', 'system', 'Akaito', 'akaito');
    INSERT INTO daemon (workspace_id, id, name) VALUES ('$', '$machine', 'Desktop');
    INSERT INTO repository (workspace_id, id, daemon_id, name)
    VALUES ('$', '$repo', '$machine', 'Server');
    INSERT INTO department
        (workspace_id, id, name, name_key, coordinator_id, home_id, repository_id, runtime, created_at)
    VALUES ('$', 'dept', '개발', '개발', 'lead', 'home', '$repo', 'fake', 1);
    INSERT INTO actor (workspace_id, id, kind, department_id, name, name_key)
    VALUES ('$', 'lead', 'coordinator', 'dept', '개발', '개발');
    INSERT INTO conversation (workspace_id, id, department_id, kind)
    VALUES ('$', 'home', 'dept', 'home');
    INSERT INTO runtime_session
        (workspace_id, id, department_id, actor_id, conversation_id, repository_id, daemon_id, runtime)
    VALUES ('$', 'chat', 'dept', 'lead', 'home', '$repo', '$machine', 'fake');
    INSERT INTO run (workspace_id, id, department_id, actor_id, session_id, daemon_id,
                     repository_id, initiated_by, status, credential_hash, created_at)
    VALUES ('$', 'shared', 'dept', 'lead', 'chat', '$machine', '$repo', '$owner', 'succeeded', NULL, 2),
           ('$', '$run', 'dept', 'lead', 'chat', '$machine', '$repo', '$owner', 'running',
            CAST(printf('%032s', '$') AS BLOB), 3);
    INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at)
    VALUES ('$', '$start', '$run', '$machine', 'start', 3);
";

async fn legacy_database() -> (TempDir, SqliteConnection) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .pragma("recursive_triggers", "ON");
    let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
    conn.ensure_migrations_table().await.unwrap();
    for migration in sqlx::migrate!().iter().filter(|m| m.version <= 3) {
        conn.apply(migration).await.unwrap();
    }
    let mut tx = conn.begin().await.unwrap();
    for workspace in ["a", "b"] {
        sqlx::raw_sql(&LEGACY.replace('$', workspace))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    (dir, conn)
}

async fn upgrade() -> (TempDir, SqlitePool) {
    let (dir, conn) = legacy_database().await;
    conn.close().await.unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    (dir, pool)
}

async fn rejects(pool: &SqlitePool, expected: ErrorKind, statements: &[&str]) {
    for sql in statements {
        let err = sqlx::query(sql).execute(pool).await.expect_err(sql);
        assert_eq!(
            err.as_database_error().unwrap().kind(),
            expected,
            "{sql}: {err}"
        );
    }
}

async fn trigger(pool: &SqlitePool, expected: &str, statements: &[&str]) {
    for sql in statements {
        let err = sqlx::query(sql).execute(pool).await.expect_err(sql);
        assert_eq!(
            err.as_database_error().unwrap().message(),
            expected,
            "{sql}"
        );
    }
}

#[tokio::test]
async fn upgrade_preserves_active_runs_and_does_not_pair_or_ack_on_their_behalf() {
    let (_dir, pool) = upgrade().await;
    let commands: Vec<String> = sqlx::query_scalar(
        "SELECT c.id FROM command c
         JOIN run r ON r.workspace_id=c.workspace_id AND r.id=c.run_id
         JOIN daemon d ON d.workspace_id=r.workspace_id AND d.id=r.daemon_id
         JOIN repository p ON p.workspace_id=d.workspace_id AND p.id=r.repository_id
         WHERE d.name='Desktop' AND d.connection_id IS NULL AND d.credential_hash IS NULL
           AND d.last_seen_at IS NULL AND d.paired_at IS NULL AND d.revoked_at IS NULL
           AND d.runtimes='[]' AND p.default_branch IS NULL AND p.name='Server'
           AND r.status='running' AND r.event_cursor=0
           AND r.credential_hash=CAST(printf('%032s', r.workspace_id) AS BLOB)
           AND c.payload IS NULL AND c.acked_at IS NULL ORDER BY c.seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(commands, ["astart", "bstart"]);
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
            .fetch_one(&pool)
            .await
            .unwrap(),
        "ok"
    );
}

#[tokio::test]
async fn pairing_codes_are_owner_scoped_unique_single_use_digests() {
    let (_dir, pool) = upgrade().await;
    let issue =
        "INSERT INTO pairing_code (workspace_id, code_hash, created_by, created_at, expires_at)
                 VALUES ('a', zeroblob(32), 'aowner', 10, 30)";
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            &issue.replace("aowner", "bowner"),
            &issue.replace("aowner", "asystem"),
            &issue.replace("aowner", "lead"),
        ],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[&issue.replace("(32)", "(31)"), &issue.replace("30", "10")],
    )
    .await;
    let plaintext = issue.replace("zeroblob(32)", "'01234567890123456789012345678901'");
    let error = sqlx::query(&plaintext).execute(&pool).await.unwrap_err();
    assert_eq!(error.as_database_error().unwrap().code().unwrap(), "3091"); // SQLITE_CONSTRAINT_DATATYPE
    sqlx::query(issue).execute(&pool).await.unwrap();
    let foreign = issue.replace("'a'", "'b'").replace("aowner", "bowner");
    let replace_foreign = foreign.replace("INSERT", "INSERT OR REPLACE");
    trigger(
        &pool,
        "immutable_pairing_code",
        &[&replace_foreign, &foreign, issue],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE pairing_code SET used_at=9",
            "UPDATE pairing_code SET used_at=30",
        ],
    )
    .await;
    for expected in [1, 0] {
        let result = sqlx::query(
            "UPDATE pairing_code SET used_at=20 WHERE workspace_id='a' AND created_by='aowner'
               AND code_hash=zeroblob(32) AND used_at IS NULL",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(result.rows_affected(), expected);
    }
    trigger(
        &pool,
        "immutable_pairing_code",
        &[
            &issue.replace("INSERT", "INSERT OR REPLACE"),
            &replace_foreign,
            "UPDATE pairing_code SET used_at=NULL",
            "UPDATE pairing_code SET used_at=25",
            "UPDATE pairing_code SET expires_at=40",
            "UPDATE pairing_code SET workspace_id='b', created_by='bowner'",
        ],
    )
    .await;
    let original: (String, String, i64) = sqlx::query_as(
        "SELECT workspace_id,created_by,used_at FROM pairing_code WHERE code_hash=zeroblob(32)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(original, ("a".into(), "aowner".into(), 20));
    sqlx::query("DELETE FROM pairing_code WHERE used_at IS NOT NULL")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn daemon_revocation_removes_authority_and_keeps_machine_and_repository_identity() {
    let (_dir, pool) = upgrade().await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE daemon SET credential_hash=zeroblob(31) WHERE id='amachine'",
            "UPDATE daemon SET connection_id='socket',paired_at=10 WHERE id='amachine'",
            "UPDATE daemon SET connection_id='socket',credential_hash=zeroblob(32) WHERE id='amachine'",
            "UPDATE daemon SET runtimes='{}'",
            "UPDATE daemon SET runtimes='[bad]'",
            "UPDATE daemon SET runtimes='[]'||char(0)||'extra'",
        ],
    )
    .await;
    sqlx::raw_sql(
        r#"UPDATE daemon SET paired_at=10, credential_hash=zeroblob(32), connection_id='first',
                             runtimes='["fake"]', last_seen_at=12 WHERE id='amachine';
           UPDATE daemon SET connection_id='second', last_seen_at=13 WHERE id='amachine';
           UPDATE repository SET default_branch='main' WHERE id='arepo';
           INSERT INTO daemon (workspace_id,id,name) VALUES ('a','spare','Laptop');"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    rejects(
        &pool,
        UniqueViolation,
        &["UPDATE daemon SET credential_hash=zeroblob(32),paired_at=10 WHERE id='bmachine'"],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE daemon SET revoked_at=15 WHERE id='amachine'",
            "UPDATE daemon SET revoked_at=15,credential_hash=NULL WHERE id='amachine'",
            "UPDATE daemon SET revoked_at=15,connection_id=NULL WHERE id='amachine'",
        ],
    )
    .await;
    sqlx::query(
        "UPDATE daemon SET revoked_at=15,credential_hash=NULL,connection_id=NULL WHERE id='amachine'",
    )
    .execute(&pool)
    .await
    .unwrap();
    rejects(
        &pool,
        CheckViolation,
        &["UPDATE daemon SET credential_hash=zeroblob(32) WHERE id='amachine'"],
    )
    .await;
    trigger(
        &pool,
        "immutable_daemon_identity",
        &[
            "UPDATE daemon SET revoked_at=NULL WHERE id='amachine'",
            "UPDATE daemon SET paired_at=16 WHERE id='amachine'",
            "UPDATE daemon SET workspace_id='b' WHERE id='spare'",
        ],
    )
    .await;
    trigger(
        &pool,
        "daemon_deletion_forbidden",
        &["INSERT OR REPLACE INTO daemon (workspace_id,id,name) VALUES ('a','amachine','new')"],
    )
    .await;
    trigger(
        &pool,
        "immutable_repository_binding",
        &["UPDATE repository SET daemon_id='spare' WHERE id='arepo'"],
    )
    .await;
    trigger(
        &pool,
        "repository_deletion_forbidden",
        &[
            "INSERT OR REPLACE INTO repository (workspace_id,id,daemon_id,name)
           VALUES ('a','arepo','spare','new')",
        ],
    )
    .await;
}

#[tokio::test]
async fn start_freezes_before_ack_and_stop_never_needs_a_payload() {
    let (dir, pool) = upgrade().await;
    trigger(
        &pool,
        "immutable_command",
        &[
            "UPDATE command SET run_id='shared' WHERE id='astart'",
            "UPDATE command SET workspace_id='b',run_id='shared',daemon_id='bmachine' WHERE id='astart'",
            "UPDATE command SET id='other' WHERE id='astart'",
            "UPDATE command SET rowid=20 WHERE id='astart'",
            "UPDATE command SET kind='stop' WHERE id='astart'",
            "UPDATE command SET created_at=10 WHERE id='astart'",
        ],
    )
    .await;
    sqlx::query(
        "INSERT INTO command (workspace_id,id,run_id,daemon_id,kind,created_at)
         VALUES ('a','stop','arun','amachine','stop',10)",
    )
    .execute(&pool)
    .await
    .unwrap();
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE command SET acked_at=10 WHERE id='astart'",
            "UPDATE command SET payload='[]' WHERE id='astart'",
            "UPDATE command SET payload='bad' WHERE id='astart'",
            "UPDATE command SET payload='{}'||char(0)||'bad' WHERE id='astart'",
            "UPDATE command SET payload='{}' WHERE id='stop'",
        ],
    )
    .await;
    sqlx::query(r#"UPDATE command SET payload='{"prompt":"개발"}' WHERE id='astart'"#)
        .execute(&pool)
        .await
        .unwrap();
    trigger(
        &pool,
        "immutable_command",
        &[
            "UPDATE command SET payload=NULL WHERE id='astart'",
            "UPDATE command SET payload='{}' WHERE id='astart'",
        ],
    )
    .await;
    sqlx::query("UPDATE command SET acked_at=11 WHERE workspace_id='a'")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let acked: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT id,payload FROM command WHERE workspace_id='a' AND acked_at=11 ORDER BY seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        acked,
        [
            ("astart".into(), Some(r#"{"prompt":"개발"}"#.into())),
            ("stop".into(), None),
        ]
    );
    trigger(
        &pool,
        "immutable_command",
        &[
            "UPDATE command SET acked_at=NULL WHERE id='astart'",
            "UPDATE command SET acked_at=12 WHERE id='stop'",
        ],
    )
    .await;
    trigger(
        &pool,
        "command_deletion_forbidden",
        &[
            "INSERT OR REPLACE INTO command (workspace_id,id,run_id,daemon_id,kind,created_at)
           VALUES ('a','replay','arun','amachine','start',10)",
        ],
    )
    .await;
}

#[tokio::test]
async fn replay_is_append_only_and_cursors_cannot_skip_a_gap_or_cross_workspace() {
    let (_dir, pool) = upgrade().await;
    let append = "INSERT INTO run_event (workspace_id,run_id,seq,payload,created_at)
                  VALUES ('a','shared',1,'{}',10)";
    rejects(
        &pool,
        ForeignKeyViolation,
        &[&append.replace("shared", "brun")],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            &append.replace(",1,", ",0,"),
            &append.replace("{}", "bad"),
            &append.replace("{}", "[]"),
            &append.replace("{}", "null"),
            &append.replace("{}", "{}'||char(0)||'bad"),
            "INSERT INTO run_event (workspace_id,run_id,seq,payload,created_at,turn_continues)
             VALUES ('a','shared',1,'{}',10,2)",
        ],
    )
    .await;
    sqlx::raw_sql(
        "INSERT INTO run_event (workspace_id,run_id,seq,payload,created_at,turn_continues)
         VALUES ('a','shared',2,'{}',20,1), ('b','shared',1,'{}',10,0), ('a','arun',1,'{}',10,0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    trigger(
        &pool,
        "invalid_initial_event_cursor",
        &["INSERT INTO run (workspace_id,id,department_id,actor_id,session_id,daemon_id,repository_id,
                           initiated_by,status,created_at,event_cursor)
           VALUES ('a','new','dept','lead','chat','amachine','arepo','aowner','succeeded',4,2)"],
    )
    .await;
    trigger(
        &pool,
        "noncontiguous_event_cursor",
        &[
            "UPDATE run SET event_cursor=1 WHERE workspace_id='a' AND id='shared'",
            "UPDATE run SET event_cursor=2 WHERE workspace_id='a' AND id='shared'",
        ],
    )
    .await;
    sqlx::query(append).execute(&pool).await.unwrap();
    rejects(&pool, UniqueViolation, &[append]).await;
    sqlx::raw_sql(
        "UPDATE run SET event_cursor=1 WHERE workspace_id='a' AND id='shared';
         UPDATE run SET event_cursor=2 WHERE workspace_id='a' AND id='shared';",
    )
    .execute(&pool)
    .await
    .unwrap();
    trigger(
        &pool,
        "noncontiguous_event_cursor",
        &[
            "UPDATE run SET event_cursor=1 WHERE workspace_id='a' AND id='shared'",
            "UPDATE run SET event_cursor=-1 WHERE workspace_id='a' AND id='shared'",
            "UPDATE OR REPLACE run SET event_cursor=NULL WHERE workspace_id='a' AND id='shared'",
        ],
    )
    .await;
    let cursor: i64 =
        sqlx::query_scalar("SELECT event_cursor FROM run WHERE workspace_id='a' AND id='shared'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(cursor, 2);
    trigger(
        &pool,
        "event_cursor_deletion_forbidden",
        &["INSERT OR REPLACE INTO run
             (workspace_id,id,department_id,actor_id,session_id,daemon_id,repository_id,
              initiated_by,status,created_at)
           VALUES ('a','shared','dept','lead','chat','amachine','arepo','aowner','succeeded',2)"],
    )
    .await;
    trigger(
        &pool,
        "run_event_is_append_only",
        &[
            "UPDATE run_event SET payload='{}'",
            "UPDATE run_event SET turn_continues=0",
            "DELETE FROM run_event",
            &append.replace("INSERT", "INSERT OR REPLACE"),
        ],
    )
    .await;
    let events: Vec<(String, i64, i64, bool)> = sqlx::query_as(
        "SELECT e.workspace_id,r.event_cursor,e.seq,e.turn_continues
         FROM run_event e JOIN run r ON r.workspace_id=e.workspace_id AND r.id=e.run_id
         WHERE e.run_id='shared' ORDER BY e.workspace_id,e.seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        events,
        [
            ("a".into(), 2, 1, false),
            ("a".into(), 2, 2, true),
            ("b".into(), 0, 1, false),
        ]
    );
}

const APPROVAL: &str = "INSERT INTO approval
    (workspace_id,id,run_id,native_id,kind,summary,created_at,expires_at)
    VALUES ('a','request','shared','native','command','실행',10,30)";

#[tokio::test]
async fn approval_is_bound_to_its_run_and_only_the_owner_can_decide_for_a_human() {
    let (_dir, pool) = upgrade().await;
    rejects(
        &pool,
        ForeignKeyViolation,
        &[&APPROVAL.replace("shared", "brun")],
    )
    .await;
    sqlx::query(APPROVAL).execute(&pool).await.unwrap();
    rejects(
        &pool,
        UniqueViolation,
        &[
            &APPROVAL.replace("request", "other"),
            &APPROVAL.replace("native'", "different'"),
        ],
    )
    .await;
    trigger(
        &pool,
        "immutable_approval",
        &[
            "UPDATE approval SET workspace_id='b'",
            "UPDATE approval SET id='new'",
            "UPDATE approval SET run_id='arun'",
            "UPDATE approval SET native_id='new'",
            "UPDATE approval SET kind='other'",
            "UPDATE approval SET summary='different request'",
            "UPDATE approval SET created_at=11",
            "UPDATE approval SET expires_at=40",
        ],
    )
    .await;
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            "UPDATE approval SET decision='allow_once',decided_at=20,decided_by='bowner'",
            "UPDATE approval SET decision='allow_once',decided_at=20,decided_by='lead'",
            "UPDATE approval SET decision='deny',decided_at=20,decided_by='asystem'",
        ],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE approval SET decision='allow_always',decided_at=20",
            "UPDATE approval SET decision='allow_once',decided_by='aowner'",
            "UPDATE approval SET decision='allow_once',decided_at=20",
            "UPDATE approval SET decision='deny',decided_at=20",
            "UPDATE approval SET decision='allow_once',decided_at=30,decided_by='aowner'",
            "UPDATE approval SET decision='expired',decided_at=29",
            "UPDATE approval SET decision='expired',decided_at=31,decided_by='aowner'",
            "UPDATE approval SET decision='canceled',decided_at=21,decided_by='aowner'",
            "UPDATE approval SET decided_by='aowner'",
            "UPDATE approval SET decided_at=20",
            "UPDATE approval SET responded_at=20",
            "UPDATE approval SET responded_at=20,allowed=0",
            "UPDATE approval SET responded_at=20,allowed=1",
        ],
    )
    .await;
    // The native ID may be reused by a different run or workspace.
    sqlx::query(&APPROVAL.replace("'a'", "'b'"))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        &APPROVAL
            .replace("request", "other")
            .replace("shared", "arun"),
    )
    .execute(&pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn decisions_survive_offline_expiry_and_acknowledgement_is_independent() {
    let (dir, pool) = upgrade().await;
    sqlx::query(APPROVAL).execute(&pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO approval (workspace_id,id,run_id,native_id,kind,summary,created_at,expires_at)
         VALUES ('a','late','arun','n1','command','late',40,30),
                ('a','stop','arun','n2','command','stop',10,30),
                ('a','deny','arun','n3','command','deny',10,30);
         UPDATE approval SET decision='expired',decided_at=40 WHERE id='late';
         UPDATE approval SET decision='canceled',decided_at=15 WHERE id='stop';
         UPDATE approval SET decision='deny',decided_at=20,decided_by='aowner' WHERE id='deny';
         UPDATE approval SET decision='allow_once',decided_at=21,decided_by='aowner' WHERE id='request';",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let pending: Vec<String> = sqlx::query_scalar(
        "SELECT decision FROM approval WHERE decision IS NOT NULL AND responded_at IS NULL
         ORDER BY decision",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(pending, ["allow_once", "canceled", "deny", "expired"]);
    trigger(
        &pool,
        "immutable_approval",
        &[
            "UPDATE approval SET decision='deny' WHERE id='request'",
            "UPDATE approval SET decision='expired',decided_at=50,decided_by=NULL WHERE id='request'",
            "UPDATE approval SET decision=NULL,decided_at=NULL,decided_by=NULL WHERE id='deny'",
            "UPDATE approval SET decided_at=22 WHERE id='request'",
            "UPDATE approval SET decision='allow_once',decided_at=20,decided_by='aowner' WHERE id='stop'",
        ],
    )
    .await;
    trigger(
        &pool,
        "missing_approval_outcome",
        &[
            "UPDATE approval SET responded_at=50 WHERE id='request'",
            "INSERT INTO approval (workspace_id,id,run_id,native_id,kind,summary,created_at,
                                   expires_at,decision,decided_at,responded_at)
             VALUES ('a','new','arun','n4','command','late',10,30,'expired',40,50)",
        ],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE approval SET allowed=0 WHERE id='request'",
            "UPDATE approval SET allowed=1 WHERE id='request'",
            "UPDATE approval SET responded_at=50,allowed=-1 WHERE id='request'",
            "UPDATE approval SET responded_at=50,allowed=2 WHERE id='request'",
            "UPDATE approval SET responded_at=50,allowed=1 WHERE decision='deny'",
            "UPDATE approval SET responded_at=50,allowed=1 WHERE decision='expired'",
            "UPDATE approval SET responded_at=50,allowed=1 WHERE decision='canceled'",
        ],
    )
    .await;
    let acknowledged = sqlx::query(
        "UPDATE approval SET responded_at=50,allowed=0 WHERE id='request' AND decision='allow_once'
           AND decided_at=21 AND decided_by='aowner' AND responded_at IS NULL",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(acknowledged.rows_affected(), 1);
    let denied =
        sqlx::query("UPDATE approval SET responded_at=50,allowed=0 WHERE responded_at IS NULL")
            .execute(&pool)
            .await
            .unwrap();
    assert_eq!(denied.rows_affected(), 3);
    trigger(
        &pool,
        "immutable_approval",
        &[
            "UPDATE approval SET responded_at=51 WHERE id='request'",
            "UPDATE approval SET responded_at=NULL WHERE id='request'",
            "UPDATE approval SET allowed=1 WHERE id='request'",
            "UPDATE approval SET allowed=NULL WHERE id='request'",
            "UPDATE OR REPLACE approval SET responded_at=NULL,allowed=NULL WHERE id='request'",
            "UPDATE approval SET decision='deny' WHERE id='request'",
        ],
    )
    .await;
    trigger(
        &pool,
        "approval_deletion_forbidden",
        &[
            "DELETE FROM approval WHERE id='request'",
            &APPROVAL.replace("INSERT", "INSERT OR REPLACE"),
        ],
    )
    .await;
    pool.close().await;
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let receipt: (String, String, i64, bool) = sqlx::query_as(
        "SELECT decision,decided_by,responded_at,allowed FROM approval WHERE id='request'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(receipt, ("allow_once".into(), "aowner".into(), 50, false));
}

#[tokio::test]
async fn upgrade_leaves_only_legacy_receipts_without_an_outcome() {
    let (dir, mut conn) = legacy_database().await;
    let migrations = sqlx::migrate!();
    conn.apply(migrations.iter().find(|m| m.version == 4).unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO approval (workspace_id,id,run_id,native_id,kind,summary,created_at,
                              expires_at,decision,decided_at,decided_by,responded_at)
         VALUES ('a','old','shared','n1','command','old',10,30,'allow_once',20,'aowner',50),
                ('b','old','shared','n1','command','old',10,30,'deny',20,'bowner',25),
                ('a','pending','arun','n2','command','pending',10,30,'allow_once',20,'aowner',NULL)",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let legacy: Vec<(String, String, i64, Option<bool>)> = sqlx::query_as(
        "SELECT decision,decided_by,responded_at,allowed FROM approval WHERE id='old'
         ORDER BY workspace_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        legacy,
        [
            ("allow_once".into(), "aowner".into(), 50, None),
            ("deny".into(), "bowner".into(), 25, None),
        ]
    );
    trigger(
        &pool,
        "immutable_approval",
        &[
            "UPDATE approval SET allowed=1 WHERE workspace_id='a' AND id='old'",
            "UPDATE approval SET allowed=0 WHERE workspace_id='b' AND id='old'",
            "UPDATE approval SET responded_at=NULL WHERE id='old'",
        ],
    )
    .await;
    trigger(
        &pool,
        "missing_approval_outcome",
        &["UPDATE approval SET responded_at=25 WHERE id='pending'"],
    )
    .await;
    // The daemon acted before expiry at 30, but its receipt arrived later.
    for _ in 0..2 {
        let receipt: (i64, bool) = sqlx::query_as(
            "UPDATE approval SET responded_at=50,allowed=1 WHERE id='pending'
             RETURNING responded_at,allowed",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(receipt, (50, true));
    }
    trigger(
        &pool,
        "immutable_approval",
        &[
            "UPDATE approval SET allowed=0 WHERE id='pending'",
            "UPDATE approval SET allowed=NULL WHERE id='pending'",
        ],
    )
    .await;
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty()
    );
}
