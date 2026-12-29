use super::*;
use akaito_server::product::{
    issues::{IssueStatus, MessageStream},
    runs,
};

impl Machine {
    async fn asking_worker(&self, issue: Uuid) -> Start {
        let run = self.start(issue).await;
        let worker = self.next().await;
        assert_eq!(worker.run_id, run);
        assert_eq!(self.ack(&worker, 2).await, Ok(true));
        self.send(run, 1, turn(&worker, true)).await;
        worker
    }

    async fn delivered_question(&self, issue: Uuid) -> (Start, Uuid, Uuid) {
        let worker = self.asking_worker(issue).await;
        let q = self
            .ask(worker.run_id, Uuid::new_v4(), "where?")
            .await
            .unwrap();
        let lead = self.next().await;
        assert_eq!(self.ack(&lead, 1).await, Ok(true));
        self.send(lead.run_id, 1, turn(&lead, true)).await;
        let question = id(q.message_id);
        assert!(self.question_open(question).await);
        (worker, lead.run_id, question)
    }

    async fn question_open(&self, message: Uuid) -> bool {
        sqlx::query_scalar("SELECT open_question FROM agent_call WHERE message_id = ?")
            .bind(message.to_string())
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn review_count(&self, issue: Uuid) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM activity
             WHERE issue_id = ? AND action = 'status_changed' AND after = 'in_review'",
        )
        .bind(issue.to_string())
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn ask(&self, worker: Uuid, key: Uuid, body: &str) -> Result<Receipt, ErrorCode> {
        let credential = RunCredential::on_link(self.link, worker, [2; 32]);
        let tool = json!({"tool":"ask_coordinator","body":body});
        let ToolReply::Receipt(receipt) =
            agent(&self.pool, &credential, key, tool.to_string().as_bytes()).await?
        else {
            panic!("expected a receipt")
        };
        Ok(receipt)
    }
}

