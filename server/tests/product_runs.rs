pub mod support;

use akaito_server::product::{
    ErrorCode::{
        self, Forbidden, IdempotencyConflict, Internal, InvalidInput, NotFound, RunUnknown,
        Unauthorized,
    },
    HumanAction, Receipt, Tool,
    runs::{
        RunStatus::{self, *},
        finish_run, mark_running, reserve_start,
    },
    scope::{Authorized, RunCredential, Scope},
};
use pyratite::IdentityId;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use support::{Team, TestWorkspace, database};
use uuid::Uuid;

fn execute(auth: Authorized) -> Scope {
    match auth {
        Authorized::Execute(scope) => scope,
        Authorized::Replay(_) => panic!("unexpected replay"),
    }
}

impl Team {
    async fn switch_machine(&self, pool: &SqlitePool, ws: &TestWorkspace) -> Uuid {
        let department = self.id;
        let daemon = Uuid::new_v4();
        let repo = Uuid::new_v4();
        let workspace = ws.workspace_id;
        sqlx::raw_sql(&format!(
            "INSERT INTO daemon (workspace_id, id, name) VALUES ('{workspace}', '{daemon}', 'new');
         INSERT INTO repository (workspace_id, id, daemon_id, name)
            VALUES ('{workspace}', '{repo}', '{daemon}', 'new');
         UPDATE department SET repository_id = '{repo}', runtime = 'codex', run_limit = 1
         WHERE workspace_id = '{workspace}' AND id = '{department}';"
        ))
        .execute(pool)
        .await
        .unwrap();
        daemon
    }

    // The issue module will own worker assignment. Stage just that input.
    async fn assigned(&self, pool: &SqlitePool, ws: &TestWorkspace, number: i64) -> (Uuid, Uuid) {
        let issue = Uuid::new_v4();
        let worker = Uuid::new_v4();
        self.add_issue(pool, ws, issue, number).await;
        sqlx::query(
            "INSERT INTO actor (workspace_id, id, kind, department_id, issue_id, name, name_key)
             VALUES (?, ?, 'worker', ?, ?, ?, ?)",
        )
        .bind(ws.workspace_id.to_string())
        .bind(worker.to_string())
        .bind(self.id.to_string())
        .bind(issue.to_string())
        .bind(format!("Worker {number}"))
        .bind(format!("worker {number}"))
        .execute(pool)
        .await
        .unwrap();
        (issue, worker)
    }

    async fn queue(&self, auth: Authorized, issue: Option<Uuid>) -> Result<Uuid, ErrorCode> {
        let receipt = match auth {
            Authorized::Replay(receipt) => receipt,
            Authorized::Execute(mut scope) => {
                let department_id = self.id.to_string();
                let issue_id = issue.map(|id| id.to_string());
                let run_id = scope
                    .queue_run(
                        &department_id,
                        issue_id.as_deref(),
                        Some(&self.origin.to_string()),
                    )
                    .await?;
                scope
                    .commit(Receipt {
                        department_id,
                        issue_id,
                        message_id: None,
                        run_id: Some(run_id),
                        delivery: None,
                    })
                    .await?
            }
        };
        Ok(receipt.run_id.unwrap().parse().unwrap())
    }

    async fn start(
        &self,
        pool: &SqlitePool,
        ws: &TestWorkspace,
        key: Uuid,
        issue: Option<Uuid>,
    ) -> Result<Uuid, ErrorCode> {
        let action = match issue {
            Some(issue_id) => HumanAction::StartIssue {
                issue_id,
                fresh: false,
            },
            None => HumanAction::Chat {
                department_id: self.id,
                body: "Fix".into(),
            },
        };
        let auth = Scope::human(pool, ws.identity, ws.workspace_id, key, &action).await?;
        self.queue(auth, issue).await
    }

    async fn delegate(&self, pool: &SqlitePool, issue_id: Uuid) -> Result<Uuid, ErrorCode> {
        let auth = Scope::agent(
            pool,
            &self.coordinator,
            Uuid::new_v4(),
            &Tool::StartIssue { issue_id },
        )
        .await?;
        self.queue(auth, Some(issue_id)).await
    }
}

impl TestWorkspace {
    async fn reserve(&self, pool: &SqlitePool) -> Option<Uuid> {
        let start = reserve_start(pool, self.workspace_id, self.daemon_id)
            .await
            .unwrap()?;
        let command: String = sqlx::query_scalar(
            "SELECT id FROM command WHERE workspace_id = ? AND daemon_id = ? AND run_id = ? AND kind = 'start'",
        )
        .bind(self.workspace_id.to_string()).bind(self.daemon_id.to_string())
        .bind(start.run_id.to_string()).fetch_one(pool).await.unwrap();
        assert_eq!(command, start.command_id.to_string());
        Some(start.run_id)
    }

