use super::*;
use akaito_protocol::{Runtime, Secret, Server};
use akaito_server::{
    daemon::{Connection, machines},
    product::{
        ErrorCode::{NotFound, Unauthorized},
        HumanAction, dispatch,
        runs::{RunStatus, finish_run, reserve_start_in},
        scope::RunCredential,
    },
};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use support::{Team, TestWorkspace};

async fn setup(root: &Path) -> (Router, SqlitePool, String, TestWorkspace) {
    let app = app(root).await;
    let pool = open_database(root.join("data/app.db")).await.unwrap();
    let cookie = register(&app, "mina", "미나").await;
    let session = get(&app, "/api/session", &cookie).await;
    let owner = serde_json::from_value(session["identity_id"].clone()).unwrap();
    let ws = TestWorkspace::create(&pool, owner).await;
    (app, pool, cookie, ws)
}

fn post(path: &str, cookie: &str, identity: IdentityId) -> Request<Body> {
    let mut req = request(path, cookie, Some(json!({})));
    req.headers_mut()
        .insert(EXPECTED, identity.to_string().parse().unwrap());
    req
}

async fn reject(app: &Router, req: Request<Body>, status: u16, code: &str) {
    let (_, bytes) = send(app, req, status).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({"code":code})
    );
}

impl TestWorkspace {
    fn url(&self, suffix: &str) -> String {
        format!("/api/workspaces/{}/{suffix}", self.workspace_id)
    }

    async fn code(&self, app: &Router, cookie: &str) -> (String, i64) {
        let req = post(&self.url("pairing-codes"), cookie, self.identity);
        let (_, bytes) = send(app, req, 201).await;
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 2);
        let code = value["code"].as_str().unwrap();
        assert_eq!(code.len(), 9);
        assert!(code.as_bytes().iter().enumerate().all(|(index, byte)| {
            if index == 4 {
                *byte == b'-'
            } else {
                b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(byte)
            }
        }));
        (code.to_owned(), value["expires_at"].as_i64().unwrap())
    }

    async fn paired(&self, app: &Router, pool: &SqlitePool, cookie: &str) -> (Secret, Connection) {
        let (code, _) = self.code(app, cookie).await;
        let Server::Paired {
            token,
            workspace_id,
            daemon_id,
        } = machines::pair(pool, &code, "노트북").await.unwrap()
        else {
            panic!("missing pairing");
        };
        assert_eq!(workspace_id, self.workspace_id);
        let link = machines::login(pool, &token, &[Runtime::Fake, Runtime::OpenCode])
            .await
            .unwrap();
        assert_eq!(link.daemon_id, daemon_id);
        (token, link)
    }
}

