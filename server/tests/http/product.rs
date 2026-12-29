use super::*;
use akaito_server::product::{
    ErrorCode, dispatch,
    runs::{RunStatus, finish_run, mark_running, reserve_start},
    scope::RunCredential,
};
use sqlx::SqlitePool;
use support::{Team, TestWorkspace};

const KEY: &str = "idempotency-key";

async fn setup(root: &Path) -> (Router, SqlitePool, String, TestWorkspace) {
    let app = app(root).await;
    let pool = open_database(root.join("data/app.db")).await.unwrap();
    let cookie = register(&app, "mina", "Mina").await;
    let user = get(&app, "/api/session", &cookie).await;
    let owner = serde_json::from_value(user["identity_id"].clone()).unwrap();
    let ws = TestWorkspace::create(&pool, owner).await;
    (app, pool, cookie, ws)
}

impl TestWorkspace {
    fn path(&self, suffix: &str) -> String {
        format!("/api/workspaces/{}/{suffix}", self.workspace_id)
    }

    fn action(&self, cookie: &str, key: Uuid, body: Value) -> Request<Body> {
        let mut req = request(&self.path("actions"), cookie, Some(body));
        req.headers_mut()
            .insert(EXPECTED, self.identity.to_string().parse().unwrap());
        req.headers_mut()
            .insert(KEY, key.to_string().parse().unwrap());
        req
    }

    async fn running(&self, pool: &SqlitePool, run: Uuid, secret: [u8; 32]) -> RunCredential {
        let start = reserve_start(pool, self.workspace_id, self.daemon_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(start.run_id, run);
        mark_running(pool, self.workspace_id, self.daemon_id, run, secret)
            .await
            .unwrap();
        RunCredential::new(self.workspace_id, self.daemon_id, run, secret)
    }
}

fn department(repository: Uuid) -> Value {
    json!({"action":"create_department","settings":{
        "name":"개발", "coordinator_name":"한별", "runtime":"fake", "repository_id":repository
    }})
}

fn items(page: &Value) -> &[Value] {
    page["items"].as_array().unwrap()
}

async fn submit(app: &Router, req: Request<Body>) -> Value {
    let (_, bytes) = send(app, req, 200).await;
    serde_json::from_slice(&bytes).unwrap()
}

async fn reject(app: &Router, req: Request<Body>, status: u16, code: &str) {
    let (_, bytes) = send(app, req, status).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({"code":code})
    );
}

async fn tool(
    pool: &SqlitePool,
    credential: &RunCredential,
    key: Uuid,
    payload: Value,
) -> Result<Value, ErrorCode> {
    let bytes = serde_json::to_vec(&payload).unwrap();
    let reply = dispatch::agent(pool, credential, key, &bytes).await?;
    Ok(serde_json::to_value(reply).unwrap())
}