#[tokio::test]
async fn idle_question_replays_one_home_start_and_an_answer_starts_the_worker() {
    let (dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    let issue = m.issue().await;
    let worker = m.asking_worker(issue).await;
    let run = worker.run_id;
    let key = Uuid::new_v4();
    let (a, b) = tokio::join!(
        m.ask(run, key, "@Lead 어디에?"),
        m.ask(run, key, "@Lead 어디에?")
    );
    assert_eq!(a, b);
    let receipt = a.unwrap();
    assert_eq!(receipt.delivery, Some(Delivery::Prompt));
    assert_eq!(receipt.issue_id, Some(issue.to_string()));
    assert_eq!(
        m.ask(run, key, "other").await,
        Err(ErrorCode::IdempotencyConflict)
    );
    let home = id(receipt.run_id.clone());
    let question = id(receipt.message_id.clone());
    let lead = m.next().await;
    assert_eq!(lead.role, Role::Coordinator);
    assert_eq!(lead.run_id, home);
    assert_eq!(lead.origin_message_id, Some(question));
    assert_eq!(
        lead.prompt,
        format!(
            "{} (worker)\nissue_id: {issue}\n@Lead 어디에?",
            worker.actor_name
        )
    );
    assert!(lead.issue.is_none() && lead.recent.is_empty());
    let saved: Vec<String> = sqlx::query_scalar(
        "SELECT json_array(m.body,m.stream,m.delivery,m.delivery_run_id,m.run_id,m.initiated_by,
                           c.caller_run_id,c.target_actor_id,r.initiated_by,r.parent_run_id)
         FROM agent_call c JOIN message m ON m.id=c.message_id JOIN run r ON r.id=c.target_run_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let human = m.ws.actor_id;
    assert_eq!(
        saved,
        [json!([
            "@Lead 어디에?",
            "log",
            "none",
            null,
            run,
            human,
            run,
            lead.actor_id,
            human,
            null
        ])
        .to_string()]
    );
    pool.close().await;
    m.pool = akaito_server::open_database(dir.path().join("app.db"))
        .await
        .unwrap();
    m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
    assert!(m.next().await == lead);
    assert_eq!(m.ask(run, key, "@Lead 어디에?").await, Ok(receipt));
    assert!(!m.send(run, 2, finish(Outcome::Succeeded)).await);
    assert_eq!(m.ask(run, key, "@Lead 어디에?").await, Err(Unauthorized));
    for _ in 0..2 {
        assert_eq!(m.ack(&lead, 1).await, Ok(true));
        assert_eq!(
            input_ack(&m.pool, m.link, home, question).await,
            Err(NotFound)
        );
        assert_eq!(m.call_state(question).await, "pending");
    }
    for _ in 0..2 {
        m.send(home, 1, turn(&lead, false)).await;
        assert_eq!(m.call_state(question).await, "delivered");
    }
    let detail = Scope::owner_read(&m.pool, m.ws.identity, m.ws.workspace_id)
        .await
        .unwrap()
        .issue_detail(
            issue,
            serde_json::from_value(json!({"stream":"log"})).unwrap(),
        )
        .await
        .unwrap();
    let question_view = &detail.thread.messages.items[0];
    assert_eq!(question_view.id, question.to_string());
    assert_eq!(question_view.addressed_to.len(), 1);
    let recipient = &question_view.addressed_to[0];
    assert_eq!(recipient.state, CallState::Delivered);
    assert_eq!(
        recipient.actor.as_ref().unwrap().id,
        lead.actor_id.to_string()
    );
    let other = m.issue().await;
    m.call(home, Uuid::new_v4(), other, "inspect")
        .await
        .unwrap();
    let forward = m.next().await;
    assert_eq!(forward.issue.as_ref().unwrap().id, other);
    assert!(forward.recent.is_empty());
    assert_eq!(m.ack(&forward, 3).await, Ok(true));
    m.send(forward.run_id, 1, turn(&forward, false)).await;
    m.send(forward.run_id, 2, finish(Outcome::Succeeded)).await;
    let reply = m.call(home, Uuid::new_v4(), issue, "src").await.unwrap();
    assert_eq!(reply.delivery, Some(Delivery::Prompt));
    let resumed = m.next().await;
    assert_eq!(resumed.actor_id, worker.actor_id);
    assert_eq!(resumed.prompt, "Lead (coordinator)\nsrc");
    assert_ne!(resumed.run_id, run);
    let calls = m.room_calls().await;
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|c| c.exchange_id == home.to_string()));
    assert_eq!(
        calls[2].target.as_ref().unwrap().id,
        lead.actor_id.to_string()
    );
    assert_eq!(calls[2].sender.id, worker.actor_id.to_string());
    assert_eq!(calls[2].issue.id, issue.to_string());
    assert_eq!(calls[2].mentions.len(), 1);
    assert_eq!(calls[1].issue.id, other.to_string());
    assert!(!m.send(home, 2, finish(Outcome::Succeeded)).await);
    assert!(matches!(m.job(false, &[home]).await, Job::Idle {}));
    assert_eq!(m.review_count(issue).await, 0);
}

