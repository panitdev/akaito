use akaito_server::open_database;
use sqlx::{
    Connection, SqliteConnection, SqlitePool,
    error::ErrorKind::{self, CheckViolation, ForeignKeyViolation, UniqueViolation},
    migrate::Migrate,
    sqlite::SqliteConnectOptions,
};
use tempfile::{TempDir, tempdir};

// Replace $ with a fixture prefix so that cross-workspace targets really exist.
const WORKSPACE: &str = "
    INSERT INTO workspace (workspace_id,owner_identity_id,name,owner_actor_id,system_actor_id)
    VALUES ('$','mina','팀','$person','$system');
    INSERT INTO actor (workspace_id,id,kind,name,name_key)
    VALUES ('$','$person','human','Mina','mina'), ('$','$system','system','Akaito','akaito');
";

const PRODUCT: &str = "
    INSERT INTO daemon (workspace_id,id,name) VALUES ('$','$machine','Desktop');
    INSERT INTO repository (workspace_id,id,daemon_id,name) VALUES ('$','$repo','$machine','Server');
    INSERT INTO department
    (workspace_id,id,name,name_key,coordinator_id,home_id,repository_id,runtime,created_at)
    VALUES ('$','$dept','개발','개발','$lead','$home','$repo','fake',10);
    INSERT INTO actor (workspace_id,id,kind,name,name_key,department_id)
    VALUES ('$','$lead','coordinator','개발','개발','$dept');
    INSERT INTO conversation (workspace_id,id,department_id,kind,issue_id)
    VALUES ('$','$home','$dept','home',NULL), ('$','$thread','$dept','issue','$issue');
    INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,delivery,created_at)
    VALUES ('$','$prompt','$home','$person','$person','Fix it','none',11);
    INSERT INTO runtime_session
    (workspace_id,id,department_id,issue_id,actor_id,conversation_id,repository_id,daemon_id,runtime)
    VALUES ('$','$chat','$dept',NULL,'$lead','$home','$repo','$machine','fake');
    INSERT INTO run
    (workspace_id,id,department_id,actor_id,session_id,daemon_id,repository_id,initiated_by,
     origin_message_id,status,created_at)
    VALUES ('$','$parent','$dept','$lead','$chat','$machine','$repo','$person','$prompt','running',11);
    UPDATE message SET delivery='prompt', delivery_run_id='$parent' WHERE workspace_id='$';
    INSERT INTO issue
    (workspace_id,id,department_id,number,title,body,opened_by,run_id,initiated_by,
     conversation_id,origin_message_id,created_at,updated_at)
    VALUES ('$','$issue','$dept',1,'Fix','Details','$lead','$parent','$person','$thread','$prompt',12,12);
    INSERT INTO actor (workspace_id,id,kind,name,name_key,department_id,issue_id)
    VALUES ('$','$worker','worker','Tansy','tansy','$dept','$issue');
    INSERT INTO worktree (workspace_id,id,issue_id,repository_id)
    VALUES ('$','$tree','$issue','$repo');
    INSERT INTO runtime_session
    (workspace_id,id,department_id,issue_id,actor_id,conversation_id,repository_id,daemon_id,runtime)
    VALUES ('$','$session','$dept','$issue','$worker','$thread','$repo','$machine','fake');
    INSERT INTO run
    (workspace_id,id,department_id,issue_id,actor_id,session_id,daemon_id,repository_id,
     worktree_id,initiated_by,parent_run_id,status,created_at)
    VALUES ('$','$run','$dept','$issue','$worker','$session','$machine','$repo','$tree','$person','$parent','queued',13);
    INSERT INTO command (workspace_id,id,run_id,daemon_id,kind,created_at)
    VALUES ('$','$start','$run','$machine','start',13);
    INSERT INTO activity
    (workspace_id,id,department_id,issue_id,actor_id,run_id,initiated_by,action,before,after,created_at)
    VALUES ('$','$event','$dept','$issue','$lead','$parent','$person','status','open','in_progress',13);
";