    async fn stop(&self, pool: &SqlitePool, target_run_id: Uuid) -> Result<Receipt, ErrorCode> {
        let action = HumanAction::StopRun { target_run_id };
        let mut scope = execute(
            Scope::human(
                pool,
                self.identity,
                self.workspace_id,
                Uuid::new_v4(),
                &action,
            )
            .await?,
        );
        let receipt = scope.stop_run(target_run_id).await?;
        scope.commit(receipt).await
    }

    async fn finish(
        &self,
        pool: &SqlitePool,
        run: Uuid,
        status: RunStatus,
        body: &str,
    ) -> Result<Option<String>, ErrorCode> {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let id = finish_run(
            &mut tx,
            self.workspace_id,
            self.daemon_id,
            run,
            status,
            Some("native"),
            body,
        )
        .await?;
        tx.commit().await.unwrap();
        Ok(id)
    }
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn read_issue(
    pool: &SqlitePool,
    credential: &RunCredential,
    issue_id: Uuid,
) -> Result<(), ErrorCode> {
    let read = Tool::ReadIssue {
        issue_id,
        stream: None,
        messages_before: None,
        attempts_before: None,
        activity_before: None,
    };
    Scope::agent(pool, credential, Uuid::new_v4(), &read)
        .await
        .map(|_| ())
}

#[tokio::test]
async fn concurrent_starts_share_one_attempt_and_delayed_retries_cannot_restart_it() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (issue, worker) = team.assigned(&pool, &ws, 2).await;
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let start = |key| team.start(&pool, &ws, key, Some(issue));
    let (a, b, c) = tokio::join!(start(first), start(second), start(first));
    let run = a.unwrap();
    assert_eq!(b, Ok(run));
    assert_eq!(c, Ok(run));
    assert_eq!(count(&pool, "SELECT count(*) FROM action_receipt").await, 2);
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 1);
    assert_eq!(count(&pool, "SELECT count(*) FROM activity").await, 1);
    let row = sqlx::query(
        "SELECT r.actor_id, r.parent_run_id, s.conversation_id = i.conversation_id AS same_thread,
                t.branch, t.base_revision, a.actor_id AS caller, a.run_id, a.action
         FROM run r JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         JOIN issue i ON i.workspace_id = r.workspace_id AND i.id = r.issue_id
         JOIN worktree t ON t.workspace_id = r.workspace_id AND t.id = r.worktree_id
         JOIN activity a ON a.workspace_id = r.workspace_id AND a.after = r.id
         WHERE r.id = ? AND r.status = 'queued'",
    ).bind(run.to_string()).fetch_one(&pool).await.unwrap();
    assert_eq!(row.get::<String, _>("actor_id"), worker.to_string());
    assert!(row.get::<bool, _>("same_thread"));
    assert_eq!(row.get::<String, _>("caller"), ws.actor_id.to_string());
    assert_eq!(row.get::<String, _>("action"), "run_queued");
    for field in ["parent_run_id", "branch", "base_revision", "run_id"] {
        assert!(row.get::<Option<String>, _>(field).is_none());
    }
    assert_eq!(ws.reserve(&pool).await, Some(run));
    ws.finish(&pool, run, Failed, "startup failed")
        .await
        .unwrap();
    for key in [first, second] {
        assert_eq!(start(key).await, Ok(run));
    }
    assert_eq!(ws.reserve(&pool).await, None);
    let retry = start(Uuid::new_v4()).await.unwrap();
    assert_ne!(retry, run);
    assert_eq!(
        count(
            &pool,
            "SELECT count(DISTINCT session_id) FROM run WHERE status IN ('failed', 'queued')"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(DISTINCT worktree_id) FROM run WHERE status IN ('failed', 'queued')"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn credentials_attach_once_to_an_admitted_run_and_expire_with_it() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (issue, _) = team.assigned(&pool, &ws, 2).await;
    let run = team.delegate(&pool, issue).await.unwrap();
    let secret = [47; 32];
    let mark = |secret| mark_running(&pool, ws.workspace_id, ws.daemon_id, run, secret);
    assert_eq!(mark(secret).await, Err(InvalidInput));
    assert_eq!(
        ws.finish(&pool, run, Succeeded, "early").await,
        Err(InvalidInput)
    );
    let wrong = [
        (other.workspace_id, ws.daemon_id),
        (ws.workspace_id, other.daemon_id),
    ];
    for (workspace, daemon) in wrong {
        assert_eq!(reserve_start(&pool, workspace, daemon).await, Ok(None));
    }
    assert_eq!(ws.reserve(&pool).await, Some(run));
    for (workspace, daemon) in wrong {
        assert_eq!(
            mark_running(&pool, workspace, daemon, run, secret).await,
            Err(NotFound)
        );
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        assert_eq!(
            finish_run(&mut tx, workspace, daemon, run, Failed, None, "").await,
            Err(NotFound)
        );
    }
    let credential = RunCredential::new(ws.workspace_id, ws.daemon_id, run, secret);
    assert_eq!(
        read_issue(&pool, &credential, issue).await,
        Err(Unauthorized)
    );
    mark(secret).await.unwrap();
    mark(secret).await.unwrap();
    assert_eq!(mark([48; 32]).await, Err(Unauthorized));
    let replacement = RunCredential::new(ws.workspace_id, ws.daemon_id, run, [48; 32]);
    assert_eq!(
        read_issue(&pool, &replacement, issue).await,
        Err(Unauthorized)
    );
    read_issue(&pool, &credential, issue).await.unwrap();
    let saved: Vec<u8> = sqlx::query_scalar("SELECT credential_hash FROM run WHERE id = ?")
        .bind(run.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, Sha256::digest(secret).as_slice());
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE action = 'run_started'"
        )
        .await,
        1
    );
    assert_eq!(ws.finish(&pool, run, Running, "").await, Err(InvalidInput));
    ws.finish(&pool, run, Succeeded, "완료").await.unwrap();
    assert_eq!(
        read_issue(&pool, &credential, issue).await,
        Err(Unauthorized)
    );
    assert!(mark(secret).await.is_err());
    assert_eq!(count(&pool, "SELECT count(*) FROM run WHERE status = 'succeeded' AND credential_hash IS NULL AND started_at IS NOT NULL AND ended_at IS NOT NULL AND native_stop_reason = 'native'").await, 1);
}

