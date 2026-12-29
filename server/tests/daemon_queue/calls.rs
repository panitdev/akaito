use super::*;
use akaito_server::product::{
    runs::Delivery,
    scope::Scope,
    views::{CallQuery, CallState, CallView},
};
use serde_json::json;

impl Machine {
    async fn coordinator(&self) -> Uuid {
        let (home, _) = self.chat("private").await;
        let start = self.next().await;
        assert_eq!(self.ack(&start, 1).await, Ok(true));
        self.send(home, 1, turn(&start, false)).await;
        home
    }

    async fn call(
        &self,
        home: Uuid,
        key: Uuid,
        issue: Uuid,
        body: &str,
    ) -> Result<Receipt, ErrorCode> {
        let credential = RunCredential::on_link(self.link, home, [1; 32]);
        let tool = json!({"tool":"message_worker","issue_id":issue,"body":body});
        let ToolReply::Receipt(receipt) =
            agent(&self.pool, &credential, key, tool.to_string().as_bytes()).await?
        else {
            panic!("expected a receipt")
        };
        Ok(receipt)
    }

    async fn call_state(&self, message: Uuid) -> String {
        sqlx::query_scalar("SELECT state FROM agent_call WHERE message_id = ?")
            .bind(message.to_string())
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn room_calls(&self) -> Vec<CallView> {
        Scope::owner_read(&self.pool, self.ws.identity, self.ws.workspace_id)
            .await
            .unwrap()
            .department_calls(self.department, CallQuery { before: None })
            .await
            .unwrap()
            .items
    }
}

#[tokio::test]
async fn idle_call_is_the_only_prompt_and_replays_after_restart() {
    let (dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    let home = m.coordinator().await;
    let issue = m.issue().await;
    let key = Uuid::new_v4();
    let (a, b) = tokio::join!(
        m.call(home, key, issue, "조사"),
        m.call(home, key, issue, "조사")
    );
    assert_eq!(a, b);
    let receipt = a.unwrap();
    assert_eq!(receipt.delivery, Some(Delivery::Prompt));
    let run = id(receipt.run_id.clone());
    let message = id(receipt.message_id.clone());
    assert_eq!(
        m.call(home, key, issue, "changed").await,
        Err(ErrorCode::IdempotencyConflict)
    );
    let second = m.call(home, Uuid::new_v4(), issue, "later").await.unwrap();
    assert_eq!(id(second.run_id), run);
    assert_eq!(second.delivery, Some(Delivery::Queued));
    let start = m.next().await;
    assert_eq!(start.origin_message_id, Some(message));
    assert_eq!(start.prompt, "Lead (coordinator)\n조사");
    assert!(start.recent.is_empty());
    assert_eq!(start.run_id, run);
    let saved: Vec<String> = sqlx::query_scalar(
        "SELECT json_array(m.body, m.stream, m.delivery, m.delivery_run_id, m.run_id,
                    m.initiated_by, r.initiated_by, r.parent_run_id, c.caller_run_id, c.target_actor_id)
         FROM agent_call c JOIN message m ON m.id = c.message_id JOIN run r ON r.id = c.target_run_id
         WHERE c.mode = 'prompt'",
    ).fetch_all(&pool).await.unwrap();
    let human = m.ws.actor_id;
    assert_eq!(
        saved,
        [json!([
            "조사",
            "log",
            "none",
            null,
            home,
            human,
            human,
            home,
            home,
            start.actor_id
        ])
        .to_string()]
    );
    pool.close().await;
    m.pool = akaito_server::open_database(dir.path().join("app.db"))
        .await
        .unwrap();
    m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
    assert_eq!(m.call(home, key, issue, "조사").await, Ok(receipt));
    assert!(m.next().await == start);
    for _ in 0..2 {
        assert_eq!(m.ack(&start, 2).await, Ok(true));
        assert_eq!(
            input_ack(&m.pool, m.link, run, message).await,
            Err(NotFound)
        );
        assert_eq!(m.call_state(message).await, "pending");
    }
    for _ in 0..2 {
        m.send(run, 1, turn(&start, false)).await;
        assert_eq!(m.call_state(message).await, "delivered");
    }
    let calls = m.room_calls().await;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].state, CallState::Pending);
    assert_eq!(calls[1].message_id, message.to_string());
    assert_eq!(calls[1].state, CallState::Delivered);
    assert!(calls.iter().all(|c| c.exchange_id == home.to_string()));
    assert!(m.send(run, 2, finish(Outcome::Succeeded)).await);
    assert!(
        matches!(m.job(false, &[]).await, Job::Input { message_id, mode: InputMode::Prompt, .. }
            if message_id == id(second.message_id))
    );
}