async fn fixture() -> (TempDir, SqlitePool) {
    let dir = tempdir().unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    for prefix in ["a", "b"] {
        for batch in [WORKSPACE, PRODUCT] {
            sqlx::raw_sql(&batch.replace('$', prefix))
                .execute(&mut *tx)
                .await
                .unwrap();
        }
    }
    tx.commit().await.unwrap();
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

async fn trigger(pool: &SqlitePool, message: &str, sql: &str) {
    let err = sqlx::query(sql).execute(pool).await.expect_err(sql);
    assert_eq!(err.as_database_error().unwrap().message(), message, "{sql}");
}

#[tokio::test]
async fn populated_upgrade_preserves_actors_and_accepts_new_workspaces() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("upgrade.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .pragma("recursive_triggers", "ON");
    let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
    conn.ensure_migrations_table().await.unwrap();
    let migrations = sqlx::migrate!();
    conn.apply(migrations.iter().find(|m| m.version == 1).unwrap())
        .await
        .unwrap();
    let mut tx = conn.begin().await.unwrap();
    for prefix in ["a", "b"] {
        sqlx::raw_sql(&WORKSPACE.replace('$', prefix))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    conn.close().await.unwrap();

    let pool = open_database(&path).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(&WORKSPACE.replace('$', "c"))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let workspaces: Vec<String> = sqlx::query_scalar(
        "SELECT w.workspace_id FROM workspace w
         JOIN actor h ON h.workspace_id=w.workspace_id AND h.id=w.owner_actor_id
         JOIN actor s ON s.workspace_id=w.workspace_id AND s.id=w.system_actor_id
         WHERE w.name='팀' AND w.owner_identity_id='mina'
           AND h.id=w.workspace_id||'person' AND h.kind='human' AND h.name='Mina' AND h.name_key='mina'
           AND s.id=w.workspace_id||'system' AND s.kind='system' AND s.name='Akaito' AND s.name_key='akaito'
         ORDER BY w.workspace_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(workspaces, ["a", "b", "c"]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty()
    );
    rejects(
        &pool,
        UniqueViolation,
        &[
            "INSERT INTO actor (workspace_id,id,kind,name,name_key)
             VALUES ('a','new','human','Jun','jun')",
            "INSERT INTO actor (workspace_id,id,kind,name,name_key)
             VALUES ('b','new','system','Other','other')",
        ],
    )
    .await;
    trigger(
        &pool,
        "immutable_workspace_owner",
        "UPDATE workspace SET owner_identity_id='jun' WHERE workspace_id='a'",
    )
    .await;
    trigger(
        &pool,
        "immutable_actor_identity",
        "UPDATE actor SET id='other' WHERE id='aperson'",
    )
    .await;
    trigger(
        &pool,
        "actor_deletion_forbidden",
        "DELETE FROM actor WHERE id='bsystem'",
    )
    .await;
}

#[tokio::test]
async fn every_business_table_and_foreign_key_includes_the_workspace() {
    let (_dir, pool) = fixture().await;
    let unscoped: Vec<String> = sqlx::query_scalar(
        "SELECT t.name FROM sqlite_schema t
         WHERE t.type='table' AND t.name NOT GLOB 'sqlite_*' AND t.name<>'_sqlx_migrations'
           AND (NOT EXISTS (SELECT 1 FROM pragma_table_xinfo(t.name)
                            WHERE name='workspace_id' AND [notnull]=1)
                OR EXISTS (SELECT 1 FROM pragma_foreign_key_list(t.name) GROUP BY id
                           HAVING sum([from]='workspace_id' AND [to]='workspace_id')=0))",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(unscoped.is_empty(), "Unscoped tables: {unscoped:?}");
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            "INSERT INTO repository (workspace_id,id,daemon_id,name)
             VALUES ('a','foreign','bmachine','Other')",
            "UPDATE department SET repository_id='brepo' WHERE id='adept'",
            "UPDATE department SET home_id='bhome' WHERE id='adept'",
            "UPDATE department SET coordinator_id='blead' WHERE id='adept'",
            "UPDATE issue SET origin_message_id='bprompt' WHERE id='aissue'",
            "UPDATE run SET parent_run_id='bparent' WHERE id='arun'",
            "UPDATE run SET origin_message_id='bprompt' WHERE id='aparent'",
            "UPDATE message SET conversation_id='bhome',delivery='none',delivery_run_id=NULL WHERE id='aprompt'",
            "UPDATE message SET delivery_run_id='bparent' WHERE id='aprompt'",
            "UPDATE command SET run_id='brun', daemon_id='bmachine' WHERE id='astart'",
            "INSERT INTO message_mention (workspace_id,message_id,start,end,actor_id,kind)
             VALUES ('a','aprompt',0,1,'blead','coordinator')",
            "INSERT INTO activity
             (workspace_id,id,department_id,issue_id,actor_id,initiated_by,action,created_at)
             VALUES ('a','foreign','adept','bissue','aperson','aperson','status',15)",
            "INSERT INTO action_receipt
             (workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at)
             VALUES ('a','aperson',NULL,'req',zeroblob(32),'{}','brun',14)",
            "INSERT INTO action_receipt
             (workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at)
             VALUES ('a','blead','bparent','req',zeroblob(32),'{}','arun',14)",
        ],
    )
    .await;
}

#[tokio::test]
async fn department_and_issue_require_their_own_coordinator_and_conversations() {
    let (_dir, pool) = fixture().await;
    let defaults: (i64, String) = sqlx::query_as(
        "SELECT run_limit,status FROM department d JOIN issue i ON d.workspace_id=i.workspace_id
         AND d.id=i.department_id WHERE d.id='adept'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(defaults, (2, "open".to_owned()));
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            "INSERT INTO department
             (workspace_id,id,name,name_key,coordinator_id,home_id,repository_id,
              runtime,run_limit,created_at)
             VALUES ('a','orphan','Other','other','none','missing','arepo','fake',1,10)",
            "UPDATE department SET coordinator_id='aworker' WHERE id='adept'",
            "UPDATE department SET home_id='athread' WHERE id='adept'",
            "UPDATE issue SET conversation_id='ahome' WHERE id='aissue'",
            "UPDATE issue SET opened_by='aworker',run_id='arun' WHERE id='aissue'",
            "UPDATE issue SET run_id=NULL WHERE id='aissue'",
            "UPDATE issue SET run_id='arun' WHERE id='aissue'",
            "UPDATE issue SET initiated_by='asystem' WHERE id='aissue'",
            "INSERT INTO conversation (workspace_id,id,department_id,kind,issue_id)
             VALUES ('a','missing','adept','issue','orphan')",
        ],
    )
    .await;
    rejects(
        &pool,
        UniqueViolation,
        &[
            "INSERT INTO department
             (workspace_id,id,name,name_key,coordinator_id,home_id,repository_id,
              runtime,run_limit,created_at)
             VALUES ('a','d','개발','개발','none','missing','arepo','fake',1,10)",
            "INSERT INTO actor (workspace_id,id,kind,name,name_key,department_id,issue_id)
             VALUES ('a','extra','coordinator','Other','other','adept',NULL)",
            "INSERT INTO conversation (workspace_id,id,department_id,kind,issue_id)
             VALUES ('a','other','adept','home',NULL)",
            "INSERT INTO conversation (workspace_id,id,department_id,kind,issue_id)
             VALUES ('a','other','adept','issue','aissue')",
        ],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE department SET run_limit=0 WHERE id='adept'",
            "UPDATE issue SET status='running' WHERE id='aissue'",
            "INSERT INTO actor (workspace_id,id,kind,name,name_key,department_id,issue_id)
             VALUES ('a','stray','worker','Other','other','adept',NULL)",
            "UPDATE actor SET name_overridden=1 WHERE id='aworker'",
        ],
    )
    .await;
}

