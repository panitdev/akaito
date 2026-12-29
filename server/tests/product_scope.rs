pub mod support;

use akaito_server::product::{
    ErrorCode::{self, Forbidden, IdempotencyConflict, IssueLimitReached, NotFound, Unauthorized},
    HumanAction, Receipt, Tool,
    departments::{DepartmentSettings, Runtime},
    issues::IssueStatus,
    runs::Delivery,
    scope::{Authorized, RunCredential, Scope},
};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use support::{Team, TestWorkspace, database};
use uuid::Uuid;

impl Team {
    fn receipt(&self) -> Receipt {
        Receipt {
            department_id: self.id.to_string(),
            issue_id: Some(self.issue.to_string()),
            message_id: None,
            run_id: Some(self.worker_run.to_string()),
            delivery: None,
        }
    }
}

fn execute(result: Result<Authorized, ErrorCode>) -> Scope {
    match result.unwrap() {
        Authorized::Execute(scope) => scope,
        Authorized::Replay(_) => panic!("unexpected replay"),
    }
}

fn replay(result: Result<Authorized, ErrorCode>) -> Receipt {
    match result.unwrap() {
        Authorized::Replay(receipt) => receipt,
        Authorized::Execute(_) => panic!("receipt missing"),
    }
}

fn read(issue_id: Uuid) -> Tool {
    Tool::ReadIssue {
        issue_id,
        stream: None,
        messages_before: None,
        attempts_before: None,
        activity_before: None,
    }
}

fn comment(issue_id: Uuid) -> Tool {
    Tool::Comment {
        issue_id,
        body: "Working".to_owned(),
    }
}

#[tokio::test]
async fn owners_cannot_cross_workspace_boundaries_even_with_a_shared_identity() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let foreign = Team::create(&pool, &other, 3).await;
    let key = Uuid::new_v4();
    let action = HumanAction::StartIssue {
        issue_id: team.issue,
        fresh: false,
    };
    let result = Scope::human(&pool, ws.identity, ws.workspace_id, key, &action).await;
    execute(result).commit(team.receipt()).await.unwrap();
    let outsider = IdentityId::new();
    assert_eq!(
        Scope::owner_read(&pool, outsider, ws.workspace_id)
            .await
            .err(),
        Some(NotFound)
    );
    assert_eq!(
        Scope::human(&pool, outsider, ws.workspace_id, key, &action)
            .await
            .err(),
        Some(NotFound)
    );

    let settings = |repository_id| DepartmentSettings {
        name: "Team".into(),
        coordinator: None,
        coordinator_name: None,
        repository_id,
        runtime: Runtime::Fake,
        run_limit: 2.try_into().unwrap(),
    };
    for action in [
        HumanAction::CreateDepartment {
            settings: settings(other.repository_id),
        },
        HumanAction::UpdateDepartment {
            department_id: foreign.id,
            settings: settings(ws.repository_id),
        },
        HumanAction::Chat {
            department_id: foreign.id,
            body: "Hi".into(),
        },
        HumanAction::CreateIssue {
            department_id: team.id,
            title: "Test".into(),
            body: "".into(),
            origin_message_id: Some(foreign.origin),
        },
        HumanAction::Comment {
            stream: None,
            issue_id: foreign.issue,
            body: "Hi".into(),
        },
        HumanAction::StartIssue {
            issue_id: foreign.issue,
            fresh: false,
        },
        HumanAction::SetStatus {
            issue_id: foreign.issue,
            status: IssueStatus::Done,
        },
        HumanAction::StopRun {
            target_run_id: foreign.worker_run,
        },
    ] {
        // A changed payload on an existing key must still authorize its new target first.
        let result = Scope::human(&pool, ws.identity, ws.workspace_id, key, &action).await;
        assert_eq!(result.err(), Some(NotFound), "{action:?}");
    }
    assert_eq!(
        Scope::human(&pool, ws.identity, other.workspace_id, key, &action)
            .await
            .err(),
        Some(NotFound)
    );
    for tool in [
        read(foreign.issue),
        comment(foreign.issue),
        Tool::MessageWorker {
            issue_id: foreign.issue,
            body: "test".into(),
        },
        Tool::StopRun {
            target_run_id: foreign.worker_run,
        },
    ] {
        assert_eq!(
            Scope::agent(&pool, &team.coordinator, key, &tool)
                .await
                .err(),
            Some(NotFound)
        );
    }
}