#[tokio::test]
async fn worker_result_and_home_notice_are_scoped_attributed_and_idempotent() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (issue, worker) = team.assigned(&pool, &ws, 2).await;
    let run = team.delegate(&pool, issue).await.unwrap();
    assert_eq!(ws.reserve(&pool).await, Some(run));
    mark_running(&pool, ws.workspace_id, ws.daemon_id, run, [7; 32])
        .await
        .unwrap();
    let row = sqlx::query(
        "SELECT r.actor_id, r.initiated_by, r.parent_run_id, r.origin_message_id,
                a.actor_id AS caller, a.run_id AS caller_run, a.initiated_by AS caller_human
         FROM run r JOIN activity a ON a.workspace_id = r.workspace_id AND a.after = r.id
         WHERE r.id = ? AND a.action = 'run_queued'",
    )
    .bind(run.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.get::<String, _>("actor_id"), worker.to_string());
    assert_eq!(
        row.get::<String, _>("caller"),
        team.coordinator_id.to_string()
    );
    assert_eq!(
        row.get::<String, _>("origin_message_id"),
        team.origin.to_string()
    );
    for field in ["initiated_by", "caller_human"] {
        assert_eq!(row.get::<String, _>(field), ws.actor_id.to_string());
    }
    for field in ["parent_run_id", "caller_run"] {
        assert_eq!(
            row.get::<String, _>(field),
            team.coordinator_run.to_string()
        );
    }

    let body = "수정 완료 @개발1";
    let (a, b) = tokio::join!(
        ws.finish(&pool, run, Succeeded, body),
        ws.finish(&pool, run, Succeeded, body)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a.is_some(), b.is_some());
    let result_id = a.or(b).unwrap();
    let mentioned: Vec<String> = sqlx::query_scalar(
        "SELECT actor_id FROM message_mention WHERE workspace_id = ? AND message_id = ? ORDER BY start",
    )
    .bind(ws.workspace_id.to_string())
    .bind(&result_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(mentioned, [team.coordinator_id.to_string()]);
    assert_eq!(
        ws.finish(&pool, run, Succeeded, "different").await,
        Err(IdempotencyConflict)
    );
    assert_eq!(
        ws.finish(&pool, run, Failed, body).await,
        Err(IdempotencyConflict)
    );
    let result = sqlx::query(
        "SELECT m.body, m.actor_id, m.run_id, m.initiated_by
         FROM message m JOIN issue i ON i.workspace_id = m.workspace_id AND i.conversation_id = m.conversation_id
         WHERE m.id = ? AND m.kind = 'result' AND m.delivery = 'none' AND i.id = ?",
    ).bind(&result_id).bind(issue.to_string()).fetch_one(&pool).await.unwrap();
    assert_eq!(result.get::<String, _>("body"), body);
    assert_eq!(result.get::<String, _>("actor_id"), worker.to_string());
    assert_eq!(result.get::<String, _>("run_id"), run.to_string());
    assert_eq!(
        result.get::<String, _>("initiated_by"),
        ws.actor_id.to_string()
    );
    let notice = sqlx::query(
        "SELECT m.conversation_id, m.source_run_id, m.linked_issue_id, m.initiated_by
         FROM message m JOIN workspace w ON w.workspace_id = m.workspace_id AND w.system_actor_id = m.actor_id
         WHERE m.kind = 'notice' AND m.delivery = 'none' AND m.run_id IS NULL",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(
        notice.get::<String, _>("conversation_id"),
        team.home.to_string()
    );
    assert_eq!(notice.get::<String, _>("source_run_id"), run.to_string());
    assert_eq!(
        notice.get::<String, _>("linked_issue_id"),
        issue.to_string()
    );
    assert_eq!(
        notice.get::<String, _>("initiated_by"),
        ws.actor_id.to_string()
    );
    let activity: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT action, before, after FROM activity WHERE actor_id = ? AND run_id = ?
         AND initiated_by = ? AND issue_id = ? ORDER BY seq",
    )
    .bind(worker.to_string())
    .bind(run.to_string())
    .bind(ws.actor_id.to_string())
    .bind(issue.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        activity,
        [
            ("run_started".into(), "starting".into(), "running".into()),
            ("run_finished".into(), "running".into(), "succeeded".into()),
        ]
    );
    let home = ws
        .finish(&pool, team.coordinator_run, Succeeded, "OK")
        .await
        .unwrap()
        .unwrap();
    let home_actor: String = sqlx::query_scalar(
        "SELECT actor_id FROM message WHERE id = ? AND conversation_id = ? AND run_id = ? AND kind = 'result'",
    ).bind(home).bind(team.home.to_string()).bind(team.coordinator_run.to_string())
        .fetch_one(&pool).await.unwrap();
    assert_eq!(home_actor, team.coordinator_id.to_string());
    assert_eq!(
        count(&pool, "SELECT count(*) FROM message WHERE kind = 'result'").await,
        2
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM message WHERE kind = 'notice'").await,
        1
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 1);
    assert_eq!(ws.reserve(&pool).await, None);
}