#[tokio::test]
async fn retirement_releases_only_the_worker_slot_and_preserves_history() {
    let (_dir, pool) = fixture().await;
    let fresh = "INSERT INTO actor (workspace_id,id,kind,name,name_key,department_id,issue_id)
        VALUES ('a','fresh','worker','Alder','alder','adept','aissue')";
    rejects(&pool, UniqueViolation, &[fresh]).await;
    sqlx::raw_sql(
        "UPDATE run SET status='succeeded',ended_at=20 WHERE id='arun';
         INSERT INTO message
         (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,kind,body,created_at)
         VALUES ('a','result','athread','aworker','arun','aperson','result','Complete',20);
         INSERT INTO message
         (workspace_id,id,conversation_id,actor_id,initiated_by,kind,body,linked_issue_id,
          source_run_id,created_at)
         VALUES ('a','notice','ahome','asystem','aperson','notice','Finished','aissue','arun',20);
         UPDATE actor SET retired_at=21 WHERE id='aworker';",
    )
    .execute(&pool)
    .await
    .unwrap();
    rejects(
        &pool,
        UniqueViolation,
        &[
            "INSERT INTO actor (workspace_id,id,kind,name,name_key,department_id,issue_id)
             VALUES ('a','fresh','worker','TANSY','tansy','adept','aissue')",
            "UPDATE actor SET name='TANSY',name_key='tansy',name_overridden=1 WHERE id='alead'",
        ],
    )
    .await;
    trigger(
        &pool,
        "immutable_worker_identity",
        "UPDATE actor SET retired_at=NULL WHERE id='aworker'",
    )
    .await;
    trigger(
        &pool,
        "immutable_worker_identity",
        "UPDATE actor SET name_key='vacated' WHERE id='aworker'",
    )
    .await;
    trigger(
        &pool,
        "immutable_actor_identity",
        "UPDATE actor SET issue_id='bissue' WHERE id='aworker'",
    )
    .await;
    trigger(
        &pool,
        "actor_deletion_forbidden",
        "DELETE FROM actor WHERE id='aworker'",
    )
    .await;
    sqlx::query(fresh).execute(&pool).await.unwrap();
    let name: String = sqlx::query_scalar(
        "SELECT a.name FROM message n
         JOIN message m ON m.workspace_id=n.workspace_id AND m.run_id=n.source_run_id
         JOIN actor a ON a.workspace_id=m.workspace_id AND a.id=m.actor_id
         WHERE n.id='notice' AND m.kind='result' AND a.retired_at=21",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(name, "Tansy");
    for sql in [
        "UPDATE activity SET after='done' WHERE id='aevent'",
        "DELETE FROM activity WHERE id='aevent'",
        "INSERT OR REPLACE INTO activity (workspace_id,id,department_id,actor_id,initiated_by,action,created_at)
         VALUES ('a','aevent','adept','aperson','aperson','replacement',18)",
    ] {
        trigger(&pool, "activity_is_append_only", sql).await;
    }
}

#[tokio::test]
async fn session_and_run_bindings_are_consistent() {
    let (_dir, pool) = fixture().await;
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            "INSERT INTO runtime_session
             (workspace_id,id,department_id,issue_id,actor_id,conversation_id,
              repository_id,daemon_id,runtime)
             VALUES ('a','bad','adept',NULL,'aworker','ahome','arepo','amachine','fake')",
            "INSERT INTO runtime_session
             (workspace_id,id,department_id,issue_id,actor_id,conversation_id,
              repository_id,daemon_id,runtime)
             VALUES ('a','bad','adept','aissue','aworker','ahome','arepo','amachine','fake')",
            "INSERT INTO runtime_session
             (workspace_id,id,department_id,issue_id,actor_id,conversation_id,
              repository_id,daemon_id,runtime)
             VALUES ('a','bad','adept',NULL,'aperson','ahome','arepo','amachine','fake')",
            "INSERT INTO runtime_session
             (workspace_id,id,department_id,issue_id,actor_id,conversation_id,
              repository_id,daemon_id,runtime)
             VALUES ('a','bad','adept',NULL,'alead','ahome','arepo','bmachine','codex')",
            "UPDATE run SET parent_run_id='arun' WHERE id='arun'",
            "UPDATE run SET actor_id='alead' WHERE id='arun'",
            "UPDATE run SET status='failed',session_id='achat' WHERE id='arun'",
            "UPDATE run SET worktree_id='btree' WHERE id='arun'",
            "UPDATE run SET initiated_by='alead' WHERE id='arun'",
        ],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE run SET status='open' WHERE id='arun'",
            "UPDATE run SET worktree_id=NULL WHERE id='arun'",
            "UPDATE run SET parent_run_id='arun' WHERE id='aparent'",
            "UPDATE run SET credential_hash=zeroblob(31) WHERE id='aparent'",
        ],
    )
    .await;
    rejects(
        &pool,
        UniqueViolation,
        &[
            "INSERT INTO runtime_session
             (workspace_id,id,department_id,issue_id,actor_id,conversation_id,
              repository_id,daemon_id,runtime)
             VALUES ('a','dupe','adept',NULL,'alead','ahome','arepo','amachine','fake')",
            "INSERT INTO worktree (workspace_id,id,issue_id,repository_id)
             VALUES ('a','dupe','aissue','arepo')",
            "INSERT INTO command (workspace_id,id,run_id,daemon_id,kind,created_at)
             VALUES ('a','second-start','arun','amachine','start',14)",
        ],
    )
    .await;
    trigger(
        &pool,
        "immutable_worktree_binding",
        "UPDATE worktree SET repository_id='brepo' WHERE id='atree'",
    )
    .await;
    sqlx::query("UPDATE run SET credential_hash=zeroblob(32) WHERE id='aparent'")
        .execute(&pool)
        .await
        .unwrap();
    rejects(
        &pool,
        UniqueViolation,
        &["UPDATE run SET credential_hash=zeroblob(32) WHERE id='bparent'"],
    )
    .await;
    for status in ["succeeded", "failed", "canceled", "interrupted", "unknown"] {
        rejects(
            &pool,
            CheckViolation,
            &[&format!(
                "UPDATE run SET status='{status}' WHERE id='aparent'"
            )],
        )
        .await;
    }
}