#[tokio::test]
async fn running_home_question_survives_lost_ack_in_order_without_waking_again() {
    let (dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    let (home, _) = m.chat("private").await;
    let lead = m.next().await;
    assert_eq!(m.ack(&lead, 1).await, Ok(true));
    m.send(home, 1, turn(&lead, true)).await;
    let issue = m.issue().await;
    let worker = m.asking_worker(issue).await;
    assert!(worker.recent.is_empty());
    let run = worker.run_id;
    let key = Uuid::new_v4();
    let receipt = m.ask(run, key, "which?").await.unwrap();
    assert_eq!(receipt.delivery, Some(Delivery::Queued));
    assert_eq!(receipt.run_id, Some(home.to_string()));
    let q = id(receipt.message_id.clone());
    assert_eq!(input_ack(&pool, m.link, home, q).await, Err(NotFound));
    let (_, later) = m.chat("later").await;
    // The coordinator has not received the question yet. An unrelated
    // instruction to the same worker cannot answer it.
    m.call(home, Uuid::new_v4(), issue, "earlier")
        .await
        .unwrap();
    let offer = m.job(false, &[home]).await;
    assert!(
        matches!(&offer, Job::Input {run_id,message_id,mode:InputMode::Steer,body,..}
        if *run_id==home && *message_id==q && body.ends_with(&format!("issue_id: {issue}\nwhich?")))
    );
    assert_eq!(input_ack(&pool, m.link, run, q).await, Err(NotFound));
    pool.close().await;
    m.pool = akaito_server::open_database(dir.path().join("app.db"))
        .await
        .unwrap();
    m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
    assert!(m.job(false, &[home]).await == offer);
    assert!(m.send(home, 2, finish(Outcome::Succeeded)).await);
    let prompt = m.job(false, &[]).await;
    assert!(matches!(&prompt, Job::Input {message_id,mode:InputMode::Prompt,..} if *message_id==q));
    assert!(m.send(home, 2, finish(Outcome::Succeeded)).await);
    assert!(m.job(false, &[]).await == prompt);
    for _ in 0..2 {
        input_ack(&m.pool, m.link, home, q).await.unwrap();
        assert!(matches!(m.job(false, &[home]).await, Job::Idle {}));
    }
    m.send(home, 3, turn(&lead, true)).await;
    assert!(
        matches!(m.job(false, &[home]).await, Job::Input { message_id, .. } if message_id == later)
    );
    input_ack(&m.pool, m.link, home, later).await.unwrap();
    assert!(!m.send(home, 4, finish(Outcome::Succeeded)).await);
    assert_eq!(m.ask(run, key, "which?").await, Ok(receipt));
    assert!(matches!(m.job(true, &[]).await, Job::Idle {}));
    assert!(!m.question_open(q).await);
    assert_eq!(m.review_count(issue).await, 1);
    let next = m.coordinator().await;
    let Job::Input {
        message_id, body, ..
    } = m.job(false, &[run]).await
    else {
        panic!("expected earlier instruction");
    };
    assert!(body.ends_with("\nearlier"));
    input_ack(&m.pool, m.link, run, message_id).await.unwrap();
    let reply = m.call(next, Uuid::new_v4(), issue, "branch").await.unwrap();
    assert_eq!(reply.delivery, Some(Delivery::Queued));
    assert!(
        matches!(m.job(false, &[run]).await, Job::Input { mode: InputMode::Steer, message_id, .. }
        if message_id == id(reply.message_id))
    );
    let calls = m.room_calls().await;
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].exchange_id, next.to_string());
    assert!(calls[1..].iter().all(|c| c.exchange_id == home.to_string()));
}