#[tokio::test]
async fn lost_input_ack_reconnect_and_restart_keep_fifo_and_frozen_sender() {
    let (dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    let home = m.coordinator().await;
    let issue = m.issue().await;
    let run = m.start(issue).await;
    let start = m.next().await;
    assert!(m.ack(&start, 2).await.unwrap());
    m.send(run, 1, turn(&start, true)).await;
    let message = id(m
        .call(home, Uuid::new_v4(), issue, "first")
        .await
        .unwrap()
        .message_id);
    let human = id(m
        .act(HumanAction::Comment {
            issue_id: issue,
            body: "second".into(),
            stream: None,
        })
        .await
        .message_id);
    let third = id(m
        .call(home, Uuid::new_v4(), issue, "third")
        .await
        .unwrap()
        .message_id);
    assert_eq!(input_ack(&pool, m.link, run, message).await, Err(NotFound));
    let job = |mode| Job::Input {
        run_id: run,
        message_id: message,
        mode,
        body: "Lead (coordinator)\nfirst".into(),
        notices: vec![],
    };
    assert!(m.job(false, &[run]).await == job(InputMode::Steer));
    let mut settings = m.settings();
    settings.coordinator_name = Some("Renamed".into());
    m.act(HumanAction::UpdateDepartment {
        department_id: m.department,
        settings,
    })
    .await;
    let stale = m.link;
    m.link = connect(&pool, m.ws.workspace_id, m.ws.daemon_id).await;
    assert_eq!(
        input_ack(&pool, stale, run, message).await,
        Err(Unauthorized)
    );
    assert_eq!(input_ack(&pool, m.link, home, message).await, Err(NotFound));
    assert!(m.job(false, &[run]).await == job(InputMode::Steer));
    // No receipt reached the server. The same input becomes a prompt.
    assert!(m.send(run, 2, finish(Outcome::Succeeded)).await);
    assert!(m.job(false, &[]).await == job(InputMode::Prompt));
    pool.close().await;
    m.pool = akaito_server::open_database(dir.path().join("app.db"))
        .await
        .unwrap();
    m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
    let (runs, _) = m.synced(&[cursor(run)], None).await;
    assert!(
        runs.iter()
            .any(|r| r.run_id == run && r.cursor == 2 && r.turn_continues)
    );
    assert!(m.send(run, 2, finish(Outcome::Succeeded)).await);
    assert!(m.job(false, &[]).await == job(InputMode::Prompt));
    for _ in 0..2 {
        input_ack(&m.pool, m.link, run, message).await.unwrap();
        assert_eq!(m.call_state(message).await, "delivered");
        assert!(matches!(m.job(false, &[run]).await, Job::Idle {}));
    }
    m.send(run, 3, turn(&start, true)).await;
    assert!(
        matches!(m.job(false, &[run]).await, Job::Input { message_id, body, .. }
            if message_id == human && body == "second")
    );
    input_ack(&m.pool, m.link, run, human).await.unwrap();
    assert!(
        matches!(m.job(false, &[run]).await, Job::Input { message_id, mode: InputMode::Steer, .. }
            if message_id == third)
    );
    input_ack(&m.pool, m.link, run, third).await.unwrap();
    assert!(!m.send(run, 4, finish(Outcome::Succeeded)).await);
    assert_eq!(m.call_state(third).await, "delivered");
}

#[tokio::test]
async fn calls_do_not_approve_and_stop_or_lost_ownership_closes_pending_input() {
    for stop in [true, false] {
        let (_dir, pool) = database().await;
        let m = Machine::create(&pool).await;
        let home = m.coordinator().await;
        let issue = m.issue().await;
        let run = m.start(issue).await;
        let start = m.next().await;
        assert!(m.ack(&start, 2).await.unwrap());
        m.send(run, 1, turn(&start, true)).await;
        let offered = id(m
            .call(home, Uuid::new_v4(), issue, "first")
            .await
            .unwrap()
            .message_id);
        assert!(matches!(m.job(false, &[run]).await, Job::Input { .. }));
        m.send(run, 2, pending(Uuid::new_v4(), i64::MAX)).await;
        let waiting = id(m
            .call(home, Uuid::new_v4(), issue, "allow_once")
            .await
            .unwrap()
            .message_id);
        assert!(matches!(m.job(false, &[run]).await, Job::Idle {}));
        assert_eq!(m.status(run).await, RunStatus::WaitingApproval);
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT decision IS NULL FROM approval")
                .fetch_one(&pool)
                .await
                .unwrap()
        );
        if stop {
            m.stop(run).await;
        } else {
            lost(&pool, m.link, run).await.unwrap();
            assert_eq!(m.status(run).await, RunStatus::Unknown);
        }
        input_ack(&pool, m.link, run, offered).await.unwrap();
        let missed = m
            .call(home, Uuid::new_v4(), issue, "too late")
            .await
            .unwrap();
        assert_eq!(
            (missed.run_id, missed.delivery),
            (None, Some(Delivery::Missed))
        );
        for message in [offered, waiting, id(missed.message_id)] {
            assert_eq!(m.call_state(message).await, "missed");
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM run WHERE issue_id IS NOT NULL")
                .fetch_one(&pool)
                .await
                .unwrap(),
            1
        );
        assert!(matches!(
            m.job(true, &[run]).await,
            Job::Idle {} | Job::Stop { .. }
        ));
    }
}