const SECOND_HOME: &str = "INSERT INTO runtime_session
 (workspace_id,id,department_id,issue_id,actor_id,conversation_id,repository_id,daemon_id,runtime)
 VALUES ('a','other-chat','adept',NULL,'alead','ahome','arepo','amachine','codex')";

const SECOND_RUN: &str = "INSERT INTO run
 (workspace_id,id,department_id,actor_id,session_id,daemon_id,repository_id,initiated_by,status,created_at)
 VALUES ('a','next-home','adept','alead','other-chat','amachine','arepo','aperson','running',14)";

#[tokio::test]
async fn active_home_is_exclusive_across_sessions_including_unknown() {
    let (_dir, pool) = fixture().await;
    sqlx::query(SECOND_HOME).execute(&pool).await.unwrap();
    for status in [
        "queued",
        "starting",
        "running",
        "waiting_approval",
        "canceling",
        "unknown",
    ] {
        sqlx::query("UPDATE run SET status=? WHERE id='aparent'")
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        rejects(&pool, UniqueViolation, &[SECOND_RUN]).await;
    }
    sqlx::query("UPDATE run SET status='succeeded' WHERE id='aparent'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(SECOND_RUN).execute(&pool).await.unwrap();
    rejects(
        &pool,
        UniqueViolation,
        &["UPDATE run SET status='unknown' WHERE id='aparent'"],
    )
    .await;
}

#[tokio::test]
async fn upgrade_keeps_historical_home_sessions_and_bound_messages() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("review.db");
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    conn.ensure_migrations_table().await.unwrap();
    for migration in sqlx::migrate!().iter().filter(|m| m.version <= 9) {
        conn.apply(migration).await.unwrap();
    }
    let mut tx = conn.begin().await.unwrap();
    for sql in [
        WORKSPACE,
        PRODUCT,
        SECOND_HOME,
        "UPDATE run SET status='succeeded' WHERE id='aparent'",
        SECOND_RUN,
    ] {
        sqlx::raw_sql(&sql.replace('$', "a"))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    conn.close().await.unwrap();
    let pool = open_database(&path).await.unwrap();
    let rows:Vec<(String,Option<String>)>=sqlx::query_as(
        "SELECT r.id,m.delivery FROM run r LEFT JOIN message m ON m.workspace_id=r.workspace_id AND m.delivery_run_id=r.id
         WHERE r.issue_id IS NULL ORDER BY r.seq"
    ).fetch_all(&pool).await.unwrap();
    assert_eq!(
        rows,
        [
            ("aparent".to_string(), Some("prompt".to_string())),
            ("next-home".to_string(), None)
        ]
    );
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
async fn workers_and_coordinators_reserve_sessions_and_writers_until_a_proven_end() {
    let (_dir, pool) = fixture().await;
    // A different session on the same checkout isolates the writer index.
    sqlx::query(
        "INSERT INTO runtime_session
         (workspace_id,id,department_id,issue_id,actor_id,conversation_id,repository_id,daemon_id,runtime)
         VALUES ('a','other','adept','aissue','aworker','athread','arepo','amachine','opencode')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let chat = "INSERT INTO run
        (workspace_id,id,department_id,actor_id,session_id,daemon_id,repository_id,
         initiated_by,status,created_at)
        VALUES ('a','next-chat','adept','alead','achat','amachine','arepo','aperson','running',14)";
    let writer = "INSERT INTO run
        (workspace_id,id,department_id,issue_id,actor_id,session_id,daemon_id,repository_id,
         worktree_id,initiated_by,status,created_at)
        VALUES ('a','next-writer','adept','aissue','aworker','other','amachine','arepo','atree','aperson','running',14)";
    for status in [
        "queued",
        "starting",
        "running",
        "waiting_approval",
        "canceling",
        "unknown",
    ] {
        sqlx::query("UPDATE run SET status=? WHERE workspace_id='a'")
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        rejects(&pool, UniqueViolation, &[chat, writer]).await;
    }
    for status in ["succeeded", "failed", "canceled", "interrupted"] {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("UPDATE run SET status=? WHERE workspace_id='a'")
            .bind(status)
            .execute(&mut *tx)
            .await
            .unwrap();
        for statement in [chat, writer] {
            sqlx::query(statement).execute(&mut *tx).await.unwrap();
        }
        tx.rollback().await.unwrap();
    }
}

#[tokio::test]
async fn actor_attribution_mentions_and_replay_are_scoped() {
    let (_dir, pool) = fixture().await;
    sqlx::raw_sql(
        "INSERT INTO message
         (workspace_id,id,conversation_id,actor_id,initiated_by,body,delivery,delivery_run_id,created_at)
         VALUES ('a','z','athread','aperson','aperson','@개발 @Tansy','queued','arun',16);
         INSERT INTO message_mention (workspace_id,message_id,start,end,actor_id,kind)
         VALUES ('a','z',0,3,'alead','department'), ('a','z',4,10,'aworker','worker');
         INSERT INTO message
         (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,body,created_at)
         VALUES ('a','a','athread','aworker','arun','aperson','Received',16);
         INSERT INTO action_receipt
         (workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at)
         VALUES ('a','aperson',NULL,'request',zeroblob(32),'{}','arun',16),
                ('a','alead','aparent','request',zeroblob(32),'{}','arun',16),
                ('b','bperson',NULL,'request',zeroblob(32),'{}','brun',16);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let messages: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM message WHERE workspace_id='a' AND conversation_id='athread' ORDER BY created_at,seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(messages, ["z", "a"]);
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            "UPDATE message SET actor_id='alead' WHERE id='a'",
            "UPDATE message SET run_id=NULL WHERE id='a'",
            "UPDATE message SET run_id='aparent' WHERE id='a'",
            "UPDATE message_mention SET actor_id='aworker' WHERE kind='department'",
            "UPDATE action_receipt SET actor_id='alead' WHERE actor_id='aperson'",
            "UPDATE action_receipt SET caller_run_id='arun' WHERE actor_id='alead'",
            "INSERT INTO activity
             (workspace_id,id,department_id,issue_id,actor_id,run_id,initiated_by,action,created_at)
             VALUES ('a','bad','adept','aissue','alead','arun','aperson','status',15)",
            "INSERT INTO activity
             (workspace_id,id,department_id,issue_id,actor_id,run_id,initiated_by,action,created_at)
             VALUES ('a','missing','adept','aissue','alead',NULL,'aperson','status',15)",
        ],
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE message SET delivery='steer' WHERE id='a'",
            "UPDATE message_mention SET end=start WHERE kind='department'",
            "UPDATE action_receipt SET payload_hash=zeroblob(31)",
            "UPDATE action_receipt SET response='invalid'",
        ],
    )
    .await;
    for actor in ["aperson", "alead"] {
        let replay = format!(
            "INSERT INTO action_receipt
             (workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at)
             SELECT workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at
             FROM action_receipt WHERE actor_id='{actor}'"
        );
        rejects(&pool, UniqueViolation, &[&replay]).await;
    }

    // A fresh run gets its own request namespace, even for the same actor.
    sqlx::raw_sql(
        "UPDATE run SET status='succeeded',ended_at=17 WHERE id='aparent';
         INSERT INTO run
         (workspace_id,id,department_id,actor_id,session_id,daemon_id,repository_id,
          initiated_by,status,created_at)
         VALUES ('a','again','adept','alead','achat','amachine','arepo','aperson','running',18);
         INSERT INTO action_receipt
         (workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at)
         VALUES ('a','alead','again','request',zeroblob(32),'{}','arun',18);",
    )
    .execute(&pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn every_delivery_requires_a_target_in_its_own_conversation() {
    let (_dir, pool) = fixture().await;
    for delivery in ["queued", "prompt", "steer", "delivered"] {
        for target in ["NULL", "'arun'"] {
            trigger(&pool,"invalid_delivery",&format!(
                "INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,delivery,delivery_run_id,created_at)
                 VALUES ('a','invalid','ahome','aperson','aperson','test','{delivery}',{target},12)"
            )).await;
        }
    }
    for sql in [
        "UPDATE message SET delivery_run_id=NULL WHERE id='aprompt'",
        "UPDATE message SET delivery_run_id='arun' WHERE id='aprompt'",
        "UPDATE message SET conversation_id='athread' WHERE id='aprompt'",
        "UPDATE OR REPLACE message SET delivery='queued',delivery_run_id=NULL WHERE id='aprompt'",
    ] {
        trigger(&pool, "invalid_delivery", sql).await;
    }
    rejects(
        &pool,
        CheckViolation,
        &["UPDATE message SET delivery='none' WHERE id='aprompt'"],
    )
    .await;
}

#[tokio::test]
async fn a_deferred_delivery_is_checked_when_the_target_arrives() {
    let (_dir, pool) = fixture().await;
    sqlx::query(SECOND_HOME).execute(&pool).await.unwrap();
    sqlx::query("UPDATE run SET status='succeeded' WHERE id='aparent'")
        .execute(&pool)
        .await
        .unwrap();
    for conversation in ["athread", "ahome"] {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,delivery,delivery_run_id,created_at)
                 VALUES ('a','new-prompt',?,'aperson','aperson','test','prompt','next-home',12)")
            .bind(conversation).execute(&mut *tx).await.unwrap();
        let result = sqlx::query(SECOND_RUN).execute(&mut *tx).await;
        if conversation == "ahome" {
            result.unwrap();
            tx.commit().await.unwrap();
        } else {
            assert_eq!(
                result.unwrap_err().as_database_error().unwrap().message(),
                "invalid_delivery"
            );
            tx.rollback().await.unwrap();
        }
    }
}

#[tokio::test]
async fn builtin_upgrade_preserves_0011() {
    let mut db = SqliteConnection::connect("sqlite::memory:").await.unwrap();
    db.ensure_migrations_table().await.unwrap();
    let migrations = sqlx::migrate!();
    for m in migrations.iter().filter(|m| m.version <= 11) {
        db.apply(m).await.unwrap();
    }
    let mut tx = db.begin().await.unwrap();
    for prefix in ["a", "b"] {
        for sql in [WORKSPACE,PRODUCT,"
            INSERT INTO run_event VALUES ('$','$parent',1,'{}',12,0);
            UPDATE run SET event_cursor=1 WHERE id='$parent';
            UPDATE run SET status='succeeded',ended_at=14 WHERE id='$parent';
            INSERT INTO message (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,kind,body,created_at)
                VALUES ('$','$result','$home','$lead','$parent','$person','result','Done',14);
            INSERT INTO approval(workspace_id,id,run_id,native_id,kind,summary,created_at,expires_at)
                VALUES ('$','$approval','$run','native','command','request',15,12345);
            INSERT INTO action_receipt(workspace_id,actor_id,caller_run_id,request_id,payload_hash,response,run_id,created_at)
                VALUES ('$','$lead','$parent','request',zeroblob(32),'{}','$run',13);
        "] {
            sqlx::raw_sql(&sql.replace('$',prefix)).execute(&mut *tx).await.unwrap();
        }
    }
    tx.commit().await.unwrap();
    let tables:Vec<String>=sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name <> '_sqlx_migrations' AND name NOT GLOB 'sqlite_*'").fetch_all(&mut db).await.unwrap();
    let mut snapshots = vec![];
    for table in tables {
        let columns: String = sqlx::query_scalar(
            "SELECT group_concat('quote('||name||')', ',') FROM pragma_table_xinfo(?)",
        )
        .bind(&table)
        .fetch_one(&mut db)
        .await
        .unwrap();
        snapshots.push(format!(
            "SELECT json_array({columns}) FROM {table} ORDER BY 1"
        ));
    }
    let objects:Vec<String>=sqlx::query_scalar("SELECT sql FROM sqlite_schema WHERE type IN ('index','trigger','view') AND sql IS NOT NULL").fetch_all(&mut db).await.unwrap();
    let mut before = vec![];
    for q in &snapshots {
        before.push(
            sqlx::query_scalar::<_, String>(q)
                .fetch_all(&mut db)
                .await
                .unwrap(),
        );
    }
    db.apply(migrations.iter().find(|m| m.version == 12).unwrap())
        .await
        .unwrap();
    for (q, rows) in snapshots.iter().zip(before) {
        assert_eq!(
            rows,
            sqlx::query_scalar::<_, String>(q)
                .fetch_all(&mut db)
                .await
                .unwrap(),
            "{q}"
        );
    }
    for ddl in objects {
        assert!(
            sqlx::query("SELECT 1 FROM sqlite_schema WHERE sql=?")
                .bind(&ddl)
                .fetch_optional(&mut db)
                .await
                .unwrap()
                .is_some(),
            "{ddl}"
        );
    }
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&mut db)
            .await
            .unwrap()
            .is_empty()
    );
    for q in [
        "UPDATE run SET daemon_id=NULL,repository_id=NULL WHERE id='aparent'",
        "UPDATE runtime_session SET runtime='builtin',daemon_id=NULL,repository_id=NULL WHERE id='asession'",
        "UPDATE run SET daemon_id=NULL WHERE id='aparent'",
    ] {
        sqlx::query(q).execute(&mut db).await.expect_err(q);
    }
}

