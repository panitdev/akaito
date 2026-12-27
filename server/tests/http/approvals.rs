use super::*;
use akaito_protocol::{Checkout, Outcome, RuntimeEvent, Server};
use akaito_server::daemon::{Connection, events, machines::disconnect};
use sqlx::SqlitePool;
use support::{Team, TestWorkspace};

struct Workspace {
    ws: TestWorkspace,
    team: Team,
    link: Connection,
    cookie: String,
}

async fn setup(root: &Path) -> (Router, SqlitePool, Workspace) {
    let app = app(root).await;
    let pool = open_database(root.join("data/app.db")).await.unwrap();
    let cookie = register(&app, "mina", "미나").await;
    let ws = Workspace::new(&app, &pool, cookie, None).await;
    (app, pool, ws)
}

impl Workspace {
    async fn new(
        app: &Router,
        pool: &SqlitePool,
        cookie: String,
        shared_run: Option<Uuid>,
    ) -> Self {
        let session = get(app, "/api/session", &cookie).await;
        let owner = serde_json::from_value(session["identity_id"].clone()).unwrap();
        let ws = TestWorkspace::create(pool, owner).await;
        let mut team = Team::create(pool, &ws, 1).await;
        let w = ws.workspace_id.to_string();
        if let Some(id) = shared_run {
            sqlx::query("UPDATE run SET id = ? WHERE workspace_id = ? AND id = ?")
                .bind(id.to_string())
                .bind(&w)
                .bind(team.worker_run.to_string())
                .execute(pool)
                .await
                .unwrap();
            team.worker_run = id;
        }
        // The two M1 runs have already launched. Attach the machine and
        // record both acknowledgements before submitting real runtime events.
        let link = Connection {
            workspace_id: ws.workspace_id,
            daemon_id: ws.daemon_id,
            connection_id: Uuid::new_v4(),
        };
        sqlx::query(
            "UPDATE daemon SET paired_at = 1, credential_hash = randomblob(32), connection_id = ?
             WHERE workspace_id = ? AND id = ?",
        )
        .bind(link.connection_id.to_string())
        .bind(&w)
        .bind(ws.daemon_id.to_string())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at, payload, acked_at)
             SELECT workspace_id, id, id, daemon_id, 'start', created_at, '{}', started_at
             FROM run WHERE workspace_id = ?",
        )
        .bind(&w)
        .execute(pool)
        .await
        .unwrap();
        Self {
            ws,
            team,
            link,
            cookie,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("/api/workspaces/{}/{path}", self.ws.workspace_id)
    }

    fn post(&self, path: &str, body: Value) -> Request<Body> {
        let mut req = request(path, &self.cookie, Some(body));
        req.headers_mut()
            .insert(EXPECTED, self.ws.identity.to_string().parse().unwrap());
        req
    }

    fn decide(&self, id: Uuid, decision: &str) -> Request<Body> {
        self.post(
            &self.url(&format!("approvals/{id}/decision")),
            json!({"decision":decision}),
        )
    }

    async fn record(&self, pool: &SqlitePool, run: Uuid, seq: i64, value: RuntimeEvent) {
        let ack = events::event(pool, self.link, run, seq, &value)
            .await
            .unwrap();
        assert!(matches!(ack, Server::EventAck { run_id, cursor, .. }
            if run_id == run && cursor == seq));
    }
}