#[tokio::test]
async fn only_explicit_calls_count_and_a_human_message_resets_only_the_streak() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let home = m.coordinator().await;
    let issue = m.issue().await;
    let other = m.issue().await;
    let lead = RunCredential::on_link(m.link, home, [1; 32]);
    let comment =
        json!({"tool":"comment","issue_id":issue,"body":"@Lead please start"}).to_string();
    agent(&pool, &lead, Uuid::new_v4(), comment.as_bytes())
        .await
        .unwrap();
    assert!(matches!(m.job(true, &[]).await, Job::Idle {}));
    let mut fourth = None;
    for n in 1..=10 {
        if n == 5 {
            let (key, receipt) = fourth.take().unwrap();
            assert_eq!(m.call(home, key, issue, "@Lead").await, Ok(receipt));
            agent(&pool, &lead, Uuid::new_v4(), comment.as_bytes())
                .await
                .unwrap();
            let key = Uuid::new_v4();
            let held = m.call(home, key, other, "streak").await.unwrap();
            assert_eq!(held.delivery, Some(Delivery::Missed));
            assert!(held.run_id.is_none());
            assert_eq!(m.chat("go on").await.0, home);
            assert_eq!(m.call(home, key, other, "streak").await, Ok(held));
        }
        if n == 9 {
            m.act(HumanAction::ThreadComment {
                issue_id: other,
                body: "another human note".into(),
                stream: None,
            })
            .await;
        }
        let key = Uuid::new_v4();
        let receipt = m.call(home, key, issue, "@Lead").await.unwrap();
        assert_eq!(
            receipt.delivery,
            Some(if n == 1 {
                Delivery::Prompt
            } else {
                Delivery::Queued
            })
        );
        if n == 4 {
            fourth = Some((key, receipt));
        }
    }
    let held = m
        .call(home, Uuid::new_v4(), issue, "run limit")
        .await
        .unwrap();
    assert_eq!(held.delivery, Some(Delivery::Missed));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_call WHERE state='pending'")
            .fetch_one(&pool)
            .await
            .unwrap(),
        10
    );
    let saved: Vec<String> = sqlx::query_scalar(
        "SELECT m.body FROM agent_call c JOIN message m ON m.id = c.message_id
         JOIN issue i ON i.conversation_id = m.conversation_id
         WHERE c.state = 'missed' AND m.stream = 'log' AND i.status = 'in_review'
           AND c.finished_at IS NOT NULL ORDER BY c.seq",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(saved, ["streak", "run limit"]);
    let calls = m.room_calls().await;
    assert_eq!(calls.len(), 12);
    let unassigned = calls
        .iter()
        .find(|c| c.issue.id == other.to_string())
        .unwrap();
    assert_eq!(unassigned.state, CallState::Missed);
    assert!(unassigned.target.is_none());
    assert_eq!(unassigned.exchange_id, calls[0].exchange_id);
    assert!(calls[0].target.is_some());
    let start = m.next().await;
    assert!(
        start
            .recent
            .iter()
            .all(|item| item.text == "@Lead please start")
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM run WHERE issue_id IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn prefix_must_fit_the_wire_limit_before_starting_work() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let home = m.coordinator().await;
    let issue = m.issue().await;
    let key = Uuid::new_v4();
    let body = "한".repeat(akaito_protocol::MAX_TEXT_CHARS - "Lead (coordinator)\n".len());
    assert_eq!(
        m.call(home, key, issue, &format!("{body}한")).await,
        Err(InvalidInput)
    );
    m.call(home, key, issue, &body).await.unwrap();
    assert_eq!(m.next().await.prompt, format!("Lead (coordinator)\n{body}"));
}

#[path = "calls/questions.rs"]
mod questions;

#[path = "calls/mentions.rs"]
mod mentions;