// Production runs on a read-only file system, so a migration that uses a
// temporary table fails when SQLite tries to create a file for it.
#[tokio::test]
async fn temporary_tables_need_no_writable_directory() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open_database(dir.path().join("app.db")).await.unwrap();
    let store: i64 = sqlx::query_scalar("PRAGMA temp_store")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(store, 2);
}

async fn upgrade_messages(version: i64, messages: &str) -> (TempDir, SqlitePool, Vec<String>) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("upgrade.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true)
        .pragma("temp_store", "MEMORY");
    let mut db = SqliteConnection::connect_with(&options).await.unwrap();
    db.ensure_migrations_table().await.unwrap();
    for migration in sqlx::migrate!().iter().filter(|m| m.version <= version) {
        db.apply(migration).await.unwrap();
    }
    let mut tx = db.begin().await.unwrap();
    for sql in [WORKSPACE, PRODUCT, messages] {
        sqlx::raw_sql(&sql.replace('$', "a"))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let roots = "SELECT rootpage FROM sqlite_schema WHERE type='table'
                 AND (name IN ('message','issue') OR (name='agent_call' AND ? >= 14)) ORDER BY name";
    let original: Vec<i64> = sqlx::query_scalar(roots)
        .bind(version)
        .fetch_all(&mut db)
        .await
        .unwrap();
    db.close().await.unwrap();

    let pool = open_database(&path).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(roots)
            .bind(version)
            .fetch_all(&pool)
            .await
            .unwrap(),
        original
    );
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT json_array(id, body, stream, delivery, delivery_run_id) FROM message ORDER BY seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap()
            .is_empty()
    );
    (dir, pool, rows)
}

