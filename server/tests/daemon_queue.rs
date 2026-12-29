pub mod support;

use akaito_protocol::{
    Checkout, InputMode, Job, LocalCursor, Outcome, PAGE_SIZE, RemoteCursor, Role, RunStatus,
    RuntimeEvent, Secret, Server, Start,
};
use akaito_server::{
    daemon::{
        Connection,
        events::{event, response_ack},
        queue::{input_ack, lost, poll, start_ack, stop_ack, sync},
    },
    product::{
        ErrorCode::{self, Internal, InvalidInput, NotFound, Unauthorized},
        HumanAction, Receipt,
        departments::{DepartmentSettings, Runtime},
        dispatch::{ToolReply, agent, human},
        scope::RunCredential,
    },
};
use pyratite::IdentityId;
use sqlx::SqlitePool;
use support::{TestWorkspace, database};
use uuid::Uuid;

async fn connect(pool: &SqlitePool, workspace_id: Uuid, daemon_id: Uuid) -> Connection {
    let connection_id = Uuid::new_v4();
    let updated = sqlx::query(
        "UPDATE daemon SET paired_at = 1, credential_hash = randomblob(32), connection_id = ?
         WHERE workspace_id = ? AND id = ?",
    )
    .bind(connection_id.to_string())
    .bind(workspace_id.to_string())
    .bind(daemon_id.to_string())
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(updated.rows_affected(), 1);
    Connection {
        workspace_id,
        daemon_id,
        connection_id,
    }
}

struct Machine {
    pool: SqlitePool,
    ws: TestWorkspace,
    link: Connection,
    department: Uuid,
}

impl Machine {
    async fn create(pool: &SqlitePool) -> Self {
        let ws = TestWorkspace::create(pool, IdentityId::new()).await;
        let link = connect(pool, ws.workspace_id, ws.daemon_id).await;
        let mut machine = Self {
            pool: pool.clone(),
            ws,
            link,
            department: Uuid::nil(),
        };
        let settings = machine.settings();
        let created = machine
            .act(HumanAction::CreateDepartment { settings })
            .await;
        machine.department = created.department_id.parse().unwrap();
        machine
    }

    fn settings(&self) -> DepartmentSettings {
        DepartmentSettings {
            name: "개발".into(),
            coordinator: None,
            coordinator_name: Some("Lead".into()),
            repository_id: self.ws.repository_id,
            runtime: Runtime::Fake,
            run_limit: 1.try_into().unwrap(),
        }
    }

    async fn act(&self, action: HumanAction) -> Receipt {
        human(
            &self.pool,
            self.ws.identity,
            self.ws.workspace_id,
            Uuid::new_v4(),
            action,
        )
        .await
        .unwrap()
    }

    async fn chat(&self, body: &str) -> (Uuid, Uuid) {
        let receipt = self
            .act(HumanAction::Chat {
                department_id: self.department,
                body: body.into(),
            })
            .await;
        (id(receipt.run_id), id(receipt.message_id))
    }

    async fn issue(&self) -> Uuid {
        id(self
            .act(HumanAction::CreateIssue {
                department_id: self.department,
                title: "Fix tests".into(),
                body: "한글 설명".into(),
                origin_message_id: None,
            })
            .await
            .issue_id)
    }

    async fn start(&self, issue_id: Uuid) -> Uuid {
        id(self
            .act(HumanAction::StartIssue {
                issue_id,
                fresh: false,
            })
            .await
            .run_id)
    }

    async fn stop(&self, target_run_id: Uuid) {
        self.act(HumanAction::StopRun { target_run_id }).await;
    }

    async fn job(&self, can_start: bool, can_steer: &[Uuid]) -> Job {
        let reply = poll(&self.pool, self.link, can_start, can_steer)
            .await
            .unwrap();
        let Server::Work { job } = Server::decode(&reply.encode().unwrap()).unwrap() else {
            panic!("expected work")
        };
        job
    }

    // For the single-connection performance fixtures only. Limit SQLite
    // instructions per statement independently of the machine's wall clock.
    async fn bounded_job(&self, can_start: bool, can_steer: &[Uuid]) -> Job {
        self.pool
            .acquire()
            .await
            .unwrap()
            .lock_handle()
            .await
            .unwrap()
            .set_progress_handler(10_000, || false);
        let job = self.job(can_start, can_steer).await;
        self.pool
            .acquire()
            .await
            .unwrap()
            .lock_handle()
            .await
            .unwrap()
            .remove_progress_handler();
        job
    }

    async fn next(&self) -> Start {
        let Job::Start(start) = self.job(true, &[]).await else {
            panic!("expected start")
        };
        *start
    }

