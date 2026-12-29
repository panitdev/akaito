use super::*;
use crate::product::{Receipt, runs::Delivery, scope::Scope, views::ThreadQuery};
use pyratite::IdentityId;

struct Fixture {
    w: Uuid,
    owner: IdentityId,
    d: Uuid,
    machine: Uuid,
    settings: Value,
}

impl Fixture {
    async fn new(db: &SqlitePool) -> Self {
        let [w, h, s, machine, repo] = std::array::from_fn(|_| Uuid::new_v4());
        let owner = IdentityId::new();
        let mut tx = db.begin().await.unwrap();
        sqlx::raw_sql(&format!("INSERT INTO workspace(workspace_id,owner_identity_id,name,owner_actor_id,system_actor_id)
            VALUES('{w}','{owner}','team','{h}','{s}');
            INSERT INTO actor(workspace_id,id,kind,name,name_key) VALUES
                ('{w}','{h}','human','Human','human'),('{w}','{s}','system','System','system');
            INSERT INTO daemon(workspace_id,id,name,paired_at,credential_hash) VALUES('{w}','{machine}','PC',1,randomblob(32));
            INSERT INTO repository(workspace_id,id,daemon_id,name) VALUES('{w}','{repo}','{machine}','repo');
            INSERT INTO provider_key VALUES('{w}','openai',randomblob(12),randomblob(32));"))
            .execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        let settings = json!({"name":"팀","coordinator_name":null,"repository_id":repo,"runtime":"fake","run_limit":2});
        let mut fixture = Self {
            w,
            owner,
            d: Uuid::nil(),
            machine,
            settings,
        };
        let mut settings = fixture.settings.clone();
        settings["coordinator"] = json!({"provider":"openai","model":"fixture"});
        fixture.d = fixture
            .act(
                db,
                json!({"action":"create_department","settings":settings}),
            )
            .await
            .department_id
            .parse()
            .unwrap();
        fixture
    }

    async fn act(&self, db: &SqlitePool, action: Value) -> Receipt {
        dispatch::human(
            db,
            self.owner,
            self.w,
            Uuid::new_v4(),
            serde_json::from_value(action).unwrap(),
        )
        .await
        .unwrap()
    }
    async fn chat(&self, db: &SqlitePool, text: &str) -> Uuid {
        self.act(
            db,
            json!({"action":"chat","department_id":self.d,"body":text}),
        )
        .await
        .run_id
        .unwrap()
        .parse()
        .unwrap()
    }
    async fn connect(&self, db: &SqlitePool, at: i64) {
        sqlx::query("UPDATE daemon SET connection_id=?,last_seen_at=? WHERE id=?")
            .bind(Uuid::new_v4().to_string())
            .bind(at)
            .bind(self.machine.to_string())
            .execute(db)
            .await
            .unwrap();
    }
    async fn detail(&self, db: &SqlitePool) -> Value {
        let mut owner = Scope::owner_read(db, self.owner, self.w).await.unwrap();
        json!(
            owner
                .department_detail(
                    self.d,
                    ThreadQuery {
                        stream: None,
                        messages_before: None,
                        attempts_before: None,
                        activity_before: None
                    }
                )
                .await
                .unwrap()
        )
    }
}

fn call(id: &str, name: &str, arguments: Value) -> Call {
    Call {
        id: id.into(),
        name: name.into(),
        arguments,
    }
}
async fn setup() -> (tempfile::TempDir, SqlitePool, Fixture, Job) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::open_database(dir.path().join("test.db"))
        .await
        .unwrap();
    let f = Fixture::new(&db).await;
    let id = f.chat(&db, "first").await;
    let job = claim(&db, 0).await.unwrap().unwrap();
    assert_eq!(id, job.id);
    (dir, db, f, job)
}

#[tokio::test]
async fn offline_delegation_restart_flap_and_single_wakeup() {
    let (_dir, db, f, job) = setup().await;
    let mut runner = Runner {
        pool: &db,
        job: &job,
    };
    assert!(runner.context("").await.unwrap().contains("first"));
    let create = || {
        call(
            "1",
            "create_issue",
            json!({"title":"inspect","body":"details"}),
        )
    };
    let receipt = runner.tool(create()).await.unwrap();
    assert_eq!(receipt, runner.tool(create()).await.unwrap());
    let issue = serde_json::from_str::<Value>(&receipt).unwrap()["issue_id"].clone();
    let start = || call("2", "start_issue", json!({"issue_id":issue}));
    assert!(
        runner
            .tool(start())
            .await
            .unwrap()
            .contains("machine_offline")
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM run")
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM command")
            .fetch_one(&db)
            .await
            .unwrap(),
        0
    );
    let notify = || {
        call(
            "3",
            "notify_when_online",
            json!({"note":"continue inspect","issue_id":issue}),
        )
    };
    assert!(runner.tool(notify()).await.unwrap().contains("pending"));
    assert!(runner.tool(notify()).await.unwrap().contains("pending"));
    let now = now_ms();
    f.connect(&db, now - 11000).await;
    wakeup::scan(&db, now, true).await.unwrap();
    assert_eq!(
        f.detail(&db).await["pending_wakeup"]["note"],
        "continue inspect"
    );
    sqlx::query("UPDATE daemon SET connection_id=NULL")
        .execute(&db)
        .await
        .unwrap();
    recover(&db).await.unwrap();
    assert_eq!(runner.tool(create()).await, Err(Failure::Canceled));
    assert_eq!(
        f.detail(&db).await["thread"]["attempts"]["items"][0]["status"],
        "interrupted"
    );
    f.connect(&db, now).await;
    f.connect(&db, now + 5000).await;
    wakeup::scan(&db, now + 14999, true).await.unwrap();
    assert!(claim(&db, 0).await.unwrap().is_none());
    let (a, b) = tokio::join!(
        wakeup::scan(&db, now + 15000, true),
        wakeup::scan(&db, now + 15000, true)
    );
    a.unwrap();
    b.unwrap();
    recover(&db).await.unwrap();
    let wake = claim(&db, 0).await.unwrap().unwrap();
    let mut runner = Runner {
        pool: &db,
        job: &wake,
    };
    assert!(
        runner
            .context("")
            .await
            .unwrap()
            .contains("continue inspect")
    );
    let detail = f.detail(&db).await;
    assert!(detail["pending_wakeup"].is_null());
    assert_eq!(detail["last_wakeup"]["run_id"], json!(wake.id));
    assert_eq!(detail["last_wakeup"]["outcome"], "fired");
    assert!(runner.tool(notify()).await.unwrap().contains("online"));
    let worker = runner.tool(start()).await.unwrap();
    assert!(worker.contains("run_id"), "{worker}");
    assert!(
        !finish(&db, f.w, wake.id, Outcome::Succeeded, "stop", "done")
            .await
            .unwrap()
    );
    wakeup::scan(&db, now + 16000, true).await.unwrap();
    assert!(claim(&db, 0).await.unwrap().is_none());
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT sum(builtin),sum(NOT builtin),count(distinct initiated_by) FROM run",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(counts, (2, 1, 1));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM command")
            .fetch_one(&db)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn old_settings_followups_stop_and_workspace_isolation() {
    let (_dir, db, f, job) = setup().await;
    f.act(
        &db,
        json!({"action":"update_department","department_id":f.d,"settings":f.settings}),
    )
    .await;
    assert_eq!(
        f.detail(&db).await["department"]["coordinator_config"]["model"],
        "fixture"
    );
    let other = Fixture::new(&db).await;
    let foreign = other
        .act(
            &db,
            json!({"action":"create_issue","department_id":other.d,"title":"private","body":""}),
        )
        .await;
    let second = other.chat(&db, "foreign").await;
    assert_eq!(claim(&db, 0).await.unwrap().unwrap().id, second);
    let mut runner = Runner {
        pool: &db,
        job: &job,
    };
    assert_eq!(f.chat(&db, "second").await, job.id);
    let prompt = runner.context("").await.unwrap();
    assert!(!prompt.contains("second") && !prompt.contains("foreign"));
    assert!(
        runner
            .tool(call(
                "a",
                "read_issue",
                json!({"issue_id":foreign.issue_id})
            ))
            .await
            .unwrap()
            .contains("not_found")
    );
    runner.event(Event::Text("one".into())).await.unwrap();
    assert!(
        finish(&db, f.w, job.id, Outcome::Succeeded, "stop", "one")
            .await
            .unwrap()
    );
    assert!(runner.context("one").await.unwrap().contains("second"));
    f.act(&db, json!({"action":"stop_run","target_run_id":job.id}))
        .await;
    runner
        .event(Event::Text("already streamed".into()))
        .await
        .unwrap();
    assert_eq!(
        runner.tool(call("b", "list_issues", json!({}))).await,
        Err(Failure::Canceled)
    );
    assert!(
        !finish(&db, f.w, job.id, Outcome::Succeeded, "stop", "late")
            .await
            .unwrap()
    );
    assert_eq!(
        f.detail(&db).await["thread"]["attempts"]["items"][0]["status"],
        "canceled"
    );
    let tail:Vec<String>=sqlx::query_scalar(
        "SELECT json_extract(payload,'$.type') FROM run_event WHERE workspace_id=? AND run_id=? ORDER BY seq DESC LIMIT 2",
    ).bind(f.w.to_string()).bind(job.id.to_string()).fetch_all(&db).await.unwrap();
    assert_eq!(tail, ["turn_finished", "text_delta"]);
    let id = f.chat(&db, "again").await;
    f.act(&db, json!({"action":"stop_run","target_run_id":id}))
        .await;
    cancel_queued(&db).await.unwrap();
    assert!(claim(&db, 0).await.unwrap().is_none());
}

#[tokio::test]
async fn replacement_stale_cancel_expiry_revocation_and_switch() {
    for outcome in ["expired", "revoked", "switched", "canceled"] {
        let (_dir, db, f, job) = setup().await;
        let mut runner = Runner {
            pool: &db,
            job: &job,
        };
        let mut request = Value::Null;
        for note in ["old", "new"] {
            runner
                .tool(call(note, "notify_when_online", json!({"note":note})))
                .await
                .unwrap();
            let detail = f.detail(&db).await;
            assert_eq!(detail["pending_wakeup"]["note"], note);
            if note == "new" {
                assert_eq!(detail["last_wakeup"]["outcome"], "replaced");
                f.act(
                    &db,
                    json!({"action":"cancel_wakeup","department_id":f.d,"request_id":request}),
                )
                .await;
                assert_eq!(f.detail(&db).await["pending_wakeup"]["note"], "new");
            }
            request = detail["pending_wakeup"]["request_id"].clone();
        }
        match outcome {
            "expired" => wakeup::scan(&db, now_ms() + 604_800_000, false)
                .await
                .unwrap(),
            "revoked" => {
                sqlx::query("UPDATE daemon SET credential_hash=NULL,revoked_at=?")
                    .bind(now_ms())
                    .execute(&db)
                    .await
                    .unwrap();
            }
            "switched" => {
                let mut settings = f.settings.clone();
                settings["coordinator"] = Value::Null;
                f.act(
                    &db,
                    json!({"action":"update_department","settings":settings,"department_id":f.d}),
                )
                .await;
            }
            _ => {
                f.act(
                    &db,
                    json!({"action":"cancel_wakeup","department_id":f.d,"request_id":request}),
                )
                .await;
            }
        }
        let detail = f.detail(&db).await;
        assert!(detail["pending_wakeup"].is_null());
        assert_eq!(detail["last_wakeup"]["outcome"], outcome);
    }
}

#[tokio::test]
async fn reconnect_during_grace_rechecks_the_link_without_holding_a_writer() {
    let (_dir, db, f, job) = setup().await;
    let mut runner = Runner {
        pool: &db,
        job: &job,
    };
    let issue = f
        .act(
            &db,
            json!({"action":"create_issue","department_id":f.d,"title":"check","body":""}),
        )
        .await;
    f.connect(&db, now_ms()).await;
    sqlx::query("UPDATE daemon SET connection_id=NULL")
        .execute(&db)
        .await
        .unwrap();
    let start = runner.tool(call(
        "start",
        "start_issue",
        json!({"issue_id":issue.issue_id}),
    ));
    let reconnect = async {
        tokio::time::sleep(Duration::from_millis(30)).await;
        f.connect(&db, now_ms()).await;
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(start, reconnect)
    })
    .await
    .unwrap();
    assert!(result.unwrap().contains("run_id"));
}