#[tokio::test]
async fn message_stream_upgrade_keeps_0012_history_and_delivery_constraints() {
    let (_dir, pool, rows) = upgrade_messages(12, "
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,delivery,delivery_run_id,created_at)
        VALUES ('$','followup','$thread','$person','$person','@Tansy','queued','$run',14);
        INSERT INTO message_mention (workspace_id,message_id,start,end,actor_id,kind)
        VALUES ('$','followup',0,6,'$worker','worker');
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,body,created_at)
        VALUES ('$','reply','$thread','$worker','$run','$person','On it',15);
    ").await;
    assert_eq!(
        rows,
        [
            r#"["aprompt","Fix it","log","prompt","aparent"]"#,
            r#"["followup","@Tansy","log","queued","arun"]"#,
            r#"["reply","On it","log","none",null]"#,
        ]
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT actor_id FROM message_mention WHERE message_id='followup'"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        "aworker"
    );
    rejects(
        &pool,
        CheckViolation,
        &[
            "UPDATE message SET stream='other' WHERE id='reply'",
            "UPDATE message SET delivery='queued', delivery_run_id='arun' WHERE id='reply'",
        ],
    )
    .await;
    trigger(
        &pool,
        "invalid_delivery",
        "UPDATE message SET delivery_run_id='aparent' WHERE id='followup'",
    )
    .await;
}