#[tokio::test]
async fn agent_permissions_depend_on_role_department_and_issue() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let same_department = Uuid::new_v4();
    team.add_issue(&pool, &ws, same_department, 2).await;
    let other = Team::create(&pool, &ws, 3).await;
    let key = Uuid::new_v4();
    let issue_id = team.issue;
    let lead = &team.coordinator;
    let worker = &team.worker;
    for tool in [
        Tool::ListIssues {
            before: Some(same_department),
        },
        Tool::CreateIssue {
            title: "Fix".into(),
            body: String::new(),
        },
        Tool::StartIssue { issue_id },
        Tool::MessageWorker {
            issue_id,
            body: "test".into(),
        },
        Tool::SetStatus {
            issue_id,
            status: IssueStatus::InReview,
        },
        Tool::SetStatus {
            issue_id,
            status: IssueStatus::Done,
        },
        Tool::StopRun {
            target_run_id: team.worker_run,
        },
    ] {
        execute(Scope::agent(&pool, lead, key, &tool).await);
        assert_eq!(
            Scope::agent(&pool, worker, key, &tool).await.err(),
            Some(Forbidden),
            "{tool:?}"
        );
    }
    let question = Tool::AskCoordinator {
        body: "Which branch?".into(),
    };
    execute(Scope::agent(&pool, worker, key, &question).await);
    assert_eq!(
        Scope::agent(&pool, lead, key, &question).await.err(),
        Some(Forbidden)
    );
    let request = Tool::RequestReview { issue_id };
    execute(Scope::agent(&pool, worker, key, &request).await);
    assert_eq!(
        Scope::agent(&pool, lead, key, &request).await.err(),
        Some(Forbidden)
    );
    for tool in [read(issue_id), comment(issue_id)] {
        for credential in [lead, worker] {
            execute(Scope::agent(&pool, credential, key, &tool).await);
        }
    }
    for tool in [read(same_department), comment(same_department)] {
        execute(Scope::agent(&pool, lead, key, &tool).await);
        assert_eq!(
            Scope::agent(&pool, worker, key, &tool).await.err(),
            Some(NotFound)
        );
    }
    for tool in [
        read(other.issue),
        comment(other.issue),
        Tool::MessageWorker {
            issue_id: other.issue,
            body: "test".into(),
        },
        Tool::ListIssues {
            before: Some(other.issue),
        },
        Tool::StartIssue {
            issue_id: other.issue,
        },
        Tool::SetStatus {
            issue_id: other.issue,
            status: IssueStatus::Canceled,
        },
        Tool::StopRun {
            target_run_id: other.worker_run,
        },
    ] {
        assert_eq!(
            Scope::agent(&pool, lead, key, &tool).await.err(),
            Some(NotFound),
            "{tool:?}"
        );
    }
    let request = Tool::RequestReview {
        issue_id: same_department,
    };
    assert_eq!(
        Scope::agent(&pool, worker, key, &request).await.err(),
        Some(NotFound)
    );
    let forged = format!(
        r#"{{"tool":"comment","issue_id":"{issue_id}","body":"ok","actor_id":"{}"}}"#,
        team.coordinator_id
    );
    assert!(serde_json::from_str::<Tool>(&forged).is_err());
}

async fn denied(pool: &SqlitePool, credential: &RunCredential, key: Uuid, issue_id: Uuid) {
    for (key, tool) in [
        (key, read(issue_id)),
        (key, comment(issue_id)),
        (Uuid::new_v4(), comment(issue_id)),
    ] {
        assert_eq!(
            Scope::agent(pool, credential, key, &tool).await.err(),
            Some(Unauthorized)
        );
    }
}