#[tokio::test]
async fn offline_home_queues_once_on_its_own_machine() {
    let (_dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    let worker = m.asking_worker(m.issue().await).await;
    let w = m.ws.workspace_id;
    let machine = Uuid::new_v4();
    let repo = Uuid::new_v4();
    sqlx::raw_sql(&format!(
        "INSERT INTO daemon(workspace_id,id,name,paired_at,credential_hash)
         VALUES ('{w}','{machine}','Offline',1,randomblob(32));
         INSERT INTO repository(workspace_id,id,daemon_id,name)
         VALUES ('{w}','{repo}','{machine}','home');"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let mut settings = m.settings();
    settings.repository_id = repo;
    m.act(HumanAction::UpdateDepartment {
        department_id: m.department,
        settings,
    })
    .await;
    let q = m
        .ask(worker.run_id, Uuid::new_v4(), "offline")
        .await
        .unwrap();
    let home = id(q.run_id);
    assert_eq!(q.delivery, Some(Delivery::Prompt));
    assert!(matches!(m.job(true, &[]).await, Job::Idle {}));
    assert_eq!(m.call_state(id(q.message_id)).await, "pending");
    m.link = connect(&pool, w, machine).await;
    let lead = m.next().await;
    assert_eq!(lead.run_id, home);
    assert_eq!(lead.repository_id, repo);
    assert!(lead.prompt.ends_with("\noffline"));
    assert_eq!(m.ack(&lead, 1).await, Ok(true));
    m.send(home, 1, turn(&lead, false)).await;
    assert!(!m.send(home, 2, finish(Outcome::Succeeded)).await);
    assert!(matches!(m.job(true, &[]).await, Job::Idle {}));
}

#[tokio::test]
async fn questions_cannot_approve_or_restart_stopping_or_unknown_home() {
    for stop in [true, false] {
        let (_dir, pool) = database().await;
        let m = Machine::create(&pool).await;
        let home = m.coordinator().await;
        let worker = m.asking_worker(m.issue().await).await;
        m.send(home, 2, pending(Uuid::new_v4(), i64::MAX)).await;
        let q = m
            .ask(worker.run_id, Uuid::new_v4(), "allow_once")
            .await
            .unwrap();
        assert_eq!(q.delivery, Some(Delivery::Queued));
        assert!(matches!(m.job(true, &[home]).await, Job::Idle {}));
        assert_eq!(m.status(home).await, RunStatus::WaitingApproval);
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT decision IS NULL FROM approval")
                .fetch_one(&pool)
                .await
                .unwrap()
        );
        if stop {
            m.stop(home).await;
        } else {
            lost(&pool, m.link, home).await.unwrap();
        }
        assert_eq!(m.call_state(id(q.message_id)).await, "missed");
        let late = m.ask(worker.run_id, Uuid::new_v4(), "late").await.unwrap();
        assert_eq!((late.delivery, late.run_id), (Some(Delivery::Missed), None));
        assert_eq!(m.call_state(id(late.message_id)).await, "missed");
        assert_eq!(
            m.status(home).await,
            if stop {
                RunStatus::Canceling
            } else {
                RunStatus::Unknown
            }
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM run WHERE issue_id IS NULL")
                .fetch_one(&pool)
                .await
                .unwrap(),
            1
        );
        assert!(matches!(
            m.job(true, &[home]).await,
            Job::Idle {} | Job::Stop { .. }
        ));
    }
}

#[tokio::test]
async fn one_open_question_three_per_run_and_four_both_ways() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let (home, _) = m.chat("start").await;
    let lead = m.next().await;
    assert_eq!(m.ack(&lead, 1).await, Ok(true));
    m.send(home, 1, turn(&lead, true)).await;
    let issue = m.issue().await;
    let worker = m.asking_worker(issue).await;
    let run = worker.run_id;
    for n in 1..=3 {
        if n == 3 {
            let key = Uuid::new_v4();
            let denied = m.ask(run, key, "streak").await.unwrap();
            assert_eq!(denied.delivery, Some(Delivery::Missed));
            m.act(HumanAction::ThreadComment {
                issue_id: issue,
                body: "continue".into(),
                stream: None,
            })
            .await;
            assert_eq!(m.ask(run, key, "streak").await, Ok(denied));
        }
        let q = m.ask(run, Uuid::new_v4(), "question").await.unwrap();
        assert_eq!(q.delivery, Some(Delivery::Queued));
        let message = id(q.message_id);
        assert!(
            matches!(m.job(false, &[home]).await, Job::Input { message_id, .. } if message_id == message)
        );
        if n == 1 {
            let other = m.ask(run, Uuid::new_v4(), "pending").await.unwrap();
            assert_eq!(other.delivery, Some(Delivery::Missed));
        }
        input_ack(&pool, m.link, home, message).await.unwrap();
        let other = m.ask(run, Uuid::new_v4(), "open").await.unwrap();
        assert_eq!(other.delivery, Some(Delivery::Missed));
        let answer = m.call(home, Uuid::new_v4(), issue, "answer").await.unwrap();
        assert_eq!(answer.delivery, Some(Delivery::Queued));
        let reply = id(answer.message_id);
        assert!(
            matches!(m.job(false, &[run]).await, Job::Input { message_id, .. } if message_id == reply)
        );
        input_ack(&pool, m.link, run, reply).await.unwrap();
    }
    let denied = m.ask(run, Uuid::new_v4(), "fourth question").await.unwrap();
    assert_eq!(denied.delivery, Some(Delivery::Missed));
    assert!(matches!(m.job(true, &[home, run]).await, Job::Idle {}));
    let saved: Vec<String> = sqlx::query_scalar(
        "SELECT m.body FROM message m JOIN agent_call c ON c.message_id=m.id
         JOIN issue i ON i.conversation_id=m.conversation_id
         WHERE m.stream='log' AND i.status='in_review' AND c.state='missed' ORDER BY m.seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        saved,
        [
            "pending",
            "open",
            "open",
            "streak",
            "open",
            "fourth question"
        ]
    );
}

#[tokio::test]
async fn open_question_follows_the_worker_but_never_its_replacement() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let issue = m.issue().await;
    let worker = m.asking_worker(issue).await;
    let q = m.ask(worker.run_id, Uuid::new_v4(), "first").await.unwrap();
    let lead = m.next().await;
    let home = id(q.run_id);
    assert_eq!(m.ack(&lead, 1).await, Ok(true));
    m.send(home, 1, turn(&lead, false)).await;
    m.send(worker.run_id, 2, finish(Outcome::Succeeded)).await;
    let resumed = m.asking_worker(issue).await;
    let denied = m
        .ask(resumed.run_id, Uuid::new_v4(), "again")
        .await
        .unwrap();
    assert_eq!(denied.delivery, Some(Delivery::Missed));
    m.send(resumed.run_id, 2, finish(Outcome::Succeeded)).await;
    m.act(HumanAction::StartFresh {
        issue_id: issue,
        expected_worker_id: worker.actor_id,
    })
    .await;
    assert!(!m.question_open(id(q.message_id)).await);
    let fresh = m.next().await;
    assert_ne!(fresh.actor_id, worker.actor_id);
    assert_eq!(m.ack(&fresh, 2).await, Ok(true));
    m.send(fresh.run_id, 1, turn(&fresh, true)).await;
    m.call(home, Uuid::new_v4(), issue, "replacement task")
        .await
        .unwrap();

    let next = m
        .ask(fresh.run_id, Uuid::new_v4(), "new question")
        .await
        .unwrap();
    assert_eq!(next.delivery, Some(Delivery::Queued));
}