    async fn ack(&self, job: &Start, secret: u8) -> Result<bool, ErrorCode> {
        let reply = start_ack(
            &self.pool,
            self.link,
            job.command_id,
            job.run_id,
            &Secret([secret; 32]),
        )
        .await?;
        let Server::Launch { run_id, launch } = reply else {
            panic!("expected launch")
        };
        assert_eq!(run_id, job.run_id);
        Ok(launch)
    }

    async fn send(&self, run: Uuid, seq: i64, value: RuntimeEvent) -> bool {
        let Server::EventAck {
            run_id,
            cursor,
            turn_continues,
        } = event(&self.pool, self.link, run, seq, &value)
            .await
            .unwrap()
        else {
            panic!("expected event receipt")
        };
        assert_eq!((run_id, cursor), (run, seq));
        turn_continues
    }

    async fn synced(
        &self,
        local: &[LocalCursor],
        after: Option<Uuid>,
    ) -> (Vec<RemoteCursor>, Option<Uuid>) {
        let reply = sync(&self.pool, self.link, local, after).await.unwrap();
        let Server::Synced { runs, next } = Server::decode(&reply.encode().unwrap()).unwrap()
        else {
            panic!("expected cursors")
        };
        (runs, next)
    }

    async fn status(&self, run: Uuid) -> RunStatus {
        let (runs, _) = self.synced(&[cursor(run)], None).await;
        runs.iter().find(|item| item.run_id == run).unwrap().status
    }
}

fn cursor(run_id: Uuid) -> LocalCursor {
    LocalCursor {
        run_id,
        through: 0,
        acked: 0,
        active: true,
    }
}

fn id(value: Option<String>) -> Uuid {
    value.unwrap().parse().unwrap()
}

fn turn(start: &Start, can_steer: bool) -> RuntimeEvent {
    RuntimeEvent::TurnStarted {
        native_ref: Some("/private/native".into()),
        history_lost: false,
        can_steer,
        checkout: start.issue.as_ref().map(|issue| Checkout {
            base_revision: "a".repeat(40),
            branch: format!("akaito/{}", issue.worktree_id),
        }),
    }
}

fn finish(outcome: Outcome) -> RuntimeEvent {
    RuntimeEvent::TurnFinished {
        outcome,
        native_stop_reason: Some("/private/reason".into()),
        result: "작업 결과".into(),
    }
}