#[tokio::test]
async fn every_read_write_and_replay_requires_the_actual_live_run() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let key = Uuid::new_v4();
    let tool = comment(team.issue);
    let call = || Scope::agent(&pool, &team.worker, key, &tool);
    let receipt = execute(call().await).commit(team.receipt()).await.unwrap();
    assert_eq!(replay(call().await), receipt);

    let workspace = ws.workspace_id;
    let daemon = ws.daemon_id;
    let run = team.worker_run;
    let secret: [u8; 32] = Sha256::digest(run.as_bytes()).into();
    for forged in [
        RunCredential::new(other.workspace_id, daemon, run, secret),
        RunCredential::new(workspace, other.daemon_id, run, secret),
        RunCredential::new(workspace, daemon, team.coordinator_run, secret),
        RunCredential::new(workspace, daemon, run, [1; 32]),
        RunCredential::new(workspace, daemon, run, Sha256::digest(secret).into()),
    ] {
        denied(&pool, &forged, key, team.issue).await;
    }
    for state in [
        "status='queued'",
        "status='starting'",
        "status='waiting_approval'",
        "status='canceling'",
        "status='running', ended_at=8",
        "ended_at=NULL, credential_hash=NULL",
        "status='succeeded', ended_at=9",
    ] {
        sqlx::query(&format!(
            "UPDATE run SET {state} WHERE workspace_id=? AND id=?"
        ))
        .bind(workspace.to_string())
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
        denied(&pool, &team.worker, key, team.issue).await;
    }
    sqlx::query("UPDATE run SET status='running', ended_at=NULL, credential_hash=? WHERE workspace_id=? AND id=?")
        .bind(Sha256::digest(secret).as_slice())
        .bind(workspace.to_string())
        .bind(run.to_string())
        .execute(&pool).await.unwrap();
    assert_eq!(replay(call().await), receipt);
    sqlx::query("UPDATE actor SET retired_at=10 WHERE workspace_id=? AND id=?")
        .bind(workspace.to_string())
        .bind(team.worker_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    denied(&pool, &team.worker, key, team.issue).await;
}