#[tokio::test]
async fn terminal_home_outcomes_escalate_once_and_release_the_worker_even_after_replay() {
    for outcome in [
        Outcome::Succeeded,
        Outcome::Failed,
        Outcome::Canceled,
        Outcome::Interrupted,
    ] {
        let (dir, pool) = database().await;
        let mut m = Machine::create(&pool).await;
        let issue = m.issue().await;
        let (worker, home, q) = m.delivered_question(issue).await;
        if outcome == Outcome::Canceled {
            m.stop(home).await;
            assert!(m.question_open(q).await);
            assert_eq!(m.review_count(issue).await, 0);
        }
        assert!(!m.send(home, 2, finish(outcome)).await);
        pool.close().await;
        m.pool = akaito_server::open_database(dir.path().join("app.db"))
            .await
            .unwrap();
        m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
        assert!(!m.question_open(q).await);
        assert_eq!(m.call_state(q).await, "delivered");
        let status: String = sqlx::query_scalar("SELECT status FROM issue WHERE id = ?")
            .bind(issue.to_string())
            .fetch_one(&m.pool)
            .await
            .unwrap();
        assert_eq!(status, "in_review");
        assert_eq!(m.review_count(issue).await, 1);
        m.act(HumanAction::SetStatus {
            issue_id: issue,
            status: IssueStatus::InProgress,
        })
        .await;
        let next = m.ask(worker.run_id, Uuid::new_v4(), "again").await.unwrap();
        assert_eq!(next.delivery, Some(Delivery::Prompt));
        assert!(!m.send(home, 2, finish(outcome)).await);
        assert!(m.question_open(id(next.message_id)).await);
        assert_eq!(m.review_count(issue).await, 1);
    }
}

