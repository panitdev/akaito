#![cfg(unix)]

use std::{
    fs::{self, Permissions},
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::Path,
};

use akaito_daemon::{Error, Pairing, Store, server_origin};
use akaito_protocol::Secret;
use sqlx::SqlitePool;
use tempfile::tempdir;
use uuid::Uuid;

fn pairing() -> Pairing {
    Pairing {
        origin: "https://akaito.example".to_owned(),
        workspace_id: Uuid::new_v4(),
        daemon_id: Uuid::new_v4(),
        token: Secret([87; 32]),
    }
}

fn mode(path: &Path) -> u32 {
    let meta = path.symlink_metadata().unwrap();
    assert_eq!(meta.uid(), rustix::process::geteuid().as_raw());
    meta.mode() & 0o7777
}

#[tokio::test]
async fn private_pairing_survives_restart_and_excludes_a_second_daemon() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("private dir/machine");
    let store = Store::open(&dir).await.unwrap();
    assert_eq!(store.dir(), dir.canonicalize().unwrap());
    assert_eq!(mode(&dir), 0o700);
    assert!(store.pairing().await.unwrap().is_none());
    let guard = store.try_lock().unwrap();
    let other = Store::open(&dir).await.unwrap();
    assert!(matches!(other.try_lock(), Err(Error::Locked)));
    assert!(matches!(store.clone().try_lock(), Err(Error::Locked)));
    let data = pairing();
    other.save_pairing(&data).await.unwrap();
    assert_eq!(store.save_pairing(&data).await, Err(Error::AlreadyPaired));
    assert_eq!(
        store.save_pairing(&pairing()).await,
        Err(Error::AlreadyPaired)
    );
    drop(guard);
    drop(other.try_lock().unwrap());
    for file in ["daemon.db", "daemon.db-shm", "daemon.db-wal"] {
        assert_eq!(mode(&dir.join(file)), 0o600);
    }
    store.pool().close().await;
    other.pool().close().await;

    let reopened = Store::open(&dir).await.unwrap();
    assert!(reopened.pairing().await.unwrap().as_ref() == Some(&data));
    let mut first = reopened.pool().acquire().await.unwrap();
    let mut second = reopened.pool().acquire().await.unwrap();
    for connection in [&mut *first, &mut *second] {
        let settings: (bool, bool, String, i64, i64) = sqlx::query_as(
            "SELECT foreign_keys, recursive_triggers, journal_mode, synchronous,
                    (SELECT count(*) FROM _sqlx_migrations)
             FROM pragma_foreign_keys, pragma_recursive_triggers, pragma_journal_mode, pragma_synchronous",
        )
        .fetch_one(connection)
        .await
        .unwrap();
        assert_eq!(settings, (true, true, "wal".to_owned(), 2, 2));
    }
}

#[test]
fn only_canonical_server_origins_with_secure_transport() {
    for value in [
        "https://akaito.example",
        "https://akaito.example:3210/",
        "http://localhost:3210",
        "http://127.0.0.2",
        "http://[::1]/",
    ] {
        assert!(server_origin(value).is_ok(), "{value}");
    }
    for value in [
        "http://akaito.example",
        "http://localhost.example",
        "http://127.1",
        "http://localhost:99999",
        "http://localhost:080",
        "https://akaito.example:443",
        "https://akaito.example:0123",
        "https://user:secret@akaito.example",
        "https://akaito.example/#token",
        "https://akaito.example/?token",
        "https://akaito.example/app/..",
        "https://akaito.example//",
        "https://akaito.example\n",
        "file:///tmp",
    ] {
        assert_eq!(server_origin(value), Err(Error::InvalidOrigin));
    }
}

#[tokio::test]
async fn competing_pairings_cannot_replace_the_machine() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("local");
    let (one, two) = tokio::try_join!(Store::open(&dir), Store::open(&dir)).unwrap();
    let mut a = pairing();
    a.origin = "http://untrusted.example".to_owned();
    assert_eq!(one.save_pairing(&a).await, Err(Error::InvalidOrigin));
    a.origin = "https://akaito.example".to_owned();
    let b = pairing();
    let race = tokio::join!(one.save_pairing(&a), two.save_pairing(&b));
    let winner = match race {
        (Ok(()), Err(Error::AlreadyPaired)) => a,
        (Err(Error::AlreadyPaired), Ok(())) => b,
        unexpected => panic!("Unexpected race result {unexpected:?}"),
    };
    reject(
        one.pool(),
        &[
            "UPDATE machine SET token = randomblob(32)",
            "DELETE FROM machine",
            "INSERT OR REPLACE INTO machine (workspace_id, daemon_id, origin, token)
            VALUES ('bad', 'bad', 'https://other.example', randomblob(32))",
        ],
    )
    .await;
    assert!(two.pairing().await.unwrap() == Some(winner));
}