#[tokio::test]
async fn each_caller_run_has_its_own_receipts_and_immutable_attribution() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let key = Uuid::new_v4();
    let tool = comment(team.issue);
    let action = HumanAction::Comment {
        stream: None,
        issue_id: team.issue,
        body: "Working".into(),
    };
    let human = || Scope::human(&pool, ws.identity, ws.workspace_id, key, &action);
    for (credential, actor_id, run_id) in [
        (None, ws.actor_id, None),
        (
            Some(&team.coordinator),
            team.coordinator_id,
            Some(team.coordinator_run),
        ),
        (Some(&team.worker), team.worker_id, Some(team.worker_run)),
    ] {
        let call = || async {
            match credential {
                Some(credential) => Scope::agent(&pool, credential, key, &tool).await,
                None => human().await,
            }
        };
        let mut scope = execute(call().await);
        scope
            .activity(
                &team.id.to_string(),
                Some(&team.issue.to_string()),
                "status",
                Some("open"),
                Some("in_review"),
            )
            .await
            .unwrap();
        let mut receipt = team.receipt();
        receipt.message_id = Some(Uuid::new_v4().to_string());
        receipt.delivery = Some(Delivery::Queued);
        let saved = scope.commit(receipt).await.unwrap();
        assert_eq!(replay(call().await), saved);
        let row = sqlx::query(
            "SELECT a.initiated_by, a.run_id, a.action, a.before, a.after, a.created_at,
                    r.payload_hash, r.created_at AS received, r.run_id AS result
             FROM activity a JOIN action_receipt r
               ON a.workspace_id = r.workspace_id AND a.actor_id = r.actor_id AND a.run_id IS r.caller_run_id
             WHERE a.workspace_id = ? AND a.actor_id = ? AND r.request_id = ?",
        )
        .bind(ws.workspace_id.to_string())
        .bind(actor_id.to_string())
        .bind(key.to_string())
        .fetch_one(&pool).await.unwrap();
        assert_eq!(
            row.get::<String, _>("initiated_by"),
            ws.actor_id.to_string()
        );
        assert_eq!(
            row.get::<Option<String>, _>("run_id"),
            run_id.map(|id| id.to_string())
        );
        assert_eq!(row.get::<String, _>("action"), "status");
        assert_eq!(row.get::<String, _>("before"), "open");
        assert_eq!(row.get::<String, _>("after"), "in_review");
        let time: i64 = row.get("created_at");
        assert_eq!(time, row.get::<i64, _>("received"));
        assert!(time > 1_000_000_000_000);
        assert_eq!(row.get::<String, _>("result"), team.worker_run.to_string());
        let payload = if credential.is_some() {
            serde_json::to_vec(&tool)
        } else {
            serde_json::to_vec(&action)
        };
        assert_eq!(
            row.get::<Vec<u8>, _>("payload_hash"),
            Sha256::digest(payload.unwrap()).as_slice()
        );
    }
    let changed = Tool::Comment {
        issue_id: team.issue,
        body: "Changed".into(),
    };
    assert_eq!(
        Scope::agent(&pool, &team.worker, key, &changed).await.err(),
        Some(IdempotencyConflict)
    );
    let next = Uuid::new_v4();
    sqlx::query("UPDATE run SET status='succeeded', credential_hash=NULL, ended_at=8 WHERE workspace_id=? AND id=?")
        .bind(ws.workspace_id.to_string())
        .bind(team.worker_run.to_string())
        .execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id,
                          repository_id, worktree_id, initiated_by, status, created_at)
         SELECT workspace_id, ?, department_id, issue_id, actor_id, session_id, daemon_id,
                repository_id, worktree_id, initiated_by, 'queued', 9 FROM run WHERE workspace_id=? AND id=?",
    )
    .bind(next.to_string())
    .bind(ws.workspace_id.to_string())
    .bind(team.worker_run.to_string())
    .execute(&pool).await.unwrap();
    let worker = ws.activate(&pool, next, [7; 32]).await;
    let result = Scope::agent(&pool, &worker, key, &changed).await;
    let mut receipt = team.receipt();
    receipt.run_id = Some(next.to_string());
    let next_receipt = execute(result).commit(receipt).await.unwrap();
    assert_eq!(
        replay(Scope::agent(&pool, &worker, key, &changed).await),
        next_receipt
    );
    denied(&pool, &team.worker, key, team.issue).await;
}

#[tokio::test]
async fn fifth_issue_replays_but_a_sixth_key_is_rejected() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    for number in 2..=5 {
        team.add_issue(&pool, &ws, Uuid::new_v4(), number).await;
    }
    let key = Uuid::new_v4();
    let tool = Tool::CreateIssue {
        title: "Fix".into(),
        body: String::new(),
    };
    let call = |key| Scope::agent(&pool, &team.coordinator, key, &tool);
    let scope = execute(call(key).await);
    let id = Uuid::new_v4();
    let receipt = scope
        .commit(Receipt {
            department_id: team.id.to_string(),
            issue_id: Some(id.to_string()),
            message_id: None,
            run_id: None,
            delivery: None,
        })
        .await
        .unwrap();
    // Arrange the product row separately until the issue operation lands.
    team.add_issue(&pool, &ws, id, 6).await;
    assert_eq!(replay(call(key).await), receipt);
    assert_eq!(call(Uuid::new_v4()).await.err(), Some(IssueLimitReached));

    let other = Team::create(&pool, &ws, 2).await;
    execute(Scope::agent(&pool, &other.coordinator, key, &tool).await);
    sqlx::query("UPDATE run SET origin_message_id=? WHERE workspace_id=? AND id=?")
        .bind(other.origin.to_string())
        .bind(ws.workspace_id.to_string())
        .bind(team.coordinator_run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(call(key).await.err(), Some(NotFound));
}