#[tokio::test]
async fn action_guards_run_before_writes_and_failed_writes_leave_no_receipt() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let key = Uuid::new_v4();
    let input = department(ws.repository_id);
    let valid = || ws.action(&cookie, key, input.clone());
    send(&app, request(&ws.path("departments"), "", None), 401).await;
    send(&app, ws.action("", key, input.clone()), 401).await;
    for (field, value, status) in [
        ("origin", "https://other.example", 403),
        (CSRF, "0", 401),
        (EXPECTED, Uuid::new_v4().to_string().as_str(), 412),
        ("content-type", "text/plain", 415),
    ] {
        let mut req = valid();
        req.headers_mut().insert(field, value.parse().unwrap());
        send(&app, req, status).await;
    }
    for (field, status) in [(CSRF, 401), (EXPECTED, 412)] {
        let mut missing = valid();
        missing.headers_mut().remove(field);
        send(&app, missing, status).await;
        let mut repeated = valid();
        let value = repeated.headers()[field].clone();
        repeated.headers_mut().append(field, value);
        send(&app, repeated, status).await;
    }
    send(
        &app,
        request(&ws.path("actions"), &cookie, Some(json!({}))),
        412,
    )
    .await;
    let mut duplicate = valid();
    duplicate
        .headers_mut()
        .append(KEY, key.to_string().parse().unwrap());
    reject(&app, duplicate, 422, "invalid_input").await;
    for value in [None, Some("bad"), Some(&format!("{key}, {key}"))] {
        let mut req = valid();
        req.headers_mut().remove(KEY);
        if let Some(value) = value {
            req.headers_mut().insert(KEY, value.parse().unwrap());
        }
        reject(&app, req, 422, "invalid_input").await;
    }
    for field in [
        "actor_id",
        "workspace_id",
        "initiated_by",
        "run_id",
        "approval",
    ] {
        let mut forged = input.clone();
        forged[field] = json!(Uuid::new_v4());
        reject(&app, ws.action(&cookie, key, forged), 422, "invalid_input").await;
    }
    for raw in [
        input
            .to_string()
            .replacen('{', r#"{"action":"create_department","#, 1),
        input
            .to_string()
            .replace(r#""name":"#, r#""name":"A","name":"#),
        r#"{"tool":"list_issues"}"#.into(),
    ] {
        let mut req = valid();
        *req.body_mut() = Body::from(raw);
        reject(&app, req, 422, "invalid_input").await;
    }
    send(
        &app,
        request(
            &ws.path("tools"),
            &cookie,
            Some(json!({"tool":"list_issues"})),
        ),
        404,
    )
    .await;
    sqlx::query(
        "CREATE TRIGGER fail_receipt BEFORE INSERT ON action_receipt
         BEGIN SELECT RAISE(ABORT, 'database details'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    reject(&app, valid(), 500, "internal").await;
    let path = ws.path("departments");
    assert!(items(&get(&app, &path, &cookie).await).is_empty());
    sqlx::query("DROP TRIGGER fail_receipt")
        .execute(&pool)
        .await
        .unwrap();
    let receipt = submit(&app, valid()).await;
    assert_eq!(submit(&app, valid()).await, receipt);
    let departments = get(&app, &path, &cookie).await;
    assert_eq!(items(&departments).len(), 1);
    assert_eq!(items(&departments)[0]["id"], receipt["department_id"]);
    let mut changed = input.clone();
    changed["settings"]["name"] = json!("Changed");
    reject(
        &app,
        ws.action(&cookie, key, changed),
        409,
        "idempotency_conflict",
    )
    .await;
    reject(
        &app,
        ws.action(&cookie, Uuid::new_v4(), input.clone()),
        409,
        "department_name_taken",
    )
    .await;
    send(
        &app,
        request("/auth/v1/logout", &cookie, Some(json!({}))),
        204,
    )
    .await;
    send(&app, valid(), 401).await;
}

#[tokio::test]
async fn product_reads_writes_and_replay_check_the_owner_workspace_and_target() {
    let root = tempdir().unwrap();
    let (app, pool, mina, ws) = setup(root.path()).await;
    let jun = register(&app, "jun", "Jun").await;
    let session = get(&app, "/api/session", &jun).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let local = Team::create(&pool, &ws, 1).await;
    let sibling = Team::create(&pool, &ws, 2).await;
    let foreign = Team::create(&pool, &other, 3).await;
    let key = Uuid::new_v4();
    let comment = json!({"action":"comment","issue_id":local.issue,"body":"test"});
    let posted = submit(&app, ws.action(&mina, key, comment.clone())).await;
    send(&app, ws.action(&jun, key, comment.clone()), 412).await;
    let mut replay = ws.action(&jun, key, comment.clone());
    replay.headers_mut().insert(
        EXPECTED,
        session["identity_id"].as_str().unwrap().parse().unwrap(),
    );
    reject(&app, replay, 404, "not_found").await;
    reject(&app, other.action(&mina, key, comment), 404, "not_found").await;
    for path in [
        "departments".to_owned(),
        "issues".to_owned(),
        format!("departments/{}", local.id),
        format!("departments/{}/calls", local.id),
        format!("issues/{}", local.issue),
        format!("issues/{}/candidates?q=Fix", local.issue),
    ] {
        reject(&app, request(&ws.path(&path), &jun, None), 404, "not_found").await;
    }
    for path in [
        format!("departments/{}", foreign.id),
        format!("departments/{}/calls", foreign.id),
        format!("issues/{}", foreign.issue),
        format!("issues/{}/candidates?q=Fix", foreign.issue),
        format!(
            "issues/{}/candidates?q=Fix&before={}",
            local.issue, foreign.issue
        ),
        format!("departments?before={}", foreign.id),
        format!("issues?department_id={}", foreign.id),
        format!("issues?before={}", foreign.issue),
        format!("issues?department_id={}&before={}", local.id, sibling.issue),
        format!(
            "departments/{}?messages_before={}",
            local.id, foreign.origin
        ),
        format!("issues/{}?messages_before={}", local.issue, local.origin),
        format!(
            "issues/{}?attempts_before={}",
            local.issue, sibling.worker_run
        ),
        format!(
            "issues/{}?activity_before={}",
            local.issue,
            posted["message_id"].as_str().unwrap()
        ),
    ] {
        reject(
            &app,
            request(&ws.path(&path), &mina, None),
            404,
            "not_found",
        )
        .await;
    }
    for path in [
        "departments?actor_id=forged".to_owned(),
        format!("departments/{}/calls?before=x", local.id),
        format!("departments/{}/calls?actor_id=forged", local.id),
        format!("issues?before={0}&before={0}", local.issue),
        format!("issues/{}?activity_before=x", local.issue),
        format!("issues/{}/candidates?q=a&q=b", local.issue),
    ] {
        reject(
            &app,
            request(&ws.path(&path), &mina, None),
            422,
            "invalid_input",
        )
        .await;
    }
    for action in [
        department(other.repository_id),
        json!({"action":"chat","department_id":foreign.id,"body":"test"}),
        json!({"action":"start_issue","issue_id":foreign.issue}),
        json!({"action":"stop_run","target_run_id":foreign.worker_run}),
        json!({"action":"create_issue","department_id":local.id,"title":"test","body":"",
               "origin_message_id":foreign.origin}),
    ] {
        reject(
            &app,
            ws.action(&mina, Uuid::new_v4(), action),
            404,
            "not_found",
        )
        .await;
    }
    let matches = get(
        &app,
        &ws.path(&format!("issues/{}/candidates?q=fIX", local.issue)),
        &mina,
    )
    .await;
    assert_eq!(items(&matches).len(), 1);
    assert_eq!(matches["items"][0]["id"], json!(sibling.issue));
    let lead = |payload| tool(&pool, &local.coordinator, Uuid::new_v4(), payload);
    let own = get(
        &app,
        &ws.path(&format!("issues?department_id={}", local.id)),
        &mina,
    )
    .await;
    assert_eq!(items(&own).len(), 1);
    assert_eq!(own["items"][0]["id"], json!(local.issue));
    assert_eq!(lead(json!({"tool":"list_issues"})).await.unwrap(), own);
    for target in [sibling, foreign] {
        for payload in [
            json!({"tool":"list_issues","before":target.issue}),
            json!({"tool":"read_issue","issue_id":target.issue}),
            json!({"tool":"stop_run","target_run_id":target.worker_run}),
        ] {
            assert_eq!(lead(payload).await, Err(ErrorCode::NotFound));
        }
    }
    let stop = lead(json!({"tool":"stop_run","target_run_id":local.worker_run}))
        .await
        .unwrap();
    let same = ws.action(
        &mina,
        Uuid::new_v4(),
        json!({"action":"stop_run","target_run_id":local.worker_run}),
    );
    assert_eq!(submit(&app, same).await, stop);
}

#[tokio::test]
async fn calls_and_issue_messages_refresh_together_without_replaying_delivery() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other = Team::create(&pool, &ws, 2).await;
    let calls = ws.path(&format!("departments/{}/calls", team.id));
    let sibling = ws.path(&format!("departments/{}/calls", other.id));
    let log = ws.path(&format!("issues/{}?stream=log", team.issue));
    let empty = json!({"items":[], "next_before":null});
    send(&app, request(&calls, "", None), 401).await;
    let body = "🦉 @Tansy 확인";
    let note = json!({"action":"thread_comment","issue_id":team.issue,"body":body});
    submit(&app, ws.action(&cookie, Uuid::new_v4(), note)).await;
    let plain = get(&app, &log, &cookie).await["thread"]["messages"]["items"][0].clone();
    assert!(plain.get("addressed_to").is_none());
    assert_eq!(get(&app, &calls, &cookie).await, empty);

    let key = Uuid::new_v4();
    let call = || {
        tool(
            &pool,
            &team.coordinator,
            key,
            json!({"tool":"message_worker","issue_id":team.issue,"body":body}),
        )
    };
    let receipt = call().await.unwrap();
    assert_eq!(receipt["delivery"], "queued");
    let target = json!({"id":team.worker_id,"kind":"worker","name":"Tansy"});
    let page = get(&app, &calls, &cookie).await;
    let id = page["items"][0]["id"].as_str().unwrap();
    assert_eq!(get(&app, &sibling, &cookie).await, empty);
    assert_eq!(
        get(&app, &format!("{calls}?before={id}"), &cookie).await,
        empty
    );
    reject(
        &app,
        request(&format!("{sibling}?before={id}"), &cookie, None),
        404,
        "not_found",
    )
    .await;

    for state in ["pending", "missed"] {
        if state == "missed" {
            let stop = json!({"action":"stop_run","target_run_id":team.worker_run});
            submit(&app, ws.action(&cookie, Uuid::new_v4(), stop)).await;
        }
        assert_eq!(call().await.unwrap(), receipt);
        let detail = get(&app, &log, &cookie).await;
        let messages = items(&detail["thread"]["messages"]);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0], plain);
        let message = &messages[1];
        assert_eq!(message["id"], receipt["message_id"]);
        assert_eq!(message["delivery"], "none");
        assert_eq!(message["delivery_run_id"], Value::Null);
        assert_eq!(
            message["addressed_to"],
            json!([{"actor":target,"state":state}])
        );
        assert_eq!(
            message["mentions"],
            json!([{
                "start":2,"end":8,"actor_id":team.worker_id,"kind":"worker","name":"Tansy"
            }])
        );
        assert_eq!(
            get(&app, &calls, &cookie).await,
            json!({
                "items":[{
                    "id":id, "message_id":message["id"], "exchange_id":team.coordinator_run,
                    "sender":{"id":team.coordinator_id,"kind":"coordinator","name":"개발1"},
                    "target":target, "issue":{"id":team.issue,"number":1,"title":"Fix"},
                    "body":body, "mentions":message["mentions"], "state":state,
                    "created_at":message["created_at"]
                }],
                "next_before":null
            })
        );
    }
}