#[tokio::test]
async fn unknown_home_keeps_a_delivered_question_until_proven_stopped() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let issue = m.issue().await;
    let (_, home, q) = m.delivered_question(issue).await;
    lost(&pool, m.link, home).await.unwrap();
    assert_eq!(m.status(home).await, RunStatus::Unknown);
    assert!(m.question_open(q).await);
    assert_eq!(m.review_count(issue).await, 0);
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    runs::finish_run(
        &mut tx,
        m.ws.workspace_id,
        m.ws.daemon_id,
        home,
        runs::RunStatus::Interrupted,
        None,
        "",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(!m.question_open(q).await);
    assert_eq!(m.review_count(issue).await, 1);
}

#[tokio::test]
async fn human_answer_requires_delivery_to_the_asking_worker_and_ack_replay_is_harmless() {
    for idle in [false, true] {
        let (_dir, pool) = database().await;
        let m = Machine::create(&pool).await;
        let issue = m.issue().await;
        let (worker, home, q) = m.delivered_question(issue).await;
        if idle {
            m.send(worker.run_id, 2, finish(Outcome::Succeeded)).await;
        }
        m.act(HumanAction::ThreadComment {
            issue_id: issue,
            body: "saved only".into(),
            stream: Some(MessageStream::Log),
        })
        .await;
        let answer = m
            .act(HumanAction::Comment {
                issue_id: issue,
                body: "src".into(),
                stream: Some(MessageStream::Log),
            })
            .await;
        let run = id(answer.run_id);
        let message = id(answer.message_id);
        assert!(m.question_open(q).await);
        if idle {
            let start = m.next().await;
            assert_eq!(start.actor_id, worker.actor_id);
            assert_eq!(m.ack(&start, 2).await, Ok(true));
            assert!(m.question_open(q).await);
            m.send(run, 1, turn(&start, true)).await;
        } else {
            assert!(
                matches!(m.job(false, &[run]).await, Job::Input { message_id, .. } if message_id == message)
            );
            assert!(m.question_open(q).await);
            input_ack(&pool, m.link, run, message).await.unwrap();
        }
        assert!(!m.question_open(q).await);
        assert!(!m.send(home, 2, finish(Outcome::Succeeded)).await);
        assert_eq!(m.review_count(issue).await, 0);
        let next = m.ask(run, Uuid::new_v4(), "again").await.unwrap();
        assert_eq!(next.delivery, Some(Delivery::Prompt));
        if !idle {
            input_ack(&pool, m.link, run, message).await.unwrap();
            assert!(m.question_open(id(next.message_id)).await);
        }
    }
}

#[tokio::test]
async fn closing_an_issue_releases_its_question_even_if_reopened_before_home_finishes() {
    for status in [IssueStatus::Done, IssueStatus::Canceled] {
        let (_dir, pool) = database().await;
        let m = Machine::create(&pool).await;
        let issue = m.issue().await;
        let (_, home, q) = m.delivered_question(issue).await;
        m.act(HumanAction::SetStatus {
            issue_id: issue,
            status,
        })
        .await;
        assert!(!m.question_open(q).await);
        if status == IssueStatus::Canceled {
            m.act(HumanAction::SetStatus {
                issue_id: issue,
                status: IssueStatus::Open,
            })
            .await;
        }
        assert!(!m.send(home, 2, finish(Outcome::Failed)).await);
        assert_eq!(m.review_count(issue).await, 0);
    }
}