#[tokio::test]
async fn admission_serializes_two_issue_slots_and_keeps_home_independent() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await; // one worker already running
    let mut pending = Vec::new();
    for number in 2..=4 {
        let (issue, _) = team.assigned(&pool, &ws, number).await;
        pending.push(team.delegate(&pool, issue).await.unwrap());
    }
    ws.finish(&pool, team.coordinator_run, Succeeded, "OK")
        .await
        .unwrap();
    let home = team.start(&pool, &ws, Uuid::new_v4(), None).await.unwrap();
    let (a, b, c) = tokio::join!(ws.reserve(&pool), ws.reserve(&pool), ws.reserve(&pool));
    let admitted = [a, b, c];
    assert!(admitted.contains(&Some(home)));
    assert!(admitted.contains(&Some(pending[0])));
    assert!(admitted.contains(&None));
    let session: String =
        sqlx::query_scalar("SELECT session_id FROM run WHERE id = ? AND worktree_id IS NULL")
            .bind(home.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(session, team.chat_session.to_string());
    let run = pending[0];
    mark_running(&pool, ws.workspace_id, ws.daemon_id, run, [88; 32])
        .await
        .unwrap();
    sqlx::query("UPDATE run SET status = 'waiting_approval' WHERE id = ?")
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ws.reserve(&pool).await, None);
    ws.stop(&pool, run).await.unwrap();
    assert_eq!(ws.reserve(&pool).await, None);
    ws.finish(&pool, run, Canceled, "stopped").await.unwrap();
    assert_eq!(ws.reserve(&pool).await, Some(pending[1]));
    assert_eq!(ws.reserve(&pool).await, None);
    sqlx::query("UPDATE department SET run_limit = 3")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ws.reserve(&pool).await, Some(pending[2]));
    assert_eq!(ws.reserve(&pool).await, None);
}

#[tokio::test]
async fn stop_is_pending_until_confirmed_and_reordered_starts_cannot_restore_authority() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let run = team.worker_run;
    let (a, b) = tokio::join!(ws.stop(&pool, run), ws.stop(&pool, run));
    let receipt = a.unwrap();
    assert_eq!(b.unwrap(), receipt);
    assert_eq!(receipt.run_id, Some(run.to_string()));
    assert_eq!(receipt.issue_id, Some(team.issue.to_string()));
    assert_eq!(
        count(&pool, "SELECT count(*) FROM command WHERE kind = 'stop'").await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE action = 'run_stopping'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM run WHERE status = 'canceling' AND ended_at IS NULL"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        0
    );
    assert_eq!(
        read_issue(&pool, &team.worker, team.issue).await,
        Err(Unauthorized)
    );
    let secret = Sha256::digest(run.as_bytes()).into();
    assert!(
        mark_running(&pool, ws.workspace_id, ws.daemon_id, run, secret)
            .await
            .is_err()
    );
    assert_eq!(
        team.start(&pool, &ws, Uuid::new_v4(), Some(team.issue))
            .await,
        Ok(run)
    );
    ws.finish(&pool, run, Canceled, "중지됨").await.unwrap();
    assert_eq!(ws.stop(&pool, run).await.unwrap(), receipt);
    assert_eq!(count(&pool, "SELECT count(*) FROM run WHERE status = 'canceled' AND ended_at IS NOT NULL AND credential_hash IS NULL").await, 1);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        2
    );
    let queued = team.delegate(&pool, team.issue).await.unwrap();
    let mut lead = execute(
        Scope::agent(
            &pool,
            &team.coordinator,
            Uuid::new_v4(),
            &Tool::StopRun {
                target_run_id: queued,
            },
        )
        .await
        .unwrap(),
    );
    let receipt = lead.stop_run(queued).await.unwrap();
    lead.commit(receipt).await.unwrap();
    assert_eq!(ws.reserve(&pool).await, None);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM command WHERE kind = 'stop'").await,
        2
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        2
    );
    ws.finish(&pool, queued, Canceled, "").await.unwrap();
}