fn pending(approval_id: Uuid, summary: &str) -> RuntimeEvent {
    RuntimeEvent::RequestPending {
        approval_id,
        native_id: format!("private-{approval_id}"),
        kind: "command".into(),
        summary: summary.into(),
        expires_at: i64::MAX,
    }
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

#[tokio::test]
async fn progress_is_bounded_contiguous_and_strips_private_fields() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let path = owner.url(&format!("runs/{run}/events"));
    let read = |after| request(&format!("{path}?after={after}"), &owner.cookie, None);
    assert_eq!(
        get(&app, &path, &owner.cookie).await,
        json!({"items":[],"next_after":0})
    );
    reject(&app, read(1), 404, "not_found").await;
    let start = RuntimeEvent::TurnStarted {
        native_ref: Some("private session".into()),
        history_lost: true,
        can_steer: false,
        checkout: Some(Checkout {
            base_revision: "f".repeat(40),
            branch: format!("akaito/{}", owner.team.tree),
        }),
    };
    owner.record(&pool, run, 1, start).await;
    for seq in 2..=50 {
        owner
            .record(
                &pool,
                run,
                seq,
                RuntimeEvent::TextDelta {
                    text: format!("진행 {seq}"),
                },
            )
            .await;
    }
    owner
        .record(
            &pool,
            run,
            51,
            RuntimeEvent::ToolFinished {
                native_id: "private tool".into(),
                summary: "완료".into(),
            },
        )
        .await;
    owner
        .record(
            &pool,
            run,
            52,
            RuntimeEvent::TurnFinished {
                outcome: Outcome::Succeeded,
                native_stop_reason: Some("private reason".into()),
                result: "separate message".into(),
            },
        )
        .await;
    // This malformed row has not advanced the acknowledged prefix.
    sqlx::query(
        "INSERT INTO run_event (workspace_id, run_id, seq, created_at, payload)
         VALUES (?, ?, 53, 1, '{\"type\":\"private runtime details\"}')",
    )
    .bind(owner.ws.workspace_id.to_string())
    .bind(run.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let first = get(&app, &path, &owner.cookie).await;
    assert_eq!(first["next_after"], 50);
    let items = first["items"].as_array().unwrap();
    assert_eq!(items.len(), 50);
    assert_eq!(
        items[0]["event"],
        json!({"type":"turn_started","history_lost":true,"can_steer":false})
    );
    for (index, row) in items.iter().enumerate() {
        assert_eq!(row.as_object().unwrap().len(), 3);
        assert_eq!(row["seq"], index + 1);
        assert!(row["created_at"].as_i64().unwrap() > 0);
        if index > 0 {
            assert_eq!(
                row["event"],
                json!({"type":"text_delta","text":format!("진행 {}", index+1)})
            );
        }
    }
    let last = submit(&app, read(50)).await;
    assert_eq!(last["next_after"], 52);
    assert_eq!(last["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        last["items"][0]["event"],
        json!({"type":"tool_finished","summary":"완료"})
    );
    assert_eq!(
        last["items"][1]["event"],
        json!({"type":"turn_finished","outcome":"succeeded"})
    );
    assert_eq!(
        submit(&app, read(52)).await,
        json!({"items":[],"next_after":52})
    );
    reject(&app, read(53), 404, "not_found").await;
    sqlx::query("UPDATE run SET event_cursor = 53 WHERE workspace_id = ? AND id = ?")
        .bind(owner.ws.workspace_id.to_string())
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    reject(&app, read(52), 500, "internal").await;
}

#[tokio::test]
async fn every_read_decision_and_replay_checks_the_owner_and_workspace_even_with_reused_ids() {
    let root = tempdir().unwrap();
    let (app, pool, a) = setup(root.path()).await;
    let run = a.team.worker_run;
    let b = Workspace::new(&app, &pool, a.cookie.clone(), Some(run)).await;
    let jun = register(&app, "jun", "Jun").await;
    let c = Workspace::new(&app, &pool, jun, None).await;
    let id = Uuid::new_v4();
    a.record(&pool, run, 1, pending(id, "A")).await;
    b.record(&pool, run, 1, pending(id, "B")).await;
    let solo = Uuid::new_v4();
    let home = a.team.coordinator_run;
    a.record(&pool, home, 1, pending(solo, "home")).await;
    let paths = [
        a.url("approvals"),
        a.url(&format!("approvals?run_id={run}")),
        a.url(&format!("runs/{run}/events")),
    ];
    for path in &paths {
        let mut no_session = request(path, "", None);
        no_session
            .headers_mut()
            .insert(header::AUTHORIZATION, "Bearer fixture".parse().unwrap());
        send(&app, no_session, 401).await;
        reject(&app, request(path, &c.cookie, None), 404, "not_found").await;
    }
    for target in [&b, &c] {
        for path in [
            format!("runs/{home}/events"),
            format!("approvals?run_id={home}"),
            format!("approvals?before={solo}"),
            format!("approvals?run_id={}&before={solo}", target.team.worker_run),
        ] {
            reject(
                &app,
                request(&target.url(&path), &target.cookie, None),
                404,
                "not_found",
            )
            .await;
        }
        reject(&app, target.decide(solo, "allow_once"), 404, "not_found").await;
    }
    let path = a.url(&format!("approvals/{id}/decision"));
    let by_jun = || c.post(&path, json!({"decision":"allow_once"}));
    reject(&app, by_jun(), 404, "not_found").await;
    for (owner, label) in [(&a, "A"), (&b, "B")] {
        let progress = get(
            &app,
            &owner.url(&format!("runs/{run}/events")),
            &owner.cookie,
        )
        .await;
        assert_eq!(
            progress["items"][0]["event"],
            json!({
                "type":"request_pending", "approval_id":id, "kind":"command", "summary":label,
                "expires_at":i64::MAX
            })
        );
        let history = get(
            &app,
            &owner.url(&format!("approvals?run_id={run}")),
            &owner.cookie,
        )
        .await;
        let at = history["items"][0]["created_at"].as_i64().unwrap();
        assert_eq!(
            history,
            json!({"items":[{
            "id":id, "run_id":run, "department_id":owner.team.id, "issue_id":owner.team.issue,
            "actor_id":owner.team.worker_id, "kind":"command", "summary":label, "created_at":at,
            "expires_at":i64::MAX, "decision":null, "decided_by":null, "decided_at":null,
            "withdrawn_at":null, "responded_at":null, "allowed":null
        }],"next_before":null})
        );
    }
    let saved = submit(&app, a.decide(id, "allow_once")).await;
    assert_eq!(saved["decided_by"], json!(a.ws.actor_id));
    reject(&app, by_jun(), 404, "not_found").await;
    let other = submit(&app, b.decide(id, "deny")).await;
    assert_eq!(other["decided_by"], json!(b.ws.actor_id));
    assert_eq!(other["summary"], "B");
    assert_eq!(submit(&app, a.decide(id, "allow_once")).await, saved);
    let inbox = get(&app, &a.url("approvals"), &a.cookie).await;
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
    assert_eq!(inbox["items"][0]["actor_id"], json!(a.team.coordinator_id));
    assert_eq!(inbox["items"][0]["issue_id"], Value::Null);
    assert_eq!(
        get(&app, &c.url("approvals"), &c.cookie).await,
        json!({"items":[],"next_before":null})
    );
}

#[tokio::test]
async fn approvals_require_exact_browser_headers_paths_queries_and_json_objects() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let id = Uuid::new_v4();
    owner.record(&pool, run, 1, pending(id, "검토")).await;
    let valid = || owner.decide(id, "allow_once");
    for (name, status) in [(CSRF, 401), (EXPECTED, 412), ("content-type", 415)] {
        let mut req = valid();
        let value = req.headers_mut().remove(name).unwrap();
        send(&app, req, status).await;
        let mut req = valid();
        req.headers_mut().append(name, value);
        send(&app, req, status).await;
    }
    for (name, value, status) in [
        ("cookie", "", 401),
        (CSRF, "0", 401),
        (EXPECTED, "other", 412),
        ("content-type", "application/problem+json", 415),
        ("origin", "https://another.example", 403),
    ] {
        let mut req = valid();
        req.headers_mut().insert(name, value.parse().unwrap());
        send(&app, req, status).await;
    }
    for raw in [
        "{}",
        "null",
        r#"["allow_once"]"#,
        r#"{"decision":true}"#,
        r#"{"decision":"expired"}"#,
        r#"{"decision":"allow_once","actor_id":"claimed"}"#,
        r#"{"decision":"deny","decided_by":"claimed"}"#,
        r#"{"decision":"allow_once","decision":"deny"}"#,
        r#"{"decision":"allow_once","decisi\u006fn":"allow_once"}"#,
    ] {
        let mut req = valid();
        *req.body_mut() = Body::from(raw);
        reject(&app, req, 422, "invalid_input").await;
    }
    for (raw, status) in [("{".to_string(), 400), (" ".repeat(2_097_153), 413)] {
        let mut req = valid();
        *req.body_mut() = Body::from(raw);
        assert!(send(&app, req, status).await.1.is_empty());
    }
    for bad in [
        "approvals/bad/decision".into(),
        format!("approvals/{id}/decision?actor=x"),
    ] {
        reject(
            &app,
            owner.post(&owner.url(&bad), json!({"decision":"deny"})),
            422,
            "invalid_input",
        )
        .await;
    }
    for path in [
        "runs/invalid/events".into(),
        format!("runs/{run}/events?after=-1"),
        format!("runs/{run}/events?after=0&after=0"),
        format!("runs/{run}/events?limit=1000"),
        format!("approvals?run_id={run}&run_id={run}"),
        format!("approvals?before={id}&b%65fore={id}"),
        "approvals?before=".into(),
        "approvals?run_id=x".into(),
        "approvals?other=1".into(),
    ] {
        reject(
            &app,
            request(&owner.url(&path), &owner.cookie, None),
            422,
            "invalid_input",
        )
        .await;
    }
    sqlx::query(
        "CREATE TRIGGER fail BEFORE UPDATE OF decision ON approval
         BEGIN SELECT RAISE(ABORT, 'private details'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    reject(&app, valid(), 500, "internal").await;
    let page = get(&app, &owner.url("approvals"), &owner.cookie).await;
    assert_eq!(page["items"][0]["id"], json!(id));
    assert_eq!(page["items"][0]["decision"], Value::Null);
}

#[tokio::test]
async fn approval_pages_break_timestamp_ties_and_recheck_pending_cursors() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let home = owner.team.coordinator_run;
    let inbox = owner.url("approvals");
    let history = format!("{inbox}?run_id={run}");
    let empty = json!({"items":[],"next_before":null});
    assert_eq!(get(&app, &history, &owner.cookie).await, empty);
    owner
        .record(&pool, run, 1, pending(Uuid::from_u128(1), "newest"))
        .await;
    // Tie the older requests to exercise the second part of the key.
    let mut tx = pool.begin().await.unwrap();
    for n in 2..=52 {
        sqlx::query(
            "INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?2, 'command', 'older', 1, ?4)",
        )
        .bind(owner.ws.workspace_id.to_string())
        .bind(Uuid::from_u128(n).to_string())
        .bind(run.to_string())
        .bind(i64::MAX)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let first = get(&app, &inbox, &owner.cookie).await;
    assert_eq!(first, get(&app, &history, &owner.cookie).await);
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    assert_eq!(first["items"][0]["id"], json!(Uuid::from_u128(1)));
    assert_eq!(first["items"][1]["id"], json!(Uuid::from_u128(52)));
    let cursor = Uuid::from_u128(4);
    assert_eq!(first["items"][49]["id"], json!(cursor));
    assert_eq!(first["next_before"], json!(cursor));
    let after = format!("{inbox}?before={cursor}");
    let older = format!("{history}&before={cursor}");
    let second = get(&app, &after, &owner.cookie).await;
    assert_eq!(second["items"].as_array().unwrap().len(), 2);
    assert_eq!(second["items"][0]["id"], json!(Uuid::from_u128(3)));
    assert_eq!(second["items"][1]["id"], json!(Uuid::from_u128(2)));
    assert_eq!(second["next_before"], Value::Null);
    let wrong = format!("{inbox}?run_id={home}&before={cursor}");
    reject(&app, request(&wrong, &owner.cookie, None), 404, "not_found").await;
    submit(&app, owner.decide(cursor, "deny")).await;
    reject(&app, request(&after, &owner.cookie, None), 404, "not_found").await;
    assert_eq!(get(&app, &older, &owner.cookie).await, second);
    let last = format!("{history}&before={}", Uuid::from_u128(2));
    assert_eq!(get(&app, &last, &owner.cookie).await, empty);
}

#[tokio::test]
async fn expiry_survives_a_rejected_decision_and_never_rewrites_prior_grants() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let history = owner.url(&format!("approvals?run_id={run}"));
    let inbox = owner.url("approvals");
    let old = Uuid::new_v4();
    let fresh = Uuid::new_v4();
    owner.record(&pool, run, 1, pending(fresh, "pending")).await;
    // The machine was offline until after the owner granted this request
    // and its deadline passed. The runtime could only deny it.
    sqlx::query(
        "INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary, created_at,
             expires_at, decision, decided_at, decided_by)
         VALUES (?1, ?2, ?3, 'old', 'command', 'grant', 1, 3, 'allow_once', 2, ?4)",
    )
    .bind(owner.ws.workspace_id.to_string())
    .bind(old.to_string())
    .bind(run.to_string())
    .bind(owner.ws.actor_id.to_string())
    .execute(&pool)
    .await
    .unwrap();
    for by_post in [true, false] {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?2, 'command', 'overdue', 1, 9)",
        )
        .bind(owner.ws.workspace_id.to_string())
        .bind(id.to_string())
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
        if by_post {
            reject(
                &app,
                owner.decide(id, "allow_once"),
                409,
                "idempotency_conflict",
            )
            .await;
        } else {
            let expired = format!("{inbox}?before={id}");
            reject(
                &app,
                request(&expired, &owner.cookie, None),
                404,
                "not_found",
            )
            .await;
        }
        let saved: (String, i64, Option<String>) = sqlx::query_as(
            "SELECT decision, decided_at, decided_by FROM approval WHERE workspace_id = ? AND id = ?",
        )
        .bind(owner.ws.workspace_id.to_string())
        .bind(id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(saved, ("expired".into(), 9, None));
        reject(&app, owner.decide(id, "deny"), 409, "idempotency_conflict").await;
    }
    let page = get(&app, &inbox, &owner.cookie).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["id"], json!(fresh));
    events::response_ack(&pool, owner.link, run, old, false)
        .await
        .unwrap();
    let replay = submit(&app, owner.decide(old, "allow_once")).await;
    assert_eq!(replay["decision"], "allow_once");
    assert_eq!(replay["decided_by"], json!(owner.ws.actor_id));
    assert_eq!(replay["decided_at"], 2);
    assert_eq!(replay["allowed"], false);
    assert!(replay["responded_at"].as_i64().unwrap() > 3);
    let page = get(&app, &history, &owner.cookie).await;
    let rows = page["items"].as_array().unwrap();
    assert!(rows.contains(&replay));
    assert_eq!(
        rows.iter().filter(|x| x["decision"] == "expired").count(),
        2
    );
}