#[tokio::test]
async fn agent_call_upgrade_keeps_populated_0013_messages_and_delivery_bindings() {
    let (_dir, pool, rows) = upgrade_messages(13, "
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,body,stream,created_at)
        VALUES ('$','note','$thread','$lead','$parent','$person','hello','comments',14);
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,delivery,delivery_run_id,created_at)
        VALUES ('$','follow','$thread','$person','$person','go','queued','$run',15);
    ").await;
    assert_eq!(
        rows,
        [
            r#"["aprompt","Fix it","log","prompt","aparent"]"#,
            r#"["note","hello","comments","none",null]"#,
            r#"["follow","go","log","queued","arun"]"#,
        ]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_call")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pending_run_input")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    trigger(
        &pool,
        "invalid_delivery",
        "UPDATE message SET delivery_run_id='aparent' WHERE id='follow'",
    )
    .await;
    rejects(
        &pool,
        CheckViolation,
        &["UPDATE message SET delivery='queued', delivery_run_id='arun' WHERE id='note'"],
    )
    .await;
}

#[tokio::test]
async fn worker_question_upgrade_preserves_0014_calls_and_routes_only_own_questions() {
    let (_dir, pool, rows) = upgrade_messages(14, "
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,body,created_at)
        VALUES ('$','task','$thread','$lead','$parent','$person','inspect',14),
               ('$','question','$thread','$worker','$run','$person','why?',15);
        INSERT INTO agent_call (workspace_id,department_id,message_id,caller_run_id,target_actor_id,
                                target_run_id,state,input_prefix,mode,created_at)
        VALUES ('$','$dept','task','$parent','$worker','$run','pending','Lead: ','queued',14);
    ").await;
    assert_eq!(
        rows,
        [
            r#"["aprompt","Fix it","log","prompt","aparent"]"#,
            r#"["task","inspect","log","none",null]"#,
            r#"["question","why?","log","none",null]"#,
        ]
    );
    let call: (i64, bool) =
        sqlx::query_as("SELECT seq, open_question FROM agent_call WHERE message_id='task'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(call, (1, false));
    sqlx::query(
        "INSERT INTO agent_call (workspace_id,department_id,message_id,caller_run_id,target_actor_id,
                                target_run_id,state,input_prefix,mode,created_at,open_question)
         VALUES ('a','adept','question','arun','alead','aparent','pending','Worker: ','queued',15,1)",
    ).execute(&pool).await.unwrap();
    let inputs: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT conversation_id,delivery_run_id,body FROM pending_run_input ORDER BY seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        inputs,
        [
            ("ahome".into(), "aparent".into(), "Fix it".into()),
            ("athread".into(), "arun".into(), "Lead: inspect".into()),
            ("ahome".into(), "aparent".into(), "Worker: why?".into()),
        ]
    );
    sqlx::query("UPDATE message SET conversation_id='ahome' WHERE id='question'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT 1 FROM pending_run_input WHERE id='question'")
            .fetch_optional(&pool)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn human_mention_upgrade_keeps_0015_inputs_and_open_questions() {
    let (_dir, pool, rows) = upgrade_messages(15, "
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,run_id,initiated_by,body,created_at)
        VALUES ('$','task','$thread','$lead','$parent','$person','inspect',14),
               ('$','question','$thread','$worker','$run','$person','why?',15);
        INSERT INTO agent_call (workspace_id,department_id,message_id,caller_run_id,target_actor_id,
                                target_run_id,state,input_prefix,mode,created_at,open_question)
        VALUES ('$','$dept','task','$parent','$worker','$run','pending','Lead: ','queued',14,0),
               ('$','$dept','question','$run','$lead','$parent','pending','Worker: ','steer',15,1);
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,stream,created_at)
        VALUES ('$','old','$thread','$person','$person','old note','comments',16);
    ").await;
    assert_eq!(rows.len(), 4);
    let inputs: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT conversation_id, delivery, body FROM pending_run_input ORDER BY seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        inputs,
        [
            ("ahome".into(), "prompt".into(), "Fix it".into()),
            ("athread".into(), "queued".into(), "Lead: inspect".into()),
            ("ahome".into(), "steer".into(), "Worker: why?".into()),
        ]
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT worker_id FROM open_worker_question")
            .fetch_one(&pool)
            .await
            .unwrap(),
        "aworker"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_call WHERE input_id IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    trigger(
        &pool,
        "invalid_delivery",
        "UPDATE message SET delivery='queued',delivery_run_id='aparent' WHERE id='old'",
    )
    .await;
}