#[tokio::test]
async fn unknown_ownership_stays_reserved_and_only_a_human_can_retry_interruption() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let old = team.worker_run;
    let start = || team.start(&pool, &ws, Uuid::new_v4(), Some(team.issue));
    for _ in 0..2 {
        assert_eq!(ws.finish(&pool, old, Unknown, "").await, Ok(None));
    }
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE action = 'run_unknown'"
        )
        .await,
        1
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM run WHERE status = 'unknown' AND credential_hash IS NULL AND ended_at IS NULL").await, 1);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        0
    );
    assert_eq!(
        read_issue(&pool, &team.worker, team.issue).await,
        Err(Unauthorized)
    );
    assert_eq!(
        mark_running(&pool, ws.workspace_id, ws.daemon_id, old, [7; 32]).await,
        Err(RunUnknown)
    );
    assert_eq!(start().await, Err(RunUnknown));
    assert_eq!(team.delegate(&pool, team.issue).await, Err(RunUnknown));
    assert_eq!(ws.stop(&pool, old).await, Err(RunUnknown));
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 0);
    let (other, _) = team.assigned(&pool, &ws, 2).await;
    let queued = team.delegate(&pool, other).await.unwrap();
    sqlx::query("UPDATE department SET run_limit = 1")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ws.reserve(&pool).await, None);

    // Now the same daemon has proof of termination. It can release the
    // slot, but neither a replay nor a coordinator can renew the attempt.
    ws.finish(&pool, old, Interrupted, "interrupted")
        .await
        .unwrap();
    assert_eq!(
        ws.finish(&pool, old, Interrupted, "interrupted").await,
        Ok(None)
    );
    assert_eq!(team.delegate(&pool, team.issue).await, Err(Forbidden));
    assert_eq!(ws.reserve(&pool).await, Some(queued));
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 1);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        2
    );
    let new = start().await.unwrap();
    assert_ne!(new, old);
    let row = sqlx::query(
        "SELECT actor_id, session_id, worktree_id FROM run WHERE id = ? AND status = 'queued'",
    )
    .bind(new.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.get::<String, _>("actor_id"), team.worker_id.to_string());
    assert_eq!(row.get::<String, _>("session_id"), team.session.to_string());
    assert_eq!(row.get::<String, _>("worktree_id"), team.tree.to_string());
    assert_eq!(ws.reserve(&pool).await, None);
}

#[tokio::test]
async fn settings_cannot_hide_an_active_attempt_or_rebind_an_existing_worktree() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let workspace = ws.workspace_id;
    let daemon = team.switch_machine(&pool, &ws).await;
    let start = |issue| team.start(&pool, &ws, Uuid::new_v4(), issue);
    assert_eq!(start(Some(team.issue)).await, Ok(team.worker_run));
    assert_eq!(start(None).await, Ok(team.coordinator_run));
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 0);

    let (new_issue, _) = team.assigned(&pool, &ws, 2).await;
    let new_issue_run = team.delegate(&pool, new_issue).await.unwrap();
    // The first daemon's worker still occupies the department's only slot.
    assert_eq!(reserve_start(&pool, workspace, daemon).await, Ok(None));
    ws.finish(&pool, team.coordinator_run, Succeeded, "ok")
        .await
        .unwrap();
    let new_home_run = start(None).await.unwrap();
    assert_eq!(
        reserve_start(&pool, workspace, daemon)
            .await
            .unwrap()
            .unwrap()
            .run_id,
        new_home_run
    );
    ws.finish(&pool, team.worker_run, Succeeded, "ok")
        .await
        .unwrap();
    assert_eq!(
        reserve_start(&pool, workspace, daemon)
            .await
            .unwrap()
            .unwrap()
            .run_id,
        new_issue_run
    );
    let continued = start(Some(team.issue)).await.unwrap();
    let row = sqlx::query(
        "SELECT r.repository_id, r.daemon_id, r.worktree_id, r.session_id, s.runtime, r.actor_id
         FROM run r JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         WHERE r.id = ?",
    ).bind(continued.to_string()).fetch_one(&pool).await.unwrap();
    assert_eq!(
        row.get::<String, _>("repository_id"),
        ws.repository_id.to_string()
    );
    assert_eq!(row.get::<String, _>("daemon_id"), ws.daemon_id.to_string());
    assert_eq!(row.get::<String, _>("worktree_id"), team.tree.to_string());
    assert_eq!(row.get::<String, _>("actor_id"), team.worker_id.to_string());
    assert_ne!(row.get::<String, _>("session_id"), team.session.to_string());
    assert_eq!(row.get::<String, _>("runtime"), "codex");
    assert_eq!(ws.reserve(&pool).await, None);
    sqlx::query("UPDATE department SET run_limit = 2")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ws.reserve(&pool).await, Some(continued));
}