#[tokio::test]
async fn executor_recovers_and_closes_a_run_without_a_usable_key() {
    let (_dir, db, f, job) = setup().await;
    let _executor = start(db.clone(), Keys::default()).await.unwrap();
    let next = f.chat(&db, "again").await;
    assert_ne!(job.id, next);
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let state: (String, Option<String>, bool) = sqlx::query_as(
                "SELECT status,native_stop_reason,credential_hash IS NULL FROM run WHERE id=?",
            )
            .bind(next.to_string())
            .fetch_one(&db)
            .await
            .unwrap();
            if state.0 == "failed" {
                assert_eq!(state.1.as_deref(), Some("key_rejected"));
                assert!(state.2);
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn message_worker_checks_presence_for_new_starts_and_replays_the_receipt() {
    let (_dir, db, f, job) = setup().await;
    let mut runner = Runner {
        pool: &db,
        job: &job,
    };
    let issue = f
        .act(
            &db,
            json!({"action":"create_issue","department_id":f.d,"title":"check","body":""}),
        )
        .await;
    let message = |id| {
        call(
            id,
            "message_worker",
            json!({"issue_id":issue.issue_id,"body":"확인"}),
        )
    };
    assert!(
        runner
            .tool(message("1"))
            .await
            .unwrap()
            .contains("machine_offline")
    );
    f.connect(&db, now_ms()).await;
    let reply = runner.tool(message("1")).await.unwrap();
    let start: Receipt = serde_json::from_str(&reply).unwrap();
    assert_eq!(start.delivery, Some(Delivery::Prompt));
    sqlx::query("UPDATE daemon SET connection_id=NULL")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(runner.tool(message("1")).await.unwrap(), reply);
    let queued: Receipt = serde_json::from_str(&runner.tool(message("2")).await.unwrap()).unwrap();
    assert_eq!(queued.delivery, Some(Delivery::Queued));
    assert_eq!(start.run_id, queued.run_id);
    recover(&db).await.unwrap();
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agent_call WHERE state = 'pending' AND input_prefix = ?",
    )
    .bind("팀 (coordinator)\n")
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(pending, 2);
}