#[tokio::test]
async fn retries_preserve_the_start_and_launch_only_once_with_one_secret() {
    let (_dir, pool) = database().await;
    let mut machine = Machine::create(&pool).await;
    let (run, origin) = machine.chat("  살펴봐 주세요\n").await;
    machine.chat("new input").await;
    assert!(matches!(machine.job(false, &[]).await, Job::Idle {}));
    assert_eq!(machine.status(run).await, RunStatus::Queued);
    let (a, b) = tokio::join!(machine.next(), machine.next());
    assert!(a == b);
    assert_eq!(a.run_id, run);
    assert_eq!(a.role, Role::Coordinator);
    assert_eq!(a.department_name, "개발");
    assert_eq!(a.actor_name, "Lead");
    assert_eq!(a.origin_message_id, Some(origin));
    assert_eq!(a.prompt, "  살펴봐 주세요\n");
    assert!(a.issue.is_none() && a.recent.is_empty() && a.last_result.is_none());

    let mut settings = machine.settings();
    settings.name = "new".into();
    settings.coordinator_name = None;
    settings.runtime = Runtime::Codex;
    machine
        .act(HumanAction::UpdateDepartment {
            department_id: machine.department,
            settings,
        })
        .await;
    machine.link = connect(&pool, machine.ws.workspace_id, machine.ws.daemon_id).await;
    lost(&pool, machine.link, run).await.unwrap();
    assert!(matches!(machine.job(false, &[]).await, Job::Idle {}));
    assert!(machine.next().await == a);
    let (one, two) = tokio::join!(machine.ack(&a, 7), machine.ack(&a, 8));
    let secret = match (one, two) {
        (Ok(true), Err(Unauthorized)) => 7,
        (Err(Unauthorized), Ok(true)) => 8,
        _ => panic!("expected exactly one accepted secret"),
    };
    assert_eq!(machine.ack(&a, secret).await, Ok(true));
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
    let saved: (String, bool, i64) = sqlx::query_as(
        "SELECT c.payload, c.acked_at IS NOT NULL,
                (SELECT count(*) FROM activity WHERE action = 'run_started' AND run_id = c.run_id)
         FROM command c WHERE c.id = ?",
    )
    .bind(a.command_id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(saved, (serde_json::to_string(&a).unwrap(), true, 1));
    machine.stop(run).await;
    assert_eq!(machine.ack(&a, secret).await, Ok(false));
    machine.send(run, 1, finish(Outcome::Canceled)).await;
    assert_eq!(machine.ack(&a, secret).await, Ok(false));
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
    assert_eq!(machine.status(run).await, RunStatus::Canceled);
    let restored: bool =
        sqlx::query_scalar("SELECT credential_hash IS NOT NULL FROM run WHERE id = ?")
            .bind(run.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!restored);
}

#[tokio::test]
async fn failed_launch_receipt_rolls_back_both_the_secret_and_start_activity() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let (run, _) = machine.chat("go").await;
    let start = machine.next().await;
    sqlx::query(
        "CREATE TRIGGER fail_ack BEFORE UPDATE OF acked_at ON command
         BEGIN SELECT RAISE(ABORT, 'simulated'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(machine.ack(&start, 10).await, Err(Internal));
    assert_eq!(machine.status(run).await, RunStatus::Starting);
    let saved: (bool, i64) = sqlx::query_as(
        "SELECT credential_hash IS NULL,
                (SELECT count(*) FROM activity WHERE action = 'run_started')
         FROM run WHERE id = ?",
    )
    .bind(run.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(saved, (true, 0));
    assert!(machine.next().await == start);
}

fn pending(approval_id: Uuid, expires_at: i64) -> RuntimeEvent {
    RuntimeEvent::RequestPending {
        approval_id,
        native_id: format!("private-{approval_id}"),
        kind: "write".into(),
        summary: "승인".into(),
        expires_at,
    }
}

#[path = "daemon_queue/recovery.rs"]
mod recovery;

#[tokio::test]
async fn idle_poll_work_is_bounded_even_with_thousands_of_completed_runs() {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!().run(&pool).await.unwrap();
    let machine = Machine::create(&pool).await;
    let (run, _) = machine.chat("first").await;
    let start = machine.next().await;
    assert_eq!(machine.ack(&start, 9).await, Ok(true));
    machine.send(run, 1, finish(Outcome::Failed)).await;
    sqlx::raw_sql(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < 3000)
         INSERT INTO run (workspace_id, id, department_id, actor_id, session_id, daemon_id, repository_id,
                          initiated_by, status, created_at, started_at, ended_at)
         SELECT workspace_id, 'finished-'||x, department_id, actor_id, session_id, daemon_id,
                repository_id, initiated_by, CASE WHEN x % 3 = 0 THEN 'canceled' ELSE 'succeeded' END,
                x, x, x FROM run, n;
         INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at, payload, acked_at)
         SELECT workspace_id, id, id, daemon_id, 'start', 1, '{}', 1 FROM run WHERE status = 'succeeded';
         INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at)
         SELECT workspace_id, id, id, daemon_id, 'start', 1 FROM run WHERE status = 'canceled';
         INSERT INTO command (workspace_id, id, run_id, daemon_id, kind, created_at, acked_at)
         SELECT workspace_id, 'stop-'||id, id, daemon_id, 'stop', 1, 1 FROM run WHERE status = 'canceled';
         INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary,
                               created_at, expires_at, decision, decided_at, responded_at, allowed)
         SELECT workspace_id, id, id, id, 'write', 'test', 1, 2, 'expired', 2, 2, 0
         FROM run WHERE status = 'succeeded';
         INSERT INTO approval (workspace_id, id, run_id, native_id, kind, summary,
                               created_at, expires_at, decision, decided_at)
         SELECT workspace_id, 'closed-'||id, id, 'closed', 'write', 'test', 1, 2, 'expired', 2
         FROM run WHERE status = 'failed' OR status = 'succeeded';
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body,
                              delivery, delivery_run_id, created_at)
         SELECT r.workspace_id, r.id, s.conversation_id, r.initiated_by, r.initiated_by,
                'old', CASE WHEN r.status = 'canceled' THEN 'queued' ELSE 'delivered' END,
                r.id, 1 FROM run r JOIN runtime_session s ON s.id = r.session_id;",
    ).execute(&pool).await.unwrap();
    for analyzed in [false, true] {
        if analyzed {
            sqlx::query("ANALYZE").execute(&pool).await.unwrap();
        }
        assert!(matches!(machine.bounded_job(true, &[]).await, Job::Idle {}));
    }
}

#[path = "daemon_queue/input.rs"]
mod input;

#[path = "daemon_queue/context.rs"]
mod context;

#[path = "daemon_queue/priority.rs"]
mod priority;

#[path = "daemon_queue/notices.rs"]
mod notices;

#[path = "daemon_queue/calls.rs"]
mod calls;