async fn reject(pool: &SqlitePool, statements: &[&str]) {
    for sql in statements {
        let error = sqlx::query(sql).execute(pool).await.unwrap_err();
        let code = error
            .as_database_error()
            .and_then(|error| error.code())
            .unwrap();
        // SQLite constraint violations have primary error code 19.
        assert_eq!(code.parse::<i32>().unwrap() & 255, 19, "{sql} {error}");
    }
}

#[tokio::test]
async fn rejects_exposed_directories_and_symlinks_without_writing_the_target() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("private");
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o750)).unwrap();
    assert!(matches!(
        Store::open(&path).await,
        Err(Error::UnsafeStorage)
    ));
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    let link = tmp.path().join("link");
    symlink(&path, &link).unwrap();
    for candidate in [
        link.clone(),
        link.join("child"),
        link.join("."),
        link.join(""),
    ] {
        assert!(matches!(
            Store::open(&candidate).await,
            Err(Error::UnsafeStorage)
        ));
    }
    let traversal = tmp.path().join("unwanted/../private");
    assert!(matches!(
        Store::open(&traversal).await,
        Err(Error::UnsafeStorage)
    ));
    assert!(!tmp.path().join("unwanted").exists());
    fs::set_permissions(tmp.path(), Permissions::from_mode(0o777)).unwrap();
    assert!(matches!(
        Store::open(&path).await,
        Err(Error::UnsafeStorage)
    ));
    assert_eq!(path.read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn rejects_unsafe_files_before_sqlite_can_follow_links_or_touch_sidecars() {
    for name in [
        "daemon.db",
        "daemon.db-wal",
        "daemon.db-shm",
        "daemon.db-journal",
    ] {
        for kind in ["symlink", "hard link", "exposed", "directory"] {
            let tmp = tempdir().unwrap();
            let dir = tmp.path().join("data");
            fs::create_dir(&dir).unwrap();
            fs::set_permissions(&dir, Permissions::from_mode(0o700)).unwrap();
            let other = tmp.path().join("other");
            fs::write(&other, b"untouched").unwrap();
            fs::set_permissions(&other, Permissions::from_mode(0o600)).unwrap();
            let candidate = dir.join(name);
            match kind {
                "symlink" => symlink(&other, &candidate).unwrap(),
                "hard link" => fs::hard_link(&other, &candidate).unwrap(),
                "exposed" => {
                    fs::write(&candidate, b"").unwrap();
                    fs::set_permissions(&candidate, Permissions::from_mode(0o644)).unwrap();
                }
                _ => fs::create_dir(&candidate).unwrap(),
            }
            assert!(
                matches!(Store::open(&dir).await, Err(Error::UnsafeStorage)),
                "{name} {kind}"
            );
            assert_eq!(fs::read(other).unwrap(), b"untouched");
        }
    }
}

async fn execute(pool: &SqlitePool, statements: &str) {
    sqlx::raw_sql(statements).execute(pool).await.unwrap();
}

// Short opaque IDs keep the relationships in these schema tests readable.
async fn seeded(path: &Path) -> Store {
    let store = Store::open(path).await.unwrap();
    execute(
        store.pool(),
        "
        INSERT INTO machine (workspace_id, daemon_id, origin, token)
            VALUES ('w','machine','https://akaito.example',randomblob(32));
        INSERT INTO repository VALUES
            ('w','repo','/one','/one/.git','refs/heads/main','One','main'),
            ('w','other','/two','/two/.git','refs/heads/main','Two','main');
        INSERT INTO checkout (workspace_id,id,issue_id,repository_id) VALUES
            ('w','tree','issue','repo'), ('w','home',NULL,'repo');
        INSERT INTO runtime_session
            (workspace_id,id,actor_id,department_id,role,issue_id,repository_id,checkout_id,runtime)
            VALUES ('w','home','lead','dept','coordinator',NULL,'repo','home','fake'),
                   ('w','worker','agent','dept','worker','issue','repo','tree','fake'),
                   ('w','fresh','new','dept','worker','issue','repo','tree','fake');
        INSERT INTO run (workspace_id,id,secret,session_id,checkout_id)
            VALUES ('w','run',randomblob(32),'worker','tree');
        INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','start','run','start','{}');
    ",
    )
    .await;
    store
}

#[tokio::test]
async fn sessions_and_checkouts_cannot_cross_workspace_role_issue_or_repository() {
    let tmp = tempdir().unwrap();
    let store = seeded(&tmp.path().join("local")).await;
    let pool = store.pool();
    reject(
        pool,
        &[
            "INSERT INTO repository VALUES ('foreign','r','/r','/r/.git','HEAD','r',NULL)",
            "UPDATE repository SET root = '/swapped' WHERE id = 'repo'",
            "INSERT OR REPLACE INTO repository VALUES ('w','repo','/swap','/g','HEAD','bad',NULL)",
            "INSERT INTO checkout (workspace_id,id,issue_id,repository_id)
             VALUES ('foreign','foreign','issue','repo')",
            "INSERT INTO checkout (workspace_id,id,issue_id,repository_id)
             VALUES ('w','home','second','repo')",
            "INSERT INTO checkout (workspace_id,id,issue_id,repository_id)
             VALUES ('w','new','issue','repo')",
            "UPDATE checkout SET state = 'ready' WHERE id = 'tree'",
            "UPDATE checkout SET base_revision = 'base' WHERE id = 'tree'",
            "UPDATE checkout SET base_revision = 'base', branch = 'bad' WHERE id = 'home'",
            "UPDATE checkout SET repository_id = 'other' WHERE id = 'tree'",
            "INSERT INTO runtime_session VALUES
             ('w','cross','agent','dept','worker','issue','other','tree','fake',NULL,0)",
            "INSERT INTO runtime_session VALUES
             ('w','cross','agent','dept','worker','second','repo','tree','fake',NULL,0)",
            "INSERT INTO runtime_session VALUES
             ('w','cross','lead','dept','coordinator',NULL,'repo','home','fake',NULL,0)",
            "INSERT INTO runtime_session VALUES
             ('w','tree','lead','dept','coordinator',NULL,'repo','tree','fake',NULL,0)",
            "INSERT INTO runtime_session VALUES
             ('w','cross','agent','dept','worker','issue','repo','home','fake',NULL,0)",
            "UPDATE runtime_session SET actor_id = 'other'",
            "UPDATE runtime_session SET department_id = 'other'",
            "UPDATE runtime_session SET runtime = 'opencode'",
            "INSERT INTO run (workspace_id,id,secret,session_id,checkout_id)
             VALUES ('w','bad',randomblob(32),'fresh','home')",
        ],
    )
    .await;
    execute(
        pool,
        "
        UPDATE checkout SET base_revision = 'base', branch = 'akaito/tree' WHERE id = 'tree';
        UPDATE checkout SET base_revision = 'base' WHERE id = 'home';
        UPDATE checkout SET state = 'ready';
        UPDATE runtime_session SET native_ref = 'native', used = 1 WHERE id = 'worker';
        UPDATE runtime_session SET native_ref = NULL WHERE id = 'worker';
    ",
    )
    .await;
    reject(
        pool,
        &[
            "UPDATE checkout SET base_revision = 'different'",
            "UPDATE checkout SET branch = 'other' WHERE id = 'tree'",
            "UPDATE OR REPLACE checkout SET state = NULL",
            "DELETE FROM checkout",
            "UPDATE OR REPLACE runtime_session SET used = NULL WHERE id = 'worker'",
            "DELETE FROM runtime_session WHERE id = 'fresh'",
        ],
    )
    .await;
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(pool)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn cancellation_before_start_and_denied_launch_are_irreversible() {
    let tmp = tempdir().unwrap();
    let store = seeded(&tmp.path().join("local")).await;
    let pool = store.pool();
    execute(
        pool,
        "
        INSERT INTO run (workspace_id,id,secret,stopping) VALUES ('w','early',randomblob(32),1);
        INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','early-stop','early','stop','{}');
        UPDATE command SET acked = 1, launch = 0 WHERE kind = 'start';
    ",
    )
    .await;
    reject(pool, &[
        "UPDATE run SET phase = 'launched' WHERE id = 'run'",
        "UPDATE command SET launch = 1 WHERE kind = 'start'",
        "UPDATE OR REPLACE command SET acked = NULL, launch = NULL WHERE kind = 'start'",
        "UPDATE OR REPLACE run SET stopping = NULL WHERE id = 'early'",
        "UPDATE run SET session_id = 'home', checkout_id = 'home' WHERE id = 'early'",
        "UPDATE run SET phase = 'launched' WHERE id = 'early'",
        "INSERT INTO run (workspace_id,id,secret,stopping) VALUES ('foreign','early',randomblob(32),1)",
        "INSERT INTO run (workspace_id,id,secret) VALUES ('w','empty',randomblob(32))",
        "INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','early-stop','run','stop','{}')",
        "INSERT OR REPLACE INTO run (workspace_id,id,secret,session_id,checkout_id)
            VALUES ('w','early',randomblob(32),'home','home')",
    ]).await;
}

#[tokio::test]
async fn the_same_issue_stays_locked_through_unknown_while_home_is_independent() {
    let tmp = tempdir().unwrap();
    let store = seeded(&tmp.path().join("local")).await;
    let pool = store.pool();
    let second_writer = "INSERT INTO run (workspace_id,id,secret,session_id,checkout_id)
        VALUES ('w','next',randomblob(32),'fresh','tree')";
    reject(
        pool,
        &[
            second_writer,
            "INSERT INTO run (workspace_id,id,secret,session_id,checkout_id)
            VALUES ('w','next',randomblob(32),'worker','tree')",
            "UPDATE run SET phase = 'launched'",
            "UPDATE run SET secret = randomblob(32)",
            "INSERT INTO run (workspace_id,id,secret,session_id,checkout_id,phase)
            VALUES ('w','home',randomblob(32),'home','home','launched')",
        ],
    )
    .await;
    execute(
        pool,
        "
        UPDATE command SET acked = 1, launch = 1;
        UPDATE run SET phase = 'launched';
        INSERT INTO run (workspace_id,id,secret,session_id,checkout_id)
            VALUES ('w','chat',randomblob(32),'home','home');
    ",
    )
    .await;
    reject(
        pool,
        &[
            second_writer,
            "UPDATE OR REPLACE run SET phase = NULL WHERE id = 'run'",
            "UPDATE command SET launch = 0",
            "DELETE FROM command",
        ],
    )
    .await;
    for phase in ["finishing", "unknown"] {
        sqlx::query("UPDATE run SET phase = ? WHERE id = 'run'")
            .bind(phase)
            .execute(pool)
            .await
            .unwrap();
        reject(
            pool,
            &[
                second_writer,
                "UPDATE run SET phase = 'journaled' WHERE id = 'run'",
                "UPDATE run SET phase = 'launched' WHERE id = 'run'",
            ],
        )
        .await;
    }
    reject(
        pool,
        &[
            "UPDATE run SET phase = 'terminal' WHERE id = 'run'",
            "DELETE FROM run WHERE id = 'run'",
        ],
    )
    .await;
}

#[tokio::test]
async fn replay_cannot_skip_rewind_or_reuse_pruned_events() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("local");
    let store = seeded(&path).await;
    let pool = store.pool();
    let secret: Vec<u8> = sqlx::query_scalar("SELECT secret FROM run")
        .fetch_one(pool)
        .await
        .unwrap();
    execute(
        pool,
        "
        UPDATE command SET acked = 1, launch = 1;
        UPDATE run SET phase = 'launched';
        INSERT INTO run_event VALUES ('w','run',1,'{}');
        INSERT INTO run_event VALUES ('w','run',2,'{\"type\":\"turn_finished\"}');
        UPDATE run SET phase = 'finishing', acked = 1;
        DELETE FROM run_event WHERE seq = 1;
    ",
    )
    .await;
    reject(
        pool,
        &[
            "INSERT INTO run_event VALUES ('w','run',4,'{}')",
            "INSERT INTO run_event VALUES ('w','run',1,'{}')",
            "INSERT OR REPLACE INTO run_event VALUES ('w','run',2,'{}')",
            "INSERT INTO run_event VALUES ('foreign','run',3,'{}')",
            "INSERT INTO run_event VALUES ('w','run',3,'[]')",
            "UPDATE run_event SET payload = '{}'",
            "DELETE FROM run_event WHERE seq = 2",
            "UPDATE run SET through = 3",
            "UPDATE OR REPLACE run SET through = NULL",
            "UPDATE run SET acked = 3",
            "UPDATE run SET acked = 0",
            "UPDATE OR REPLACE run SET acked = NULL",
            "UPDATE run SET phase = 'launched'",
            "UPDATE OR REPLACE run SET phase = 'launched', acked = 2, turn_continues = NULL",
        ],
    )
    .await;
    pool.close().await;
    let store = Store::open(&path).await.unwrap();
    let pool = store.pool();
    let row: (i64, i64, Vec<u8>, i64) =
        sqlx::query_as("SELECT through, acked, secret, (SELECT seq FROM run_event) FROM run")
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(row, (2, 1, secret, 2));
    execute(
        pool,
        "
        UPDATE run SET phase = 'launched', acked = 2, turn_continues = 1;
        DELETE FROM run_event;
        UPDATE run SET phase = 'finishing';
    ",
    )
    .await;
    reject(pool, &["UPDATE run SET phase = 'launched'"]).await;
    execute(
        pool,
        "
        INSERT INTO run_event VALUES ('w','run',3,'{}');
        UPDATE run SET phase = 'finishing', stopping = 1;
    ",
    )
    .await;
    reject(
        pool,
        &[
            "UPDATE run SET phase = 'launched', acked = 3, turn_continues = 1",
            "UPDATE OR REPLACE run SET stopping = NULL",
        ],
    )
    .await;
    execute(
        pool,
        "
        UPDATE run SET phase = 'terminal', acked = 3, turn_continues = 0;
        DELETE FROM run_event;
        INSERT INTO run (workspace_id,id,secret,session_id,checkout_id)
            VALUES ('w','next',randomblob(32),'worker','tree');
    ",
    )
    .await;
    reject(
        pool,
        &[
            "UPDATE run SET phase = 'journaled' WHERE id = 'run'",
            "UPDATE run SET turn_continues = 1 WHERE id = 'run'",
        ],
    )
    .await;
}

#[tokio::test]
async fn input_and_approval_records_preserve_actual_decisions_across_restart() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("local");
    let store = seeded(&path).await;
    let pool = store.pool();
    execute(
        pool,
        "
        INSERT INTO approval (workspace_id,id,run_id,native_id,expires_at)
            VALUES ('w','ask','run','native',333);
        INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','ask','run','respond','{\"allow\":true}'),
                   ('w','input','run','input','{\"body\":\"test\"}');
    ",
    )
    .await;
    reject(
        pool,
        &[
            "INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','missing','run','respond','{}')",
            "INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','bad','run','input','[]')",
            "INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('foreign','cross','run','stop','{}')",
            "INSERT INTO command (workspace_id,id,run_id,kind,payload)
            VALUES ('w','duplicate','run','start','{}')",
            "INSERT INTO approval (workspace_id,id,run_id,native_id,expires_at)
            VALUES ('w','second','run','native',1234)",
            "UPDATE approval SET expires_at = 555",
            "INSERT INTO approval (workspace_id,id,run_id,native_id,expires_at,allowed,responded)
             VALUES ('w','early','run','early',333,1,0)",
            "UPDATE approval SET allowed = 1",
            "UPDATE approval SET responded = 1",
            "UPDATE command SET completed = 1, allowed = 1, acked = 1 WHERE id = 'ask'",
            "UPDATE command SET acked = 1 WHERE id = 'ask'",
            "UPDATE command SET acked = 1 WHERE id = 'input'",
            "UPDATE command SET completed = 1, delivered = 0, acked = 1 WHERE id = 'input'",
            "UPDATE command SET completed = 1, allowed = 1 WHERE id = 'ask'",
        ],
    )
    .await;
    execute(
        pool,
        "
        UPDATE approval SET allowed = 0, responded = 1;
        UPDATE command SET completed = 1, allowed = 0 WHERE id = 'ask';
        UPDATE command SET completed = 1, delivered = 1 WHERE id = 'input';
    ",
    )
    .await;
    pool.close().await;
    let store = Store::open(&path).await.unwrap();
    let pool = store.pool();
    let decision: (i64, bool, bool, bool) = sqlx::query_as(
        "SELECT a.expires_at, a.responded, c.allowed, c.acked
         FROM approval a JOIN command c USING (workspace_id,id,run_id)",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(decision, (333, true, false, false));
    execute(
        pool,
        "UPDATE command SET acked = 1 WHERE id IN ('ask','input')",
    )
    .await;
    reject(
        pool,
        &[
            "UPDATE OR REPLACE approval SET allowed = 1",
            "UPDATE OR REPLACE approval SET responded = NULL",
            "UPDATE command SET payload = '{}' WHERE id = 'input'",
            "UPDATE command SET delivered = 0 WHERE id = 'input'",
            "UPDATE OR REPLACE command SET completed = NULL, delivered = NULL WHERE id = 'input'",
            "UPDATE OR REPLACE command SET acked = NULL WHERE id = 'ask'",
            "UPDATE command SET allowed = 1 WHERE id = 'ask'",
            "DELETE FROM approval",
        ],
    )
    .await;
}