#[tokio::test]
async fn simultaneous_decisions_are_serialized_and_stop_preserves_the_winner() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let id = Uuid::new_v4();
    let canceled = Uuid::new_v4();
    let racing = Uuid::new_v4();
    for (seq, id) in [(1, id), (2, canceled), (3, racing)] {
        owner.record(&pool, run, seq, pending(id, "review")).await;
    }
    disconnect(&pool, owner.link).await.unwrap();
    let send_decision = |id, value| app.clone().oneshot(owner.decide(id, value));
    let (yes, no) = tokio::join!(send_decision(id, "allow_once"), send_decision(id, "deny"));
    let (yes, no) = (yes.unwrap(), no.unwrap());
    let (winner, conflict, choice, opposite) = match (yes.status().as_u16(), no.status().as_u16()) {
        (200, 409) => (yes, no, "allow_once", "deny"),
        (409, 200) => (no, yes, "deny", "allow_once"),
        statuses => panic!("unexpected decision statuses {statuses:?}"),
    };
    assert_eq!(winner.headers()[header::CACHE_CONTROL], "no-store");
    let saved: Value =
        serde_json::from_slice(&to_bytes(winner.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(saved["decision"], choice);
    assert_eq!(saved["decided_by"], json!(owner.ws.actor_id));
    assert_eq!(saved["allowed"], Value::Null);
    assert_eq!(saved["responded_at"], Value::Null);
    assert_eq!(
        to_bytes(conflict.into_body(), 4096).await.unwrap(),
        r#"{"code":"idempotency_conflict"}"#
    );

    let mut stop = owner.post(
        &owner.url("actions"),
        json!({"action":"stop_run","target_run_id":run}),
    );
    stop.headers_mut().insert(
        "idempotency-key",
        Uuid::new_v4().to_string().parse().unwrap(),
    );
    let (_, outcome) = tokio::join!(send(&app, stop, 200), send_decision(racing, "allow_once"));
    let outcome = outcome.unwrap().status().as_u16();
    assert!(matches!(outcome, 200 | 409));
    assert_eq!(submit(&app, owner.decide(id, choice)).await, saved);
    reject(
        &app,
        owner.decide(id, opposite),
        409,
        "idempotency_conflict",
    )
    .await;
    reject(
        &app,
        owner.decide(canceled, "deny"),
        409,
        "idempotency_conflict",
    )
    .await;
    let history = owner.url(&format!("approvals?run_id={run}"));
    let page = get(&app, &history, &owner.cookie).await;
    let rows = page["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.contains(&saved));
    let row = |id: Uuid| rows.iter().find(|x| x["id"] == json!(id)).unwrap();
    for pending in [canceled, racing] {
        let decided = row(pending);
        if pending == racing && outcome == 200 {
            assert_eq!(decided["decision"], "allow_once");
            assert_eq!(decided["decided_by"], json!(owner.ws.actor_id));
        } else {
            assert_eq!(decided["decision"], "canceled");
            assert_eq!(decided["decided_by"], Value::Null);
        }
        assert!(decided["decided_at"].is_i64());
    }
    assert_eq!(
        get(&app, &owner.url("approvals"), &owner.cookie).await,
        json!({"items":[],"next_before":null})
    );
}

#[tokio::test]
async fn the_waiting_state_gates_new_decisions_but_not_an_acknowledged_replay() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let id = Uuid::new_v4();
    owner.record(&pool, run, 1, pending(id, "확인")).await;
    let allow = || submit(&app, owner.decide(id, "allow_once"));
    let (first, second) = tokio::join!(allow(), allow());
    assert_eq!(first, second);
    events::response_ack(&pool, owner.link, run, id, true)
        .await
        .unwrap();
    let mut expected = first;
    let replay = allow().await;
    expected["allowed"] = json!(true);
    expected["responded_at"] = json!(replay["responded_at"].as_i64().unwrap());
    assert_eq!(replay, expected);

    // Even a stray undecided row cannot grant authority on a running turn.
    let stale = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary, created_at, expires_at)
         SELECT workspace_id, ?1, id, ?1, 'command', 'stale', 1, ?2
         FROM run WHERE workspace_id = ?3 AND id = ?4 AND status = 'running'",
    )
    .bind(stale.to_string())
    .bind(i64::MAX)
    .bind(owner.ws.workspace_id.to_string())
    .bind(run.to_string())
    .execute(&pool)
    .await
    .unwrap();
    reject(
        &app,
        owner.decide(stale, "allow_once"),
        409,
        "idempotency_conflict",
    )
    .await;
    let inbox = owner.url("approvals");
    assert_eq!(
        get(&app, &inbox, &owner.cookie).await,
        json!({"items":[],"next_before":null})
    );
    owner
        .record(
            &pool,
            run,
            2,
            RuntimeEvent::RuntimeDisconnected {
                reason: "private details".into(),
                proven_stopped: false,
            },
        )
        .await;
    let page = get(&app, &format!("{inbox}?run_id={run}"), &owner.cookie).await;
    assert_eq!(page["items"][0], expected);
    assert_eq!(page["items"][1]["decision"], "canceled");
    assert_eq!(page["items"][1]["decided_by"], Value::Null);
    assert_eq!(allow().await, expected);
}