#[tokio::test]
async fn concurrent_retry_runs_once_and_each_key_keeps_its_receipt() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let key = Uuid::new_v4();
    let action = HumanAction::StartIssue {
        issue_id: team.issue,
        fresh: false,
    };
    let call = |key| Scope::human(&pool, ws.identity, ws.workspace_id, key, &action);
    let attempt = || async {
        match call(key).await.unwrap() {
            Authorized::Execute(mut scope) => {
                scope
                    .activity(
                        &team.id.to_string(),
                        Some(&team.issue.to_string()),
                        "start",
                        None,
                        Some("running"),
                    )
                    .await
                    .unwrap();
                (true, scope.commit(team.receipt()).await.unwrap())
            }
            Authorized::Replay(receipt) => (false, receipt),
        }
    };
    let (first, second) = tokio::join!(attempt(), attempt());
    assert_ne!(first.0, second.0);
    assert_eq!(first.1, second.1);

    let coalesced = Uuid::new_v4();
    execute(call(coalesced).await)
        .commit(team.receipt())
        .await
        .unwrap();
    sqlx::query("UPDATE run SET status='succeeded', ended_at=9, credential_hash=NULL WHERE workspace_id=? AND id=?")
        .bind(ws.workspace_id.to_string())
        .bind(team.worker_run.to_string())
        .execute(&pool).await.unwrap();
    for key in [key, coalesced] {
        let equivalent: HumanAction = serde_json::from_value(serde_json::json!({
            "issue_id": team.issue, "action": "start_issue"
        }))
        .unwrap();
        let outcome = Scope::human(&pool, ws.identity, ws.workspace_id, key, &equivalent).await;
        assert_eq!(replay(outcome), first.1);
        let changed = HumanAction::StartIssue {
            issue_id: team.issue,
            fresh: true,
        };
        let outcome = Scope::human(&pool, ws.identity, ws.workspace_id, key, &changed).await;
        assert_eq!(outcome.err(), Some(IdempotencyConflict));
    }
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM activity), (SELECT count(*) FROM action_receipt)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (1, 2));
}

#[tokio::test]
async fn reads_take_no_write_lock_and_failed_mutations_leave_nothing() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let key = Uuid::new_v4();
    let writer = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    let owner = Scope::owner_read(&pool, ws.identity, ws.workspace_id)
        .await
        .unwrap();
    let agent = execute(Scope::agent(&pool, &team.worker, key, &read(team.issue)).await);
    for mut read in [owner, agent] {
        assert_eq!(
            read.activity(&team.id.to_string(), None, "start", None, None)
                .await,
            Err(Forbidden)
        );
        assert_eq!(read.commit(team.receipt()).await, Err(Forbidden));
    }
    writer.rollback().await.unwrap();

    let tool = comment(team.issue);
    let call = || Scope::agent(&pool, &team.worker, key, &tool);
    for fail_at_commit in [false, true] {
        let mut scope = execute(call().await);
        scope
            .activity(
                &team.id.to_string(),
                Some(&team.issue.to_string()),
                "comment",
                None,
                None,
            )
            .await
            .unwrap();
        if fail_at_commit {
            let mut invalid = team.receipt();
            invalid.run_id = Some(Uuid::new_v4().to_string());
            assert_eq!(scope.commit(invalid).await, Err(ErrorCode::Internal));
        } else {
            drop(scope);
        }
        let counts: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM activity), (SELECT count(*) FROM action_receipt)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(counts, (0, 0));
    }
    execute(call().await).commit(team.receipt()).await.unwrap();
}

#[tokio::test]
async fn database_errors_expose_only_the_public_status_and_code() {
    use axum::{body::to_bytes, http::StatusCode, response::IntoResponse};

    let (_dir, pool) = database().await;
    let internal = sqlx::query("SELECT * FROM private_table")
        .execute(&pool)
        .await
        .unwrap_err();
    for (error, status, code) in [
        (internal, StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        (sqlx::Error::RowNotFound, StatusCode::NOT_FOUND, "not_found"),
    ] {
        let response = ErrorCode::from(error).into_response();
        assert_eq!(response.status(), status);
        let body = to_bytes(response.into_body(), 128).await.unwrap();
        assert_eq!(body, format!(r#"{{"code":"{code}"}}"#));
    }
}