#[tokio::test]
async fn issue_fields_upgrade_keeps_populated_0016_data_in_place() {
    let (_dir,pool,rows)=upgrade_messages(16,"
        INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,stream,created_at)
        VALUES ('$','note','$thread','$person','$person','hello','comments',14);
    ").await;
    assert_eq!(
        rows,
        [
            r#"["aprompt","Fix it","log","prompt","aparent"]"#,
            r#"["note","hello","comments","none",null]"#
        ]
    );
    let issue: (String, String, String) =
        sqlx::query_as("SELECT title,body,priority FROM issue WHERE id='aissue'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(issue, ("Fix".into(), "Details".into(), "none".into()));
    rejects(
        &pool,
        CheckViolation,
        &["UPDATE issue SET priority='other'"],
    )
    .await;
    let (_dir, pool) = fixture().await;
    rejects(
        &pool,
        CheckViolation,
        &[
            "INSERT INTO issue_relation VALUES ('a','aissue','aissue')",
            "INSERT INTO issue_relation VALUES ('a','bissue','aissue')",
        ],
    )
    .await;
    rejects(
        &pool,
        ForeignKeyViolation,
        &["INSERT INTO issue_relation VALUES ('a','aissue','bissue')"],
    )
    .await;
    sqlx::query("INSERT INTO label VALUES ('a','test','Test')")
        .execute(&pool)
        .await
        .unwrap();
    rejects(
        &pool,
        ForeignKeyViolation,
        &[
            "INSERT INTO issue_label VALUES ('a','bissue','test')",
            "INSERT INTO issue_label VALUES ('b','bissue','test')",
        ],
    )
    .await;
}