#[tokio::test]
async fn withdrawal_closes_the_inbox_and_preserves_a_racing_decision() {
    let root = tempdir().unwrap();
    let (app, pool, owner) = setup(root.path()).await;
    let run = owner.team.worker_run;
    let undecided = Uuid::new_v4();
    let decided = Uuid::new_v4();
    owner
        .record(&pool, run, 1, pending(undecided, "pending"))
        .await;
    owner
        .record(&pool, run, 2, pending(decided, "granted"))
        .await;
    submit(&app, owner.decide(decided, "allow_once")).await;
    for (seq, approval_id) in [(3, undecided), (4, decided)] {
        let payload = json!({"type":"request_withdrawn", "approval_id":approval_id});
        owner
            .record(
                &pool,
                run,
                seq,
                RuntimeEvent::RequestWithdrawn { approval_id },
            )
            .await;
        let progress = get(
            &app,
            &owner.url(&format!("runs/{run}/events?after={}", seq - 1)),
            &owner.cookie,
        )
        .await;
        assert_eq!(progress["items"][0]["event"], payload);
        reject(
            &app,
            owner.decide(undecided, "allow_once"),
            409,
            "idempotency_conflict",
        )
        .await;
    }
    assert_eq!(
        get(&app, &owner.url("approvals"), &owner.cookie).await["items"],
        json!([])
    );
    let replay = submit(&app, owner.decide(decided, "allow_once")).await;
    let history = get(
        &app,
        &owner.url(&format!("approvals?run_id={run}")),
        &owner.cookie,
    )
    .await;
    let records = history["items"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    for item in records {
        assert!(item["withdrawn_at"].is_i64());
        assert_eq!(item["responded_at"], Value::Null);
        assert_eq!(item["allowed"], Value::Null);
        if item["id"] == undecided.to_string() {
            assert_eq!(item["decision"], "canceled");
            assert_eq!(item["decided_by"], Value::Null);
        } else {
            assert_eq!(item, &replay);
            assert_eq!(item["decision"], "allow_once");
            assert_eq!(item["decided_by"], owner.ws.actor_id.to_string());
        }
    }
}