#[tokio::test]
async fn one_human_comment_has_independent_replayable_inputs_and_only_worker_delivery_answers() {
    let (dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    let issue = m.issue().await;
    let (worker, home, question) = m.delivered_question(issue).await;
    let run = worker.run_id;
    let key = Uuid::new_v4();
    let body = format!(
        "@Lead @개발 @{} @{} 확인",
        worker.actor_name, worker.actor_name
    );
    let post = || HumanAction::Comment {
        issue_id: issue,
        stream: Some(MessageStream::Comments),
        body: body.clone(),
    };
    let send = || human(&pool, m.ws.identity, m.ws.workspace_id, key, post());
    let (a, b) = tokio::join!(send(), send());
    assert_eq!(a, b);
    let receipt = a.unwrap();
    let message = id(receipt.message_id.clone());
    assert_eq!(receipt.run_id, Some(run.to_string()));
    assert_eq!(receipt.delivery, Some(Delivery::Queued));
    assert!(m.question_open(question).await);
    let calls = m.room_calls().await;
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].message_id, calls[1].message_id);
    assert_eq!(calls[0].mentions.len(), 4);
    assert!(matches!(m.job(false, &[home]).await, Job::Input {
        message_id, body: text, ..
    } if message_id == message && text == format!("issue_id: {issue}\n{body}")));
    input_ack(&pool, m.link, home, message).await.unwrap();
    assert!(m.question_open(question).await);
    let calls = m.room_calls().await;
    assert_eq!(calls[0].state, CallState::Pending);
    assert_eq!(calls[1].state, CallState::Delivered);

    let steer = m.job(false, &[run]).await;
    let Job::Input {
        message_id: wire_id,
        body: ref text,
        ..
    } = steer
    else {
        panic!()
    };
    assert_eq!(text, &body);
    assert_ne!(wire_id, message);
    assert_eq!(input_ack(&pool, m.link, run, message).await, Err(NotFound));
    assert_eq!(input_ack(&pool, m.link, home, wire_id).await, Err(NotFound));
    let mut settings = m.settings();
    settings.coordinator_name = Some("Renamed".into());
    m.act(HumanAction::UpdateDepartment {
        department_id: m.department,
        settings,
    })
    .await;
    pool.close().await;
    m.pool = akaito_server::open_database(dir.path().join("app.db"))
        .await
        .unwrap();
    m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
    assert_eq!(
        human(&m.pool, m.ws.identity, m.ws.workspace_id, key, post()).await,
        Ok(receipt)
    );
    assert!(m.job(false, &[run]).await == steer);
    assert!(m.send(run, 2, finish(Outcome::Succeeded)).await);
    assert!(matches!(m.job(false, &[]).await, Job::Input {
        message_id, mode: InputMode::Prompt, ..
    } if message_id == wire_id));
    assert!(m.question_open(question).await);
    input_ack(&m.pool, m.link, run, wire_id).await.unwrap();
    assert!(!m.question_open(question).await);
    let calls = m.room_calls().await;
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].state, CallState::Delivered);
    assert_eq!(calls[1].target.as_ref().unwrap().name, "Renamed");
    m.send(run, 3, turn(&worker, true)).await;
    let next = m.ask(run, Uuid::new_v4(), "again").await.unwrap();
    input_ack(&m.pool, m.link, run, wire_id).await.unwrap();
    assert!(m.question_open(id(next.message_id)).await);
}

#[tokio::test]
async fn human_room_input_resets_the_streak_without_spending_a_call() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let home = m.coordinator().await;
    let issue = m.issue().await;
    for round in 0..2 {
        for n in 0..5 {
            let receipt = m.call(home, Uuid::new_v4(), issue, "go").await.unwrap();
            assert_eq!(receipt.delivery == Some(Delivery::Missed), n == 4);
        }
        if round == 0 {
            m.act(HumanAction::Chat {
                department_id: m.department,
                body: "@Juniper continue".into(),
            })
            .await;
        }
    }
}