#[tokio::test]
async fn rotation_spends_only_this_workspaces_codes_and_keeps_digests_until_expiry() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let (previous, deadline) = ws.code(&app, &cookie).await;
    let (foreign, _) = other.code(&app, &cookie).await;
    let (current, _) = ws.code(&app, &cookie).await;
    let stored: (String, i64, i64, bool) = sqlx::query_as(
        "SELECT created_by, expires_at - created_at, expires_at, used_at IS NOT NULL
         FROM pairing_code WHERE workspace_id = ? AND code_hash = ?",
    )
    .bind(ws.workspace_id.to_string())
    .bind(Sha256::digest(previous.as_bytes()).as_slice())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, (ws.actor_id.to_string(), 600_000, deadline, true));
    assert_eq!(
        machines::pair(&pool, &previous, "A").await.err(),
        Some(Unauthorized)
    );
    // Even exhausting all four attempts must roll back the invalidation.
    sqlx::query(
        "CREATE TRIGGER reject_code BEFORE INSERT ON pairing_code
         BEGIN SELECT RAISE(IGNORE); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    let req = post(&ws.url("pairing-codes"), &cookie, ws.identity);
    reject(&app, req, 500, "internal").await;
    sqlx::query("DROP TRIGGER reject_code")
        .execute(&pool)
        .await
        .unwrap();
    for (code, expected) in [(&current, ws.workspace_id), (&foreign, other.workspace_id)] {
        let Server::Paired { workspace_id, .. } = machines::pair(&pool, code, "A").await.unwrap()
        else {
            panic!("missing pairing");
        };
        assert_eq!(workspace_id, expected);
    }
    let _ = ws.code(&app, &cookie).await;
    let counts: (i64, i64) =
        sqlx::query_as("SELECT count(*), count(used_at) FROM pairing_code WHERE workspace_id = ?")
            .bind(ws.workspace_id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(counts, (3, 2));
}

#[tokio::test]
async fn issuance_prunes_expired_codes_globally_in_bounded_oldest_first_batches() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let inactive = TestWorkspace::create(&pool, ws.identity).await;
    let (reserved, _) = inactive.code(&app, &cookie).await;
    let (active, _) = inactive.code(&app, &cookie).await;
    sqlx::query(
        "WITH RECURSIVE ages(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM ages WHERE n<64)
         INSERT INTO pairing_code (workspace_id,code_hash,created_by,created_at,expires_at,used_at)
         SELECT ?1, randomblob(32), ?2, 0, n, 0 FROM ages
         UNION ALL SELECT ?3, randomblob(32), ?4, 0, 100, NULL",
    )
    .bind(inactive.workspace_id.to_string())
    .bind(inactive.actor_id.to_string())
    .bind(ws.workspace_id.to_string())
    .bind(ws.actor_id.to_string())
    .execute(&pool)
    .await
    .unwrap();

    // The issuing workspace's own expired code is outside the first batch.
    // Supersession must still succeed without leaving a reusable digest.
    let expired = || {
        sqlx::query_as::<_, (i64,Option<i64>,i64)>(
        "SELECT count(*), min(expires_at), count(used_at) FROM pairing_code WHERE expires_at <= 100",
    ).fetch_one(&pool)
    };
    ws.code(&app, &cookie).await;
    assert_eq!(expired().await.unwrap(), (1, Some(100), 1));
    ws.code(&app, &cookie).await;
    assert_eq!(expired().await.unwrap(), (0, None, 0));

    let spent: bool =
        sqlx::query_scalar("SELECT used_at IS NOT NULL FROM pairing_code WHERE code_hash=?")
            .bind(Sha256::digest(reserved.as_bytes()).as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(spent);
    assert!(matches!(machines::pair(&pool,&active,"A").await.unwrap(),
        Server::Paired { workspace_id, .. } if workspace_id == inactive.workspace_id));
}

#[tokio::test]
async fn owner_routes_enforce_login_identity_csrf_and_workspace_before_changes() {
    let root = tempdir().unwrap();
    let (app, pool, mina, ws) = setup(root.path()).await;
    let jun = register(&app, "jun", "Jun").await;
    let session = get(&app, "/api/session", &jun).await;
    let jun_id = serde_json::from_value(session["identity_id"].clone()).unwrap();
    let own = TestWorkspace::create(&pool, ws.identity).await;
    let (_, link) = ws.paired(&app, &pool, &mina).await;
    let machine = link.daemon_id;
    let (untouched, _) = ws.code(&app, &mina).await;
    for path in [
        ws.url("pairing-codes"),
        ws.url(&format!("machines/{machine}/revoke")),
    ] {
        let valid = || post(&path, &mina, ws.identity);
        send(&app, post(&path, "", ws.identity), 401).await;
        send(&app, post(&path, &jun, ws.identity), 412).await;
        reject(&app, post(&path, &jun, jun_id), 404, "not_found").await;
        for (name, status) in [(CSRF, 401), (EXPECTED, 412), ("content-type", 415)] {
            let mut req = valid();
            let value = req.headers_mut().remove(name).unwrap();
            send(&app, req, status).await;
            let mut req = valid();
            req.headers_mut().append(name, value);
            send(&app, req, status).await;
        }
        let mut cross_origin = valid();
        cross_origin
            .headers_mut()
            .insert(header::ORIGIN, "https://other.example".parse().unwrap());
        send(&app, cross_origin, 403).await;
        for raw in [
            "[]",
            r#"{"actor_id":"claimed"}"#,
            r#"{"name":"a","name":"a"}"#,
        ] {
            let mut req = valid();
            *req.body_mut() = Body::from(raw);
            reject(&app, req, 422, "invalid_input").await;
        }
        let mut malformed = valid();
        *malformed.body_mut() = Body::from("{");
        send(&app, malformed, 400).await;
        reject(
            &app,
            post(&format!("{path}?x=1"), &mina, ws.identity),
            422,
            "invalid_input",
        )
        .await;
    }
    for tail in [
        "machines".to_owned(),
        format!("machines/{machine}/repositories"),
    ] {
        let path = ws.url(&tail);
        send(&app, request(&path, "", None), 401).await;
        reject(&app, request(&path, &jun, None), 404, "not_found").await;
        for query in [
            "before=x".into(),
            format!("before={machine}&before={machine}"),
            "other=x".into(),
        ] {
            reject(
                &app,
                request(&format!("{path}?{query}"), &mina, None),
                422,
                "invalid_input",
            )
            .await;
        }
    }
    for (ws, id) in [(&own, machine), (&ws, ws.daemon_id)] {
        let path = ws.url(&format!("machines/{id}/repositories"));
        reject(&app, request(&path, &mina, None), 404, "not_found").await;
        let path = ws.url(&format!("machines/{id}/revoke"));
        reject(&app, post(&path, &mina, ws.identity), 404, "not_found").await;
    }
    let path = ws.url("machines/invalid/revoke");
    reject(&app, post(&path, &mina, ws.identity), 422, "invalid_input").await;
    assert_eq!(
        get(&app, &own.url("machines"), &mina).await,
        json!({"items":[], "next_before":null})
    );
    machines::touch(&pool, link).await.unwrap();
    machines::pair(&pool, &untouched, "still valid")
        .await
        .unwrap();
}

#[tokio::test]
async fn only_boot_resets_live_connections_and_stale_contact_is_offline() {
    let root = tempdir().unwrap();
    let (first, pool, cookie, ws) = setup(root.path()).await;
    let (token, link) = ws.paired(&first, &pool, &cookie).await;
    let path = ws.url("machines");
    let extra = open_database(root.path().join("data/app.db"))
        .await
        .unwrap();
    machines::touch(&extra, link).await.unwrap();
    let list = get(&first, &path, &cookie).await;
    let machine = &list["items"][0];
    assert_eq!(machine.as_object().unwrap().len(), 9);
    assert_eq!(machine["id"], json!(link.daemon_id));
    assert_eq!(machine["name"], "노트북");
    assert_eq!(machine["status"], "online");
    assert_eq!(machine["runtimes"], json!(["fake", "opencode"]));
    sqlx::query("UPDATE daemon SET last_seen_at = last_seen_at - 31000 WHERE id = ?")
        .bind(link.daemon_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        get(&first, &path, &cookie).await["items"][0]["status"],
        "offline"
    );
    machines::touch(&pool, link).await.unwrap();
    assert_eq!(
        get(&first, &path, &cookie).await["items"][0]["status"],
        "online"
    );
    drop(first);
    let next = app(root.path()).await;
    assert_eq!(machines::touch(&pool, link).await, Err(Unauthorized));
    let row = &get(&next, &path, &cookie).await["items"][0];
    assert_eq!(row["status"], "offline");
    assert_eq!(row["runtimes"], machine["runtimes"]);
    let current = machines::login(&pool, &token, &[Runtime::Codex])
        .await
        .unwrap();
    assert_ne!(current.connection_id, link.connection_id);
    assert_eq!(
        get(&next, &path, &cookie).await["items"][0]["runtimes"],
        json!(["codex"])
    );
    machines::disconnect(&pool, current).await.unwrap();
    assert_eq!(
        get(&next, &path, &cookie).await["items"][0]["status"],
        "offline"
    );
}

#[tokio::test]
async fn pages_use_exclusive_scoped_machine_and_repository_cursors() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let (_, link) = ws.paired(&app, &pool, &cookie).await;
    let (_, foreign) = other.paired(&app, &pool, &cookie).await;
    let foreign_repo = Uuid::new_v4();
    machines::register(&pool, foreign, foreign_repo, "foreign", None)
        .await
        .unwrap();
    // Tie the pairing times across the page boundary. The most recent
    // machine has a second page of its own repositories.
    let mut tx = pool.begin().await.unwrap();
    for i in 1..=51 {
        sqlx::query(
            "INSERT INTO daemon (workspace_id, id, name, paired_at, credential_hash)
             VALUES (?, ?, 'older', 1, randomblob(32))",
        )
        .bind(ws.workspace_id.to_string())
        .bind(Uuid::from_u128(i).to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    let sibling_repo = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO repository (workspace_id, daemon_id, id, name)
         VALUES (?, ?, ?, 'sibling')",
    )
    .bind(ws.workspace_id.to_string())
    .bind(Uuid::from_u128(1).to_string())
    .bind(sibling_repo.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    for i in 1..=52 {
        machines::register(&pool, link, Uuid::from_u128(100 + i), "주문", Some("main"))
            .await
            .unwrap();
    }
    let machines = ws.url("machines");
    let repos = ws.url(&format!("machines/{}/repositories", link.daemon_id));
    let first = get(&app, &machines, &cookie).await;
    let rows = first["items"].as_array().unwrap();
    assert_eq!(rows.len(), 50);
    assert_eq!(rows[0]["id"], json!(link.daemon_id));
    assert_eq!(rows[1]["id"], json!(Uuid::from_u128(51)));
    assert_eq!(first["next_before"], rows[49]["id"]);
    assert_eq!(first["next_before"], json!(Uuid::from_u128(3)));
    let next = get(
        &app,
        &format!("{machines}?before={}", Uuid::from_u128(3)),
        &cookie,
    )
    .await;
    assert_eq!(next["items"].as_array().unwrap().len(), 2);
    assert_eq!(next["items"][0]["id"], json!(Uuid::from_u128(2)));
    assert_eq!(next["items"][1]["id"], json!(Uuid::from_u128(1)));
    assert_eq!(next["next_before"], Value::Null);

    let repo_page = get(&app, &repos, &cookie).await;
    assert_eq!(repo_page["items"], rows[0]["repositories"]);
    assert_eq!(repo_page["items"].as_array().unwrap().len(), 50);
    assert_eq!(
        repo_page["next_before"],
        rows[0]["repositories_next_before"]
    );
    assert_eq!(repo_page["next_before"], json!(Uuid::from_u128(103)));
    let repo = |i| json!({"id":Uuid::from_u128(i), "name":"주문", "default_branch":"main"});
    assert_eq!(repo_page["items"][0], repo(152));
    let next = get(
        &app,
        &format!("{repos}?before={}", Uuid::from_u128(103)),
        &cookie,
    )
    .await;
    assert_eq!(
        next,
        json!({"items":[repo(102),repo(101)],"next_before":null})
    );
    for (path, cursor) in [
        (&machines, foreign.daemon_id),
        (&machines, ws.daemon_id),
        (&repos, foreign_repo),
        (&repos, sibling_repo),
    ] {
        let req = request(&format!("{path}?before={cursor}"), &cookie, None);
        reject(&app, req, 404, "not_found").await;
    }
}

async fn check_revocation_activity(
    pool: &SqlitePool,
    ws: &TestWorkspace,
    machine: Uuid,
    expected: Vec<(String, &str)>,
) {
    // Check every row, including any duplicates or cross-workspace writes.
    // Each owner action must precede the run's own lifecycle activity.
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT a.after, a.before,
                a.workspace_id = ?1 AND a.actor_id = ?2 AND a.initiated_by = ?2
                AND a.run_id IS NULL AND a.department_id = r.department_id
                AND a.issue_id IS r.issue_id AND r.daemon_id = ?3 AND a.created_at = d.revoked_at
                AND EXISTS (
                    SELECT 1 FROM activity outcome WHERE outcome.workspace_id = a.workspace_id
                      AND outcome.run_id = r.id AND outcome.seq > a.seq
                      AND outcome.action = CASE WHEN r.status = 'unknown' THEN 'run_unknown'
                                                ELSE 'run_finished' END)
         FROM activity a
         LEFT JOIN run r ON r.workspace_id = a.workspace_id AND r.id = a.after
         LEFT JOIN daemon d ON d.workspace_id = r.workspace_id AND d.id = r.daemon_id
         WHERE a.action = 'machine_revoked' ORDER BY r.seq",
    )
    .bind(ws.workspace_id.to_string())
    .bind(ws.actor_id.to_string())
    .bind(machine.to_string())
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), expected.len());
    for ((target, before, valid), (run_id, prior_status)) in rows.into_iter().zip(expected) {
        assert!(valid);
        assert_eq!(target, run_id);
        assert_eq!(before, prior_status);
    }
}

