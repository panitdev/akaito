pub mod support;

use akaito_server::{
    daemon::{Connection, owner},
    product::{
        ErrorCode::{Internal, NotFound, Unauthorized},
        HumanAction,
        departments::{DepartmentSettings, Runtime},
        dispatch::{ToolReply, agent, human},
        runs::{
            RunStatus, finish_run, mark_running, mark_running_in, reserve_start, reserve_start_in,
        },
        scope::RunCredential,
    },
};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use support::{Team, TestWorkspace, database};
use uuid::Uuid;

async fn pair(pool: &SqlitePool, workspace_id: Uuid, daemon_id: Uuid) -> Connection {
    let connection_id = Uuid::new_v4();
    let result = sqlx::query(
        "UPDATE daemon SET paired_at = 1, credential_hash = ?, connection_id = ?
         WHERE workspace_id = ? AND id = ?",
    )
    .bind(Sha256::digest(Uuid::new_v4().as_bytes()).as_slice())
    .bind(connection_id.to_string())
    .bind(workspace_id.to_string())
    .bind(daemon_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(result.rows_affected(), 1);
    Connection {
        workspace_id,
        daemon_id,
        connection_id,
    }
}

async fn add_machine(pool: &SqlitePool, workspace: Uuid, daemon: Uuid) -> (Connection, Uuid) {
    let repo = Uuid::new_v4();
    sqlx::raw_sql(&format!(
        "INSERT INTO daemon (workspace_id, id, name) VALUES ('{workspace}', '{daemon}', 'Laptop');
         INSERT INTO repository (workspace_id, id, daemon_id, name)
         VALUES ('{workspace}', '{repo}', '{daemon}', 'Other');"
    ))
    .execute(pool)
    .await
    .unwrap();
    (pair(pool, workspace, daemon).await, repo)
}

async fn revoke(pool: &SqlitePool, link: Connection) {
    let result = sqlx::query(
        "UPDATE daemon SET connection_id = NULL, credential_hash = NULL, revoked_at = 2
         WHERE workspace_id = ? AND id = ?",
    )
    .bind(link.workspace_id.to_string())
    .bind(link.daemon_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(result.rows_affected(), 1);
}

#[tokio::test]
async fn owner_and_generation_checks_see_only_the_requested_workspace_and_callers_transaction() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let link = pair(&pool, ws.workspace_id, ws.daemon_id).await;
    let (second, _) = add_machine(&pool, ws.workspace_id, other.daemon_id).await;
    let (foreign, _) = add_machine(&pool, other.workspace_id, ws.daemon_id).await;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    for w in [&ws, &other] {
        assert_eq!(
            owner(&mut tx, w.identity, w.workspace_id).await,
            Ok(w.actor_id)
        );
        assert_eq!(
            owner(&mut tx, IdentityId::new(), w.workspace_id).await,
            Err(NotFound)
        );
    }
    for current in [link, second, foreign] {
        current.check(&mut tx).await.unwrap();
    }
    for forged in [
        Connection {
            daemon_id: second.daemon_id,
            ..link
        },
        Connection {
            workspace_id: foreign.workspace_id,
            ..link
        },
        Connection {
            connection_id: Uuid::new_v4(),
            ..link
        },
    ] {
        assert_eq!(forged.check(&mut tx).await, Err(Unauthorized));
    }
    let next = Connection {
        connection_id: Uuid::new_v4(),
        ..link
    };
    sqlx::query("UPDATE daemon SET connection_id = ? WHERE workspace_id = ? AND id = ?")
        .bind(next.connection_id.to_string())
        .bind(ws.workspace_id.to_string())
        .bind(ws.daemon_id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(link.check(&mut tx).await, Err(Unauthorized));
    next.check(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    let mut db = pool.acquire().await.unwrap();
    assert_eq!(next.check(&mut db).await, Err(Unauthorized));
    link.check(&mut db).await.unwrap();
    revoke(&pool, link).await;
    assert_eq!(link.check(&mut db).await, Err(Unauthorized));
    second.check(&mut db).await.unwrap();
    foreign.check(&mut db).await.unwrap();
}

#[tokio::test]
async fn each_agent_read_write_and_replay_requires_the_current_link_and_live_run_secret() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let run = team.worker_run;
    let secret = Sha256::digest(run.as_bytes()).into();
    let key = Uuid::new_v4();
    let read = format!(r#"{{"tool":"read_issue","issue_id":"{}"}}"#, team.issue);
    let comment = format!(
        r#"{{"tool":"comment","issue_id":"{}","body":"Done"}}"#,
        team.issue
    );
    let denied = async |credential: &RunCredential| {
        for (id, payload) in [(key, &read), (Uuid::new_v4(), &comment), (key, &comment)] {
            assert_eq!(
                agent(&pool, credential, id, payload.as_bytes()).await.err(),
                Some(Unauthorized)
            );
        }
    };

    agent(&pool, &team.worker, key, read.as_bytes())
        .await
        .unwrap();
    let link = pair(&pool, ws.workspace_id, ws.daemon_id).await;
    let credential = RunCredential::on_link(link, run, secret);
    let ToolReply::Receipt(saved) = agent(&pool, &credential, key, comment.as_bytes())
        .await
        .unwrap()
    else {
        panic!("missing receipt");
    };
    let (sibling, _) = add_machine(&pool, ws.workspace_id, other.daemon_id).await;
    let (foreign, _) = add_machine(&pool, other.workspace_id, ws.daemon_id).await;
    for forged in [
        RunCredential::on_link(sibling, run, secret),
        RunCredential::on_link(foreign, run, secret),
        RunCredential::on_link(link, team.coordinator_run, secret),
        RunCredential::on_link(link, run, [0; 32]),
    ] {
        denied(&forged).await;
    }
    denied(&team.worker).await;
    let next = Connection {
        connection_id: Uuid::new_v4(),
        ..link
    };
    sqlx::query("UPDATE daemon SET connection_id = ? WHERE workspace_id = ? AND id = ?")
        .bind(next.connection_id.to_string())
        .bind(ws.workspace_id.to_string())
        .bind(ws.daemon_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    denied(&credential).await;
    let current = RunCredential::on_link(next, run, secret);
    agent(&pool, &current, key, read.as_bytes()).await.unwrap();
    let ToolReply::Receipt(replay) = agent(&pool, &current, key, comment.as_bytes())
        .await
        .unwrap()
    else {
        panic!("missing replay");
    };
    assert_eq!(replay, saved);
    sqlx::query("UPDATE daemon SET connection_id = NULL WHERE workspace_id = ? AND id = ?")
        .bind(ws.workspace_id.to_string())
        .bind(ws.daemon_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    denied(&current).await;
    denied(&team.worker).await;
    revoke(&pool, next).await;
    denied(&current).await;
    denied(&team.worker).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM message WHERE run_id = ?")
        .bind(run.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn partial_pairing_state_does_not_grant_link_or_fixture_authority() {
    for state in [
        "credential_hash = randomblob(32)",
        "paired_at = 1",
        "revoked_at = 1",
    ] {
        let (_dir, pool) = database().await;
        let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
        let team = Team::create(&pool, &ws, 1).await;
        let run = team.coordinator_run;
        let secret = Sha256::digest(run.as_bytes()).into();
        let link = Connection {
            workspace_id: ws.workspace_id,
            daemon_id: ws.daemon_id,
            connection_id: Uuid::new_v4(),
        };
        let linked = RunCredential::on_link(link, run, secret);
        let list = br#"{"tool":"list_issues"}"#;
        agent(&pool, &team.coordinator, Uuid::new_v4(), list)
            .await
            .unwrap();
        sqlx::query(&format!("UPDATE daemon SET {state}"))
            .execute(&pool)
            .await
            .unwrap();
        for credential in [&team.coordinator, &linked] {
            assert_eq!(
                agent(&pool, credential, Uuid::new_v4(), list).await.err(),
                Some(Unauthorized),
                "{state}"
            );
        }
    }
}

#[tokio::test]
async fn reservation_and_acknowledgement_follow_the_callers_commit_or_rollback() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let issue_id = Uuid::new_v4();
    team.add_issue(&pool, &ws, issue_id, 2).await;
    let (w, d) = (ws.workspace_id, ws.daemon_id);
    let link = pair(&pool, w, d).await;
    let receipt = human(
        &pool,
        ws.identity,
        w,
        Uuid::new_v4(),
        HumanAction::StartIssue {
            issue_id,
            fresh: false,
        },
    )
    .await
    .unwrap();
    let run: Uuid = receipt.run_id.unwrap().parse().unwrap();
    let secret = [9; 32];
    assert_eq!(reserve_start(&pool, w, d).await, Ok(None));
    for commit in [false, true] {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        link.check(&mut tx).await.unwrap();
        let start = reserve_start_in(&mut tx, w, d).await.unwrap().unwrap();
        assert_eq!(start.run_id, run);
        assert_eq!(reserve_start_in(&mut tx, w, d).await, Ok(None));
        if commit {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
    }
    assert_eq!(mark_running(&pool, w, d, run, secret).await, Err(NotFound));
    for commit in [false, true] {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        link.check(&mut tx).await.unwrap();
        mark_running_in(&mut tx, w, d, run, secret).await.unwrap();
        mark_running_in(&mut tx, w, d, run, secret).await.unwrap();
        if commit {
            tx.commit().await.unwrap();
        } else {
            assert_eq!(
                mark_running_in(&mut tx, w, d, run, [17; 32]).await,
                Err(Unauthorized)
            );
            tx.rollback().await.unwrap();
        }
        let state: (String, bool, i64) = sqlx::query_as(
            "SELECT status, credential_hash IS NOT NULL,
                 (SELECT count(*) FROM activity WHERE run_id = r.id AND action = 'run_started')
             FROM run r WHERE r.id = ?",
        )
        .bind(run.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let expected = if commit {
            ("running".to_owned(), true, 1)
        } else {
            ("starting".to_owned(), false, 0)
        };
        assert_eq!(state, expected);
    }
    let credential = RunCredential::on_link(link, run, secret);
    let payload = format!(r#"{{"tool":"read_issue","issue_id":"{issue_id}"}}"#);
    agent(&pool, &credential, Uuid::new_v4(), payload.as_bytes())
        .await
        .unwrap();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    link.check(&mut tx).await.unwrap();
    finish_run(&mut tx, w, d, run, RunStatus::Succeeded, None, "Done")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        agent(&pool, &credential, Uuid::new_v4(), payload.as_bytes())
            .await
            .err(),
        Some(Unauthorized)
    );
}

#[tokio::test]
async fn revoked_defaults_and_retained_checkouts_refuse_new_work_but_human_receipts_replay() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let (w, d) = (ws.workspace_id, ws.daemon_id);
    let link = pair(&pool, w, d).await;
    let call = |key, action| human(&pool, ws.identity, w, key, action);
    let settings = |repository_id| DepartmentSettings {
        name: "Backend".into(),
        coordinator: None,
        coordinator_name: None,
        repository_id,
        runtime: Runtime::Fake,
        run_limit: 2.try_into().unwrap(),
    };
    let create = || HumanAction::CreateDepartment {
        settings: settings(ws.repository_id),
    };
    let create_id = Uuid::new_v4();
    let created = call(create_id, create()).await.unwrap();
    let department_id = created.department_id.parse().unwrap();
    let update = |repo| HumanAction::UpdateDepartment {
        department_id,
        settings: settings(repo),
    };
    let update_id = Uuid::new_v4();
    let updated = call(update_id, update(ws.repository_id)).await.unwrap();
    let issue = call(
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
    let issue_id = issue.issue_id.unwrap().parse().unwrap();
    let start = |fresh| HumanAction::StartIssue { issue_id, fresh };
    let start_id = Uuid::new_v4();
    let started = call(start_id, start(false)).await.unwrap();
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    link.check(&mut tx).await.unwrap();
    let run = reserve_start_in(&mut tx, w, d)
        .await
        .unwrap()
        .unwrap()
        .run_id;
    mark_running_in(&mut tx, w, d, run, [3; 32]).await.unwrap();
    finish_run(&mut tx, w, d, run, RunStatus::Succeeded, None, "Ready")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    revoke(&pool, link).await;

    let chat = || HumanAction::Chat {
        department_id,
        body: "Hello".into(),
    };
    for action in [create(), update(ws.repository_id), chat(), start(false)] {
        assert_eq!(call(Uuid::new_v4(), action).await, Err(NotFound));
    }
    // Moving the department must not reassign an existing checkout.
    let (new, repo) = add_machine(&pool, w, Uuid::new_v4()).await;
    sqlx::query("UPDATE daemon SET connection_id = NULL WHERE workspace_id = ? AND id = ?")
        .bind(w.to_string())
        .bind(new.daemon_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    call(Uuid::new_v4(), update(repo)).await.unwrap();
    assert_eq!(call(create_id, create()).await, Ok(created));
    assert_eq!(call(update_id, update(ws.repository_id)).await, Ok(updated));
    assert_eq!(call(start_id, start(false)).await, Ok(started));
    for action in [
        update(ws.repository_id),
        start(false),
        start(true),
        HumanAction::Comment {
            stream: None,
            issue_id,
            body: "@Backend retry".into(),
        },
    ] {
        assert_eq!(call(Uuid::new_v4(), action).await, Err(NotFound));
    }
    let state: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM command), (SELECT count(*) FROM run),
            (SELECT count(*) FROM actor WHERE kind = 'worker'),
            (SELECT count(*) FROM message WHERE kind = 'comment'),
            (SELECT count(*) FROM action_receipt)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (1, 1, 1, 0, 5));
    // An unrevoked machine can queue work while offline.
    let home = call(Uuid::new_v4(), chat()).await.unwrap();
    let target: String =
        sqlx::query_scalar("SELECT daemon_id FROM run WHERE id = ? AND status = 'queued'")
            .bind(home.run_id.unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(target, new.daemon_id.to_string());
}

#[tokio::test]
async fn revoked_unknown_worker_misses_only_its_own_delivery() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let w = ws.workspace_id;
    let old = pair(&pool, w, ws.daemon_id).await;
    let team = Team::create(&pool, &ws, 1).await;
    let call = |action| human(&pool, ws.identity, w, Uuid::new_v4(), action);
    let (_, repository_id) = add_machine(&pool, w, Uuid::new_v4()).await;
    let department_id = team.id;
    let mut tx = pool.begin().await.unwrap();
    finish_run(
        &mut tx,
        w,
        ws.daemon_id,
        team.coordinator_run,
        RunStatus::Succeeded,
        None,
        "Done",
    )
    .await
    .unwrap();
    finish_run(
        &mut tx,
        w,
        ws.daemon_id,
        team.worker_run,
        RunStatus::Unknown,
        None,
        "",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    call(HumanAction::UpdateDepartment {
        department_id,
        settings: DepartmentSettings {
            name: "Backend".into(),
            coordinator: None,
            coordinator_name: None,
            repository_id,
            runtime: Runtime::Fake,
            run_limit: 2.try_into().unwrap(),
        },
    })
    .await
    .unwrap();
    let chat = |body: &str| HumanAction::Chat {
        department_id,
        body: body.into(),
    };
    let home = call(chat("Hello")).await.unwrap().run_id.unwrap();
    revoke(&pool, old).await;
    let issue_id = team.issue;
    for action in [
        HumanAction::StartIssue {
            issue_id,
            fresh: false,
        },
        chat("@Tansy"),
        HumanAction::Comment {
            issue_id,
            body: "@Tansy".into(),
            stream: None,
        },
    ] {
        assert_eq!(call(action).await, Err(NotFound));
    }
    let body = "@Backend @Tansy";
    // A failed write is still a transaction failure, even on the missed row.
    sqlx::query(
        "CREATE TRIGGER fail_missed BEFORE INSERT ON agent_call WHEN NEW.state = 'missed'
         BEGIN SELECT RAISE(ABORT, 'failed delivery write'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(call(chat(body)).await, Err(Internal));
    let saved: i64 = sqlx::query_scalar("SELECT count(*) FROM message WHERE body = ?")
        .bind(body)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, 0);
    sqlx::query("DROP TRIGGER fail_missed")
        .execute(&pool)
        .await
        .unwrap();

    let receipt = call(chat(body)).await.unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.target_run_id, c.state FROM agent_call c JOIN message m
         ON m.workspace_id = c.workspace_id AND m.id = c.message_id
         WHERE m.id = ? AND m.body = ? ORDER BY c.seq",
    )
    .bind(receipt.message_id)
    .bind(body)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (home, "pending".into()),
            (team.worker_run.to_string(), "missed".into())
        ]
    );
}