#[tokio::test]
async fn owner_and_live_tools_share_attributed_history_without_mention_loops() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let post = |action| submit(&app, ws.action(&cookie, Uuid::new_v4(), action));
    let created = post(department(ws.repository_id)).await;
    let department_id = created["department_id"].as_str().unwrap();
    let home_path = ws.path(&format!("departments/{department_id}"));
    let chat =
        post(json!({"action":"chat","department_id":department_id,"body":"문제를 확인해 주세요."}))
            .await;
    assert_eq!(chat["delivery"], "prompt");
    let parent = chat["run_id"].as_str().unwrap().parse().unwrap();
    let coordinator = ws.running(&pool, parent, [1; 32]).await;
    let lead = |payload| tool(&pool, &coordinator, Uuid::new_v4(), payload);
    let create = json!({"tool":"create_issue","title":"Retry","body":"Check reconnects"});
    for field in [
        "actor_id",
        "name",
        "initiated_by",
        "run_id",
        "role",
        "approval",
        "credential",
    ] {
        let mut forged = create.clone();
        forged[field] = json!(ws.actor_id);
        assert_eq!(lead(forged).await, Err(ErrorCode::InvalidInput));
    }
    let duplicate = br#"{"tool":"create_issue","title":"A","title":"B","body":""}"#;
    assert_eq!(
        dispatch::agent(&pool, &coordinator, Uuid::new_v4(), duplicate)
            .await
            .unwrap_err(),
        ErrorCode::InvalidInput
    );
    let create_key = Uuid::new_v4();
    let open = || tool(&pool, &coordinator, create_key, create.clone());
    let opened = open().await.unwrap();
    assert_eq!(open().await.unwrap(), opened);
    let issue = opened["issue_id"].as_str().unwrap();
    let path = ws.path(&format!("issues/{issue}"));
    let comment = lead(json!({"tool":"comment","issue_id":issue,"body":"🦉 @개발 확인"}))
        .await
        .unwrap();
    assert_eq!(comment["delivery"], "none");
    let idle = get(&app, &path, &cookie).await;
    assert_eq!(idle["issue"]["number"], 1);
    assert!(idle["issue"]["worker"].is_null());
    assert_eq!(idle["thread"]["attempts"]["items"], json!([]));
    let started = lead(json!({"tool":"start_issue","issue_id":issue}))
        .await
        .unwrap();
    let child = started["run_id"].as_str().unwrap().parse().unwrap();
    let worker = ws.running(&pool, child, [2; 32]).await;
    let work = |payload| tool(&pool, &worker, Uuid::new_v4(), payload);
    let start_key = Uuid::new_v4();
    let button = json!({"action":"start_issue","issue_id":issue});
    let start = || submit(&app, ws.action(&cookie, start_key, button.clone()));
    assert_eq!(start().await, started);
    let second = post(
        json!({"action":"create_issue","department_id":department_id,"title":"More","body":""}),
    )
    .await;
    let next_path = ws.path(&format!("issues/{}", second["issue_id"].as_str().unwrap()));
    let next = get(&app, &next_path, &cookie).await;
    assert_eq!(next["issue"]["opened_by"]["id"], json!(ws.actor_id));
    assert_eq!(next["issue"]["initiated_by"], next["issue"]["opened_by"]);
    assert_eq!(next["issue"]["run_id"], Value::Null);
    assert_eq!(
        work(json!({"tool":"read_issue","issue_id":second["issue_id"]})).await,
        Err(ErrorCode::NotFound)
    );
    assert_eq!(
        work(json!({"tool":"list_issues"})).await,
        Err(ErrorCode::Forbidden)
    );
    assert_eq!(
        work(json!({"tool":"start_issue","issue_id":issue})).await,
        Err(ErrorCode::Forbidden)
    );
    let human = post(json!({"action":"comment","issue_id":issue,"body":"Run tests"})).await;
    assert_eq!(human["delivery"], "queued");
    let update = work(json!({"tool":"comment","issue_id":issue,"body":"@한별 확인했습니다."}))
        .await
        .unwrap();
    assert_eq!(update["delivery"], "none");
    let review_key = Uuid::new_v4();
    let request_review = json!({"tool":"request_review","issue_id":issue});
    let review = || tool(&pool, &worker, review_key, request_review.clone());
    review().await.unwrap();
    let read = json!({"tool":"read_issue","issue_id":issue});
    let detail = work(read.clone()).await.unwrap();
    assert_eq!(detail["issue"]["status"], "in_review");
    let owner_detail = |mut agent: serde_json::Value| {
        assert!(agent.get("known_labels").is_none());
        agent["known_labels"] = json!([]);
        assert!(agent.get("related").is_none());
        assert_eq!(
            agent.as_object_mut().unwrap().remove("related_numbers"),
            Some(json!([]))
        );
        agent["related"] = json!([]);
        agent
    };
    assert_eq!(
        owner_detail(detail.clone()),
        get(&app, &path, &cookie).await
    );
    let comments = work(json!({"tool":"read_issue","issue_id":issue,"stream":"comments"}))
        .await
        .unwrap();
    assert_eq!(
        owner_detail(comments.clone()),
        get(&app, &format!("{path}?stream=comments"), &cookie).await
    );
    let notes = items(&comments["thread"]["messages"]);
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["id"], comment["message_id"]);
    assert_eq!(notes[1]["id"], update["message_id"]);
    assert!(
        notes
            .iter()
            .all(|m| m["stream"] == "comments" && m["delivery"] == "none")
    );
    let first_event = detail["thread"]["activity"]["items"][0]["id"]
        .as_str()
        .unwrap();
    let anchor = human["message_id"].as_str().unwrap();
    let older = lead(json!({"tool":"read_issue","issue_id":issue,
        "messages_before":anchor,"attempts_before":child,"activity_before":first_event}))
    .await
    .unwrap();
    assert_eq!(items(&older["thread"]["messages"]).len(), 1);
    assert_eq!(older["thread"]["attempts"]["items"], json!([]));
    assert_eq!(older["thread"]["activity"]["items"], json!([]));
    let url = format!(
        "{path}?messages_before={anchor}&attempts_before={child}&activity_before={first_event}"
    );
    assert_eq!(get(&app, &url, &cookie).await, owner_detail(older));
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    for (run, result) in [(parent, "Delegated"), (child, "@개발 완료")] {
        finish_run(
            &mut tx,
            ws.workspace_id,
            ws.daemon_id,
            run,
            RunStatus::Succeeded,
            None,
            result,
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    assert_eq!(open().await, Err(ErrorCode::Unauthorized));
    assert_eq!(review().await, Err(ErrorCode::Unauthorized));
    assert_eq!(work(read).await, Err(ErrorCode::Unauthorized));
    assert_eq!(start().await, started);
    post(json!({"action":"set_status","issue_id":issue,"status":"done"})).await;
    post(json!({"action":"update_department","department_id":department_id,"settings":{
        "name":"서버","coordinator_name":"별","runtime":"fake","run_limit":2,"repository_id":ws.repository_id
    }})).await;

    let home = get(&app, &home_path, &cookie).await;
    let detail = get(&app, &path, &cookie).await;
    let lead = &home["department"]["coordinator"];
    let worker = &detail["issue"]["worker"];
    assert_eq!(lead["name"], "별");
    assert_eq!(lead["kind"], "coordinator");
    assert_eq!(worker["kind"], "worker");
    assert_eq!(detail["issue"]["opened_by"], *lead);
    assert_eq!(detail["issue"]["initiated_by"]["id"], json!(ws.actor_id));
    assert_eq!(detail["issue"]["run_id"], chat["run_id"]);
    assert_eq!(detail["issue"]["origin_message_id"], chat["message_id"]);
    assert_eq!(detail["issue"]["status"], "done");
    let messages = items(&detail["thread"]["messages"]);
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["actor"], *lead);
    assert_eq!(messages[0]["run_id"], chat["run_id"]);
    assert_eq!(messages[0]["mentions"][0]["name"], "서버");
    assert_eq!(messages[1]["actor"]["id"], json!(ws.actor_id));
    assert!(messages[1]["run_id"].is_null());
    assert_eq!(messages[2]["mentions"][0]["name"], "별");
    assert_eq!(messages[3]["kind"], "result");
    assert_eq!(messages[3]["body"], "@개발 완료");
    let log = get(&app, &format!("{path}?stream=log"), &cookie).await;
    assert_eq!(
        items(&log["thread"]["messages"]),
        [messages[1].clone(), messages[3].clone()]
    );
    assert_eq!(messages[1]["stream"], "log");
    assert_eq!(messages[3]["stream"], "log");
    for message in &messages[2..] {
        assert_eq!(message["actor"], *worker);
        assert_eq!(message["run_id"], started["run_id"]);
    }
    let activity = items(&detail["thread"]["activity"]);
    for event in activity.iter().chain(messages) {
        assert_eq!(event["initiated_by"]["id"], json!(ws.actor_id));
    }
    let changes: Vec<_> = activity
        .iter()
        .filter(|e| e["action"] == "status_changed")
        .map(|e| json!([e["actor"]["id"], e["run_id"], e["after"]]))
        .collect();
    assert_eq!(
        changes,
        [
            json!([lead["id"], parent, "in_progress"]),
            json!([worker["id"], child, "in_review"]),
            json!([ws.actor_id, null, "done"]),
        ]
    );
    let attempts = items(&detail["thread"]["attempts"]);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0]["parent_run_id"], chat["run_id"]);
    assert_eq!(items(&home["thread"]["attempts"]).len(), 1);
    let home_messages = items(&home["thread"]["messages"]);
    assert_eq!(home_messages.len(), 3);
    assert!(home_messages.iter().all(|m| m["stream"] == "log"));
    assert_eq!(home_messages[1]["actor"], *lead);
    let notice = &home_messages[2];
    assert_eq!(notice["kind"], "notice");
    assert_eq!(notice["actor"]["kind"], "system");
    assert_eq!(notice["linked_issue_id"], issue);
    assert_eq!(notice["source_run_id"], started["run_id"]);
    assert_eq!(notice["source_status"], "succeeded");
    assert_eq!(notice["delivery"], "none");
    assert!(
        reserve_start(&pool, ws.workspace_id, ws.daemon_id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn provider_routes_check_session_workspace_csrf_and_identity() {
    use axum::http::Method;
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let foreign = TestWorkspace::create(&pool, pyratite::IdentityId::new()).await;
    let path = ws.path("providers");
    let list = get(&app, &path, &cookie).await;
    assert_eq!(list["openai"], json!({"configured":false}));
    assert_eq!(list["anthropic"], json!({"configured":false}));
    assert!(list["available"].is_boolean());
    send(&app, request(&path, "", None), 401).await;
    for suffix in ["providers", "providers/openai/models"] {
        send(&app, request(&foreign.path(suffix), &cookie, None), 404).await;
    }
    let write = |workspace: &TestWorkspace, method: Method| {
        let mut req = request(
            &workspace.path("providers/openai"),
            &cookie,
            Some(json!({"key":"test-only"})),
        );
        *req.method_mut() = method;
        req.headers_mut()
            .insert(EXPECTED, ws.identity.to_string().parse().unwrap());
        req
    };
    for method in [Method::PUT, Method::DELETE] {
        send(&app, write(&foreign, method.clone()), 404).await;
        let mut req = write(&ws, method.clone());
        req.headers_mut().remove(CSRF);
        send(&app, req, 401).await;
        let mut req = write(&ws, method);
        req.headers_mut().remove(EXPECTED);
        send(&app, req, 412).await;
    }
    sqlx::query("INSERT INTO provider_key VALUES(?,'openai',randomblob(12),randomblob(48))")
        .bind(ws.workspace_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        get(&app, &path, &cookie).await["openai"],
        json!({"configured":true})
    );
    send(&app, write(&ws, Method::DELETE), 200).await;
    assert_eq!(get(&app, &path, &cookie).await, list);
}

#[tokio::test]
async fn human_recipients_are_unique_scoped_and_only_comments_and_chat_route_mentions() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let sibling = Team::create(&pool, &ws, 2).await;
    let other = TestWorkspace::create(&pool, pyratite::IdentityId::new()).await;
    let foreign = Team::create(&pool, &other, 1).await;
    let post = |action| submit(&app, ws.action(&cookie, Uuid::new_v4(), action));
    let issue = team.issue;
    let body = "@개발1 @Tansy @ＴＡＮＳＹ @개발2";
    let input = json!({"action":"comment","stream":"comments","issue_id":issue,"body":body});
    let key = Uuid::new_v4();
    let retry = || submit(&app, ws.action(&cookie, key, input.clone()));
    let sent = retry().await;
    assert_eq!(
        sent,
        json!({"department_id":team.id,"issue_id":issue,
        "message_id":sent["message_id"],"run_id":team.worker_run,"delivery":"queued"})
    );
    let comment_path = ws.path(&format!("issues/{issue}?stream=comments"));
    let lead = json!({"id":team.coordinator_id,"name":"개발1","kind":"coordinator"});
    let worker = json!({"id":team.worker_id,"name":"Tansy","kind":"worker"});
    for state in ["pending", "missed"] {
        if state == "missed" {
            post(json!({"action":"stop_run","target_run_id":team.coordinator_run})).await;
        }
        assert_eq!(retry().await, sent);
        let detail = get(&app, &comment_path, &cookie).await;
        let comments = items(&detail["thread"]["messages"]);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0]["id"], sent["message_id"]);
        assert_eq!(comments[0]["mentions"].as_array().unwrap().len(), 3);
        assert_eq!(
            comments[0]["addressed_to"],
            json!([
                {"actor":lead,"state":state},{"actor":worker,"state":"pending"}
            ])
        );
    }
    let note =
        post(json!({"action":"thread_comment","stream":"comments","issue_id":issue,"body":body}))
            .await;
    assert_eq!(note["delivery"], "none");
    let log =
        post(json!({"action":"comment","stream":"log","issue_id":issue,"body":"@개발1"})).await;
    assert_eq!(log["run_id"], json!(team.worker_run));
    let agent = tool(
        &pool,
        &team.worker,
        Uuid::new_v4(),
        json!({"tool":"comment","issue_id":issue,"body":body}),
    )
    .await
    .unwrap();
    assert_eq!(agent["delivery"], "none");
    let detail = get(&app, &comment_path, &cookie).await;
    let comments = items(&detail["thread"]["messages"]);
    assert_eq!(comments.len(), 3);
    assert!(
        comments[1..]
            .iter()
            .all(|m| m.get("addressed_to").is_none())
    );

    let room = post(json!({"action":"chat","department_id":team.id,"body":"@Tansy @tansy"})).await;
    assert_eq!(room["run_id"], Value::Null);
    let detail = get(&app, &ws.path(&format!("departments/{}", team.id)), &cookie).await;
    let last = items(&detail["thread"]["messages"]).last().unwrap();
    assert_eq!(last["id"], room["message_id"]);
    assert_eq!(
        last["addressed_to"],
        json!([{"actor":worker,"state":"pending"}])
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_call WHERE department_id <> ?")
            .bind(team.id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    for target in [sibling.worker_id, foreign.worker_id] {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM agent_call WHERE target_actor_id = ?"
            )
            .bind(target.to_string())
            .fetch_one(&pool)
            .await
            .unwrap(),
            0
        );
    }
    reject(
        &app,
        ws.action(
            &cookie,
            Uuid::new_v4(),
            json!({"action":"chat","department_id":foreign.id,"body":"@Tansy"}),
        ),
        404,
        "not_found",
    )
    .await;
}