#[tokio::test]
async fn start_and_completion_roll_back_all_effects_on_failure() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (issue, _) = team.assigned(&pool, &ws, 2).await;
    let key = Uuid::new_v4();
    let start = || team.start(&pool, &ws, key, Some(issue));
    sqlx::query(
        "CREATE TRIGGER reject_start BEFORE INSERT ON command
                 BEGIN SELECT RAISE(ABORT, 'reject_start'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(start().await, Err(Internal));
    sqlx::query("DROP TRIGGER reject_start")
        .execute(&pool)
        .await
        .unwrap();
    let action = HumanAction::StartIssue {
        issue_id: issue,
        fresh: false,
    };
    let mut scope = execute(
        Scope::human(&pool, ws.identity, ws.workspace_id, key, &action)
            .await
            .unwrap(),
    );
    scope
        .queue_run(&team.id.to_string(), Some(&issue.to_string()), None)
        .await
        .unwrap();
    drop(scope);
    for table in [
        "worktree",
        "runtime_session",
        "run",
        "activity",
        "command",
        "action_receipt",
    ] {
        let expected = match table {
            "worktree" => 1,
            "runtime_session" | "run" => 2,
            _ => 0,
        };
        assert_eq!(
            count(&pool, &format!("SELECT count(*) FROM {table}")).await,
            expected,
            "{table}"
        );
    }
    let run = start().await.unwrap();
    assert_eq!(ws.reserve(&pool).await, Some(run));
    let secret = [99; 32];
    mark_running(&pool, ws.workspace_id, ws.daemon_id, run, secret)
        .await
        .unwrap();
    let credential = RunCredential::new(ws.workspace_id, ws.daemon_id, run, secret);
    sqlx::query(
        "CREATE TRIGGER reject_notice BEFORE INSERT ON message WHEN NEW.kind = 'notice'
                 BEGIN SELECT RAISE(ABORT, 'reject_notice'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(ws.finish(&pool, run, Succeeded, "ok").await, Err(Internal));
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE action = 'run_finished'"
        )
        .await,
        0
    );
    read_issue(&pool, &credential, issue).await.unwrap();
    sqlx::query("DROP TRIGGER reject_notice")
        .execute(&pool)
        .await
        .unwrap();
    ws.finish(&pool, run, Succeeded, "ok").await.unwrap();
    assert_eq!(
        read_issue(&pool, &credential, issue).await,
        Err(Unauthorized)
    );
}

#[tokio::test]
async fn only_a_literal_trailing_ellipsis_delimits_a_result_mention_even_on_replay() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let prefix = " ".repeat(16_377) + "@Tansy";
    for (seed, suffix, expected) in [(1, ".domain", false), (2, "…", true)] {
        let team = Team::create(&pool, &ws, seed).await;
        let body = format!("{prefix}{suffix}");
        let finish = || ws.finish(&pool, team.worker_run, Succeeded, &body);
        let id = finish().await.unwrap().unwrap();
        assert_eq!(finish().await, Ok(None));
        let stored: String = sqlx::query_scalar(
            "SELECT body FROM message WHERE workspace_id = ? AND id = ? AND kind = 'result'",
        )
        .bind(ws.workspace_id.to_string())
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(stored, format!("{prefix}…"));
        let mentions: Vec<(i64, i64, String)> = sqlx::query_as(
            "SELECT start, end, actor_id FROM message_mention WHERE workspace_id = ? AND message_id = ?",
        )
        .bind(ws.workspace_id.to_string())
        .bind(&id)
        .fetch_all(&pool)
        .await
        .unwrap();
        if expected {
            assert_eq!(mentions, [(16_377, 16_383, team.worker_id.to_string())]);
        } else {
            assert!(mentions.is_empty(), "{mentions:?}");
        }
    }
}