#[tokio::test]
async fn revocation_is_atomic_keeps_uncertain_writers_and_preserves_history() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let (token, link) = ws.paired(&app, &pool, &cookie).await;
    let (w, d) = (link.workspace_id, link.daemon_id);
    let repository_id = Uuid::new_v4();
    machines::register(&pool, link, repository_id, "orders", Some("main"))
        .await
        .unwrap();
    let sibling = Team::create(&pool, &ws, 1).await;
    let target = TestWorkspace {
        daemon_id: d,
        repository_id,
        ..ws
    };
    let active = Team::create(&pool, &target, 2).await;
    let closed = Team::create(&pool, &target, 3).await;
    let stopping = Team::create(&pool, &target, 4).await;
    // Deliberately reuse the machine and repository IDs in another workspace.
    let foreign = TestWorkspace {
        daemon_id: d,
        repository_id,
        ..TestWorkspace::create(&pool, IdentityId::new()).await
    };
    let foreign_workspace = foreign.workspace_id;
    sqlx::raw_sql(&format!(
        "INSERT INTO daemon (workspace_id, id, name, paired_at, credential_hash)
         VALUES ('{foreign_workspace}', '{d}', 'other', 1, randomblob(32));
         INSERT INTO repository (workspace_id, id, daemon_id, name)
         VALUES ('{foreign_workspace}', '{repository_id}', '{d}', 'other');",
    ))
    .execute(&pool)
    .await
    .unwrap();
    let foreign_run = Team::create(&pool, &foreign, 5).await.worker_run;
    let overdue = Uuid::new_v4();
    let (run, lead, other) = (
        active.worker_run,
        active.coordinator_run,
        sibling.worker_run,
    );
    let actor = ws.actor_id;
    // The active team has launch authority. The stopping team is also
    // uncertain, with no Start row to prove that a launch was impossible.
    sqlx::raw_sql(&format!(
        "INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at, payload, acked_at)
         SELECT workspace_id, id, id, daemon_id, 'start', 4, '{{}}', 5 FROM run
         WHERE workspace_id = '{w}' AND id IN ('{run}', '{lead}');
         UPDATE run SET status = 'waiting_approval' WHERE id IN ('{run}', '{other}', '{foreign_run}');
         UPDATE run SET status = 'canceling' WHERE id = '{}';
         INSERT INTO approval (workspace_id,id,run_id,native_id,kind,summary,created_at,expires_at)
         VALUES ('{w}', '{run}', '{run}', 'pending', 'edit', 'edit', 5, 9223372036854775807),
                ('{w}', '{overdue}', '{run}', 'overdue', 'edit', 'edit', 5, 6),
                ('{w}', '{other}', '{other}', 'other', 'edit', 'edit', 5, 9223372036854775807),
                ('{foreign_workspace}', '{overdue}', '{foreign_run}', 'foreign', 'edit', 'edit', 5, 6);
         INSERT INTO approval (workspace_id,id,run_id,native_id,kind,summary,created_at,expires_at,
             decision,decided_at,decided_by,responded_at,allowed)
         VALUES ('{w}', '{lead}', '{run}', 'previous', 'edit', 'edit', 1, 4,
                 'allow_once', 2, '{actor}', 3, 1);",
        stopping.worker_run,
    )).execute(&pool).await.unwrap();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    for (id, status) in [
        (closed.coordinator_run, RunStatus::Unknown),
        (closed.worker_run, RunStatus::Succeeded),
    ] {
        finish_run(&mut tx, w, d, id, status, Some("private"), "Done")
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let credential = RunCredential::on_link(link, lead, Sha256::digest(lead.as_bytes()).into());
    let list = || {
        dispatch::agent(
            &pool,
            &credential,
            Uuid::new_v4(),
            br#"{"tool":"list_issues"}"#,
        )
    };
    let revoke = || {
        post(
            &ws.url(&format!("machines/{d}/revoke")),
            &cookie,
            ws.identity,
        )
    };
    sqlx::query(
        "CREATE TRIGGER fail_revoke BEFORE UPDATE OF status ON run WHEN NEW.status = 'unknown'
         BEGIN SELECT RAISE(ABORT, 'private error'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    reject(&app, revoke(), 500, "internal").await;
    machines::touch(&pool, link).await.unwrap();
    list().await.unwrap();
    let pending = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM approval WHERE decision IS NULL")
            .fetch_one(&pool)
    };
    assert_eq!(pending().await.unwrap(), 4);
    check_revocation_activity(&pool, &ws, d, vec![]).await;
    sqlx::query("DROP TRIGGER fail_revoke")
        .execute(&pool)
        .await
        .unwrap();

    let (_, bytes) = send(&app, revoke(), 200).await;
    let receipt: Value = serde_json::from_slice(&bytes).unwrap();
    let at = receipt["revoked_at"].as_i64().unwrap();
    assert_eq!(receipt, json!({"id":d, "revoked_at":at}));
    assert_eq!(send(&app, revoke(), 200).await.1, bytes);
    assert_eq!(machines::login(&pool, &token, &[]).await, Err(Unauthorized));
    assert_eq!(machines::touch(&pool, link).await, Err(Unauthorized));
    assert_eq!(machines::disconnect(&pool, link).await, Err(Unauthorized));
    assert_eq!(
        machines::register(&pool, link, repository_id, "late", None).await,
        Err(Unauthorized)
    );
    assert_eq!(list().await.err(), Some(Unauthorized));
    let state: (bool, bool, i64, i64, i64) = sqlx::query_as(
        "SELECT credential_hash IS NULL, connection_id IS NULL,
            (SELECT count(credential_hash) FROM run WHERE workspace_id = ?1 AND daemon_id = ?2),
            (SELECT count(*) FROM run WHERE workspace_id = ?1 AND daemon_id = ?2
               AND status = 'unknown' AND ended_at IS NULL),
            (SELECT count(*) FROM run WHERE workspace_id = ?1 AND daemon_id = ?2
               AND native_stop_reason = 'private' AND status IN ('succeeded','unknown'))
         FROM daemon WHERE workspace_id = ?1 AND id = ?2 AND revoked_at = ?3",
    )
    .bind(w.to_string())
    .bind(d.to_string())
    .bind(at)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (true, true, 0, 5, 2));
    let approvals: (bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT
            EXISTS (SELECT 1 FROM approval WHERE run_id = ?1 AND native_id = 'pending'
                    AND decision = 'canceled' AND decided_by IS NULL AND decided_at = ?2
                    AND responded_at IS NULL AND allowed IS NULL),
            EXISTS (SELECT 1 FROM approval WHERE run_id = ?1 AND native_id = 'overdue'
                    AND decision = 'expired' AND decided_by IS NULL AND decided_at = expires_at
                    AND responded_at IS NULL AND allowed IS NULL),
            EXISTS (SELECT 1 FROM approval WHERE run_id = ?1 AND decision = 'allow_once'
                    AND decided_by = ?3 AND decided_at = 2 AND responded_at = 3 AND allowed = 1),
            EXISTS (SELECT 1 FROM approval WHERE run_id = ?4 AND decision IS NULL),
            EXISTS (SELECT 1 FROM approval WHERE run_id = ?5 AND decision IS NULL)",
    )
    .bind(run.to_string())
    .bind(at)
    .bind(actor.to_string())
    .bind(other.to_string())
    .bind(foreign_run.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(approvals, (true, true, true, true, true));
    check_revocation_activity(
        &pool,
        &ws,
        d,
        vec![
            (lead.to_string(), "running"),
            (run.to_string(), "waiting_approval"),
            (stopping.coordinator_run.to_string(), "running"),
            (stopping.worker_run.to_string(), "canceling"),
        ],
    )
    .await;
    let reserved: (String, String) = sqlx::query_as(
        "SELECT session_id, worktree_id FROM run WHERE id = ? AND status = 'unknown'",
    )
    .bind(run.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        reserved,
        (active.session.to_string(), active.tree.to_string())
    );
    let machine = &get(&app, &ws.url("machines"), &cookie).await["items"][0];
    assert_eq!(machine["status"], "revoked");
    assert_eq!(machine["revoked_at"], at);
    assert_eq!(machine["repositories"][0]["name"], "orders");
    let detail = get(&app, &ws.url(&format!("issues/{}", closed.issue)), &cookie).await;
    assert_eq!(
        detail["thread"]["attempts"]["items"][0]["status"],
        "succeeded"
    );
    assert_eq!(detail["thread"]["messages"]["items"][0]["body"], "Done");
}

#[tokio::test]
async fn revocation_cancels_every_unacknowledged_start_without_relaunch_or_duplicate_results() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let (_, link) = ws.paired(&app, &pool, &cookie).await;
    let (w, d) = (link.workspace_id, link.daemon_id);
    let repo = Uuid::new_v4();
    machines::register(&pool, link, repo, "orders", None)
        .await
        .unwrap();
    let human = |key, action| dispatch::human(&pool, ws.identity, w, key, action);
    let create = || {
        serde_json::from_value(json!({
            "action":"create_department",
            "settings":{"name":"개발","runtime":"fake","repository_id":repo}
        }))
        .unwrap()
    };
    let department = human(Uuid::new_v4(), create()).await.unwrap();
    let department_id = department.department_id.parse().unwrap();
    let start = |issue_id| HumanAction::StartIssue {
        issue_id,
        fresh: false,
    };
    let mut attempts = Vec::new();
    for _ in 0..52 {
        let opened = human(
            Uuid::new_v4(),
            HumanAction::CreateIssue {
                department_id,
                title: "Fix".into(),
                body: "".into(),
                origin_message_id: None,
            },
        )
        .await
        .unwrap();
        let issue = opened.issue_id.unwrap().parse().unwrap();
        let key = Uuid::new_v4();
        let queued = human(key, start(issue)).await.unwrap();
        attempts.push((key, issue, queued));
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    link.check(&mut tx).await.unwrap();
    for (_, _, attempt) in &attempts[..2] {
        let reserved = reserve_start_in(&mut tx, w, d).await.unwrap().unwrap();
        assert_eq!(
            attempt.run_id.as_ref().unwrap(),
            &reserved.run_id.to_string()
        );
        sqlx::query("UPDATE command SET payload = '{}' WHERE id = ?")
            .bind(reserved.command_id.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    // A stop before and a stop after admission both lack launch authority.
    for index in [0, 2] {
        let target_run_id = attempts[index].2.run_id.as_ref().unwrap().parse().unwrap();
        human(Uuid::new_v4(), HumanAction::StopRun { target_run_id })
            .await
            .unwrap();
    }
    machines::disconnect(&pool, link).await.unwrap();
    for _ in 0..2 {
        let req = post(
            &ws.url(&format!("machines/{d}/revoke")),
            &cookie,
            ws.identity,
        );
        send(&app, req, 200).await;
    }
    let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM run WHERE status = 'canceled' AND ended_at IS NOT NULL),
            (SELECT count(*) FROM command WHERE kind = 'start' AND acked_at IS NULL),
            (SELECT count(*) FROM message WHERE kind = 'result'),
            (SELECT count(*) FROM message WHERE kind = 'notice'),
            (SELECT count(*) FROM activity WHERE action = 'run_finished')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (52, 52, 52, 52, 52));
    let expected = attempts
        .iter()
        .enumerate()
        .map(|(index, (_, _, attempt))| {
            let status = match index {
                0 | 2 => "canceling",
                1 => "starting",
                _ => "queued",
            };
            (attempt.run_id.clone().unwrap(), status)
        })
        .collect();
    check_revocation_activity(&pool, &ws, d, expected).await;
    let (key, issue, receipt) = attempts.pop().unwrap();
    assert_eq!(human(key, start(issue)).await, Ok(receipt));
    for action in [
        create(),
        start(issue),
        HumanAction::Chat {
            department_id,
            body: "Hello".into(),
        },
    ] {
        assert_eq!(human(Uuid::new_v4(), action).await, Err(NotFound));
    }
}

#[tokio::test]
async fn unknown_runs_check_their_original_machine_before_accepting_new_work() {
    let root = tempdir().unwrap();
    let (app, pool, cookie, ws) = setup(root.path()).await;
    let (_, link) = ws.paired(&app, &pool, &cookie).await;
    let (w, d) = (link.workspace_id, link.daemon_id);
    let repository_id = Uuid::new_v4();
    machines::register(&pool, link, repository_id, "orders", None)
        .await
        .unwrap();
    let target = TestWorkspace {
        daemon_id: d,
        repository_id,
        ..ws
    };
    let team = Team::create(&pool, &target, 1).await;
    let action = |key: Uuid, body: Value| {
        let mut req = post(&ws.url("actions"), &cookie, ws.identity);
        req.headers_mut()
            .insert("idempotency-key", key.to_string().parse().unwrap());
        *req.body_mut() = Body::from(body.to_string());
        req
    };
    let start = |fresh| json!({"action":"start_issue","issue_id":team.issue,"fresh":fresh});
    let comment = |body: &str| json!({"action":"comment","issue_id":team.issue,"body":body});
    let chat = json!({"action":"chat","department_id":team.id,"body":"Hello"});
    let key = Uuid::new_v4();
    let saved = send(&app, action(key, start(false)), 200).await.1;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    for run in [team.coordinator_run, team.worker_run] {
        finish_run(&mut tx, w, d, run, RunStatus::Unknown, None, "")
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    // While the machine is paired, preserve the existing uncertain-run behavior.
    reject(
        &app,
        action(Uuid::new_v4(), start(true)),
        409,
        "run_unknown",
    )
    .await;
    for input in [chat.clone(), comment("@Tansy please check")] {
        let (_, bytes) = send(&app, action(Uuid::new_v4(), input), 200).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["delivery"],
            "none"
        );
    }
    let revoke = post(
        &ws.url(&format!("machines/{d}/revoke")),
        &cookie,
        ws.identity,
    );
    send(&app, revoke, 200).await;
    let change = json!({"action":"update_department","department_id":team.id,"settings":{
        "name":"개발1","runtime":"fake","repository_id":ws.repository_id,
        "coordinator_name":null,"run_limit":2
    }});
    send(&app, action(Uuid::new_v4(), change), 200).await;
    let counts = || {
        sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM run WHERE status = 'unknown'),
                (SELECT count(*) FROM message), (SELECT count(*) FROM message_mention),
                (SELECT count(*) FROM activity), (SELECT count(*) FROM action_receipt)",
        )
        .fetch_one(&pool)
    };
    let before = counts().await.unwrap();
    assert_eq!(before.0, 2);
    for input in [
        start(false),
        start(true),
        chat,
        comment("@개발1 retry"),
        comment("@Tansy retry"),
    ] {
        reject(&app, action(Uuid::new_v4(), input), 404, "not_found").await;
    }
    assert_eq!(send(&app, action(key, start(false)), 200).await.1, saved);
    assert_eq!(counts().await.unwrap(), before);
    let req = action(Uuid::new_v4(), comment("A note for later"));
    let (_, bytes) = send(&app, req, 200).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["delivery"],
        "none"
    );
}