#[tokio::test]
async fn long_or_malformed_runtime_text_cannot_prevent_termination_or_replay() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let reason = "종료".repeat(9_000);
    let body = format!("\t\0\n{}", "🦉".repeat(20_000));
    for new in [true, false] {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let result = finish_run(
            &mut tx,
            ws.workspace_id,
            ws.daemon_id,
            team.worker_run,
            Failed,
            Some(&reason),
            &body,
        )
        .await
        .unwrap();
        assert_eq!(result.is_some(), new);
        tx.commit().await.unwrap();
        assert_eq!(
            read_issue(&pool, &team.worker, team.issue).await,
            Err(Unauthorized)
        );
    }
    let (reason, body): (String, String) = sqlx::query_as(
        "SELECT r.native_stop_reason, m.body FROM run r
         JOIN message m ON m.workspace_id = r.workspace_id AND m.run_id = r.id
         WHERE r.id = ? AND r.status = 'failed' AND r.credential_hash IS NULL AND m.kind = 'result'",
    ).bind(team.worker_run.to_string()).fetch_one(&pool).await.unwrap();
    assert_eq!(reason, format!("{}종…", "종료".repeat(8191)));
    assert_eq!(body, format!("\t�\n{}…", "🦉".repeat(16_380)));
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM message WHERE kind <> 'comment'"
        )
        .await,
        2
    );
}

#[tokio::test]
async fn run_helpers_recheck_role_department_origin_and_workspace() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let neighbor = Team::create(&pool, &ws, 2).await;
    let foreign = Team::create(&pool, &other, 1).await;
    let (issue, _) = team.assigned(&pool, &ws, 2).await;
    let department = team.id.to_string();
    let target = issue.to_string();
    let mut lead = execute(
        Scope::agent(
            &pool,
            &team.coordinator,
            Uuid::new_v4(),
            &Tool::StartIssue { issue_id: issue },
        )
        .await
        .unwrap(),
    );
    for denied in [&neighbor, &foreign] {
        let denied_department = denied.id.to_string();
        let denied_issue = denied.issue.to_string();
        assert_eq!(
            lead.active_run(&denied_department, Some(&denied_issue))
                .await,
            Err(NotFound)
        );
        assert_eq!(
            lead.queue_run(&denied_department, Some(&denied_issue), None)
                .await,
            Err(NotFound)
        );
        assert_eq!(
            lead.queue_run(&department, Some(&target), Some(&denied.origin.to_string()))
                .await,
            Err(NotFound)
        );
        assert_eq!(lead.stop_run(denied.worker_run).await, Err(NotFound));
    }
    assert_eq!(
        lead.queue_run(&department, None, None).await,
        Err(Forbidden)
    );
    drop(lead);
    let mut worker = execute(
        Scope::agent(
            &pool,
            &team.worker,
            Uuid::new_v4(),
            &Tool::Comment {
                issue_id: team.issue,
                body: "ok".into(),
            },
        )
        .await
        .unwrap(),
    );
    assert_eq!(
        worker.active_run(&department, Some(&target)).await,
        Err(NotFound)
    );
    assert_eq!(
        worker
            .queue_run(&department, Some(&team.issue.to_string()), None)
            .await,
        Err(Forbidden)
    );
    assert_eq!(worker.stop_run(team.worker_run).await, Err(Forbidden));
    drop(worker);
    let action = HumanAction::StartIssue {
        issue_id: issue,
        fresh: false,
    };
    let mut owner = execute(
        Scope::human(&pool, ws.identity, ws.workspace_id, Uuid::new_v4(), &action)
            .await
            .unwrap(),
    );
    assert_eq!(
        owner
            .queue_run(
                &foreign.id.to_string(),
                Some(&foreign.issue.to_string()),
                None
            )
            .await,
        Err(NotFound)
    );
    assert_eq!(owner.stop_run(foreign.worker_run).await, Err(NotFound));
    drop(owner);
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 0);
}

#[tokio::test]
async fn only_stops_before_admission_leave_the_issue_slot_free_on_a_new_machine() {
    for prior in [Queued, Starting, Running, WaitingApproval] {
        let (_dir, pool) = database().await;
        let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
        let team = Team::create(&pool, &ws, 1).await;
        ws.finish(&pool, team.worker_run, Succeeded, "ok")
            .await
            .unwrap();
        let original = team.delegate(&pool, team.issue).await.unwrap();
        if prior != Queued {
            assert_eq!(ws.reserve(&pool).await, Some(original));
        }
        if matches!(prior, Running | WaitingApproval) {
            mark_running(&pool, ws.workspace_id, ws.daemon_id, original, [12; 32])
                .await
                .unwrap();
        }
        if prior == WaitingApproval {
            sqlx::query("UPDATE run SET status = 'waiting_approval' WHERE id = ?")
                .bind(original.to_string())
                .execute(&pool)
                .await
                .unwrap();
        }
        ws.stop(&pool, original).await.unwrap();
        let new_daemon = team.switch_machine(&pool, &ws).await;
        let (issue, _) = team.assigned(&pool, &ws, 2).await;
        let next = team.delegate(&pool, issue).await.unwrap();
        let reserve_next = || reserve_start(&pool, ws.workspace_id, new_daemon);
        if prior == Queued {
            assert_eq!(reserve_next().await.unwrap().unwrap().run_id, next);
        } else {
            assert_eq!(reserve_next().await, Ok(None), "{prior:?}");
        }
        // Stopping retains the same issue's lock and stop command in every case.
        assert_eq!(team.delegate(&pool, team.issue).await, Ok(original));
        assert_eq!(ws.reserve(&pool).await, None);
        let admitted: bool = sqlx::query_scalar(
            "SELECT r.started_at IS NOT NULL FROM run r JOIN command c
               ON c.workspace_id = r.workspace_id AND c.run_id = r.id AND c.kind = 'stop'
             WHERE r.id = ? AND r.status = 'canceling' AND r.ended_at IS NULL AND c.daemon_id = ?",
        )
        .bind(original.to_string())
        .bind(ws.daemon_id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(admitted, prior != Queued);
        ws.finish(&pool, original, Canceled, "stopped")
            .await
            .unwrap();
        if prior != Queued {
            assert_eq!(reserve_next().await.unwrap().unwrap().run_id, next);
        }
        assert_eq!(reserve_next().await, Ok(None));
    }
}

#[tokio::test]
async fn duplicate_start_ack_during_approval_preserves_wait_and_admission_time() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (issue, _) = team.assigned(&pool, &ws, 2).await;
    let run = team.delegate(&pool, issue).await.unwrap();
    assert_eq!(ws.reserve(&pool).await, Some(run));
    // Distinguish admission and acknowledgement even on the same millisecond.
    sqlx::query("UPDATE run SET started_at = 7 WHERE id = ? AND status = 'starting'")
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let mark = |secret| mark_running(&pool, ws.workspace_id, ws.daemon_id, run, secret);
    let secret = [31; 32];
    mark(secret).await.unwrap();
    sqlx::query("UPDATE run SET status = 'waiting_approval' WHERE id = ?")
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(mark(secret).await, Ok(()));
    assert_eq!(mark([32; 32]).await, Err(Unauthorized));
    let credential = RunCredential::new(ws.workspace_id, ws.daemon_id, run, secret);
    assert_eq!(
        read_issue(&pool, &credential, issue).await,
        Err(Unauthorized)
    );
    let (status, started, hash): (RunStatus, i64, Vec<u8>) =
        sqlx::query_as("SELECT status, started_at, credential_hash FROM run WHERE id = ?")
            .bind(run.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, WaitingApproval);
    assert_eq!(started, 7);
    assert_eq!(hash, Sha256::digest(secret).as_slice());
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE action = 'run_started'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn a_stop_before_admission_can_only_be_confirmed_as_canceled() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (issue, _) = team.assigned(&pool, &ws, 2).await;
    let start = || team.start(&pool, &ws, Uuid::new_v4(), Some(issue));
    let run = start().await.unwrap();
    ws.stop(&pool, run).await.unwrap();

    // Check for writes on the caller's connection before rollback, including
    // any partial change to the run, its activity or either conversation.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    let changes: i64 = sqlx::query_scalar("SELECT total_changes()")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    for claim in [Succeeded, Failed, Interrupted, Unknown] {
        let outcome = finish_run(
            &mut tx,
            ws.workspace_id,
            ws.daemon_id,
            run,
            claim,
            Some("native"),
            "not dispatched",
        )
        .await;
        assert_eq!(outcome, Err(InvalidInput), "{claim:?}");
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT total_changes()")
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        changes
    );
    tx.rollback().await.unwrap();
    assert_eq!(start().await, Ok(run));
    assert!(
        ws.finish(&pool, run, Canceled, "stopped")
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(ws.finish(&pool, run, Canceled, "stopped").await, Ok(None));

    // A dispatched start may race a stop. Its actual outcome still wins.
    for claim in [Succeeded, Failed, Interrupted, Unknown] {
        let admitted = start().await.unwrap();
        assert_eq!(ws.reserve(&pool).await, Some(admitted));
        ws.stop(&pool, admitted).await.unwrap();
        let first = ws.finish(&pool, admitted, claim, "reported").await.unwrap();
        assert_eq!(first.is_some(), claim != Unknown);
        assert_eq!(
            ws.finish(&pool, admitted, claim, "reported").await,
            Ok(None)
        );
    }
}
