use super::*;
use akaito_server::product::issues::MessageStream;

fn comment(issue_id: Uuid, body: &str) -> HumanAction {
    HumanAction::Comment {
        issue_id,
        stream: Some(MessageStream::Comments),
        body: body.into(),
    }
}

#[tokio::test]
async fn plain_issue_comment_queues_one_offline_home_prompt_and_no_worker() {
    let (dir, pool) = database().await;
    let mut m = Machine::create(&pool).await;
    sqlx::query("UPDATE daemon SET connection_id=NULL")
        .execute(&pool)
        .await
        .unwrap();
    let issue = m.issue().await;
    let key = Uuid::new_v4();
    let send = || comment(issue, "확인해 주세요");
    let receipt = human(&pool, m.ws.identity, m.ws.workspace_id, key, send())
        .await
        .unwrap();
    assert_eq!(
        (receipt.delivery, &receipt.run_id),
        (Some(Delivery::None), &None)
    );
    assert_eq!(m.room_calls().await[0].state, CallState::Pending);
    pool.close().await;
    m.pool = akaito_server::open_database(dir.path().join("app.db"))
        .await
        .unwrap();
    m.link = connect(&m.pool, m.ws.workspace_id, m.ws.daemon_id).await;
    assert_eq!(
        human(&m.pool, m.ws.identity, m.ws.workspace_id, key, send()).await,
        Ok(receipt)
    );
    let start = m.next().await;
    assert_eq!(start.role, Role::Coordinator);
    assert_eq!(start.prompt, format!("issue_id: {issue}\n확인해 주세요"));
    assert!(start.recent.is_empty());
    assert!(m.ack(&start, 1).await.unwrap());
    m.send(start.run_id, 1, turn(&start, false)).await;
    assert_eq!(m.room_calls().await[0].state, CallState::Delivered);
    assert!(matches!(m.job(true, &[]).await, Job::Idle {}));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM actor WHERE kind='worker'")
            .fetch_one(&m.pool)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn room_reaches_current_workers_and_replay_keeps_replaced_workers() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let first = m.issue().await;
    let second = m.issue().await;
    for issue in [first, second] {
        let run = m.start(issue).await;
        let start = m.next().await;
        assert!(m.ack(&start, 2).await.unwrap());
        m.send(run, 1, turn(&start, true)).await;
        m.send(run, 2, finish(Outcome::Succeeded)).await;
    }
    let (home, _) = m.chat("room history").await;
    let lead = m.next().await;
    assert!(m.ack(&lead, 1).await.unwrap());
    m.send(home, 1, turn(&lead, true)).await;
    // A worker of another issue is ordinary text inside this issue.
    let plain = m.act(comment(first, "@Tansy")).await;
    let calls = m.room_calls().await;
    assert!(calls[0].mentions.is_empty());
    assert_eq!(
        calls[0].target.as_ref().unwrap().id,
        lead.actor_id.to_string()
    );
    assert!(matches!(m.job(false, &[home]).await, Job::Input { run_id, .. } if run_id == home));
    input_ack(&pool, m.link, home, id(plain.message_id))
        .await
        .unwrap();

    let body = "@Juniper @tansy @Juniper 함께 확인";
    let key = Uuid::new_v4();
    let post = || {
        human(
            &pool,
            m.ws.identity,
            m.ws.workspace_id,
            key,
            HumanAction::Chat {
                department_id: m.department,
                body: body.into(),
            },
        )
    };
    let receipt = post().await.unwrap();
    let message = id(receipt.message_id.clone());
    assert!(matches!(m.job(false, &[home]).await, Job::Idle {}));
    let mut workers = Vec::new();
    for issue in [first, second] {
        let start = m.next().await;
        assert_eq!(start.issue.as_ref().unwrap().id, issue);
        assert_eq!(start.origin_message_id, Some(message));
        assert_eq!(start.prompt, body);
        assert!(
            start
                .recent
                .iter()
                .all(|r| r.text != "room history" && r.text != body)
        );
        assert!(m.ack(&start, 2).await.unwrap());
        m.send(start.run_id, 1, turn(&start, true)).await;
        m.send(start.run_id, 2, finish(Outcome::Succeeded)).await;
        workers.push(start.actor_id);
    }
    let fresh = m
        .act(HumanAction::StartFresh {
            issue_id: first,
            expected_worker_id: workers[0],
        })
        .await;
    assert_eq!(post().await, Ok(receipt));
    let (_, fallback) = m.chat("@Juniper").await;
    assert!(
        matches!(m.job(false, &[home]).await, Job::Input { message_id, .. } if message_id == fallback)
    );
    let replacement = m.next().await;
    assert_eq!(replacement.run_id, id(fresh.run_id));
    assert_ne!(replacement.actor_id, workers[0]);
    assert_eq!(replacement.prompt, "Work on the assigned issue.");
    let detail = Scope::owner_read(&pool, m.ws.identity, m.ws.workspace_id)
        .await
        .unwrap()
        .department_detail(m.department, serde_json::from_value(json!({})).unwrap())
        .await
        .unwrap();
    let original = detail
        .thread
        .messages
        .items
        .iter()
        .find(|msg| msg.id == message.to_string())
        .unwrap();
    assert_eq!(original.addressed_to.len(), 2);
    for (target, actor) in original.addressed_to.iter().zip(workers) {
        assert_eq!(target.actor.as_ref().unwrap().id, actor.to_string());
        assert_eq!(target.state, CallState::Delivered);
    }
    assert!(
        detail
            .thread
            .messages
            .items
            .last()
            .unwrap()
            .mentions
            .is_empty()
    );
}

#[tokio::test]
async fn stopping_and_unknown_recipients_miss_their_own_delivery_without_restart() {
    for stop in [true, false] {
        let (_dir, pool) = database().await;
        let m = Machine::create(&pool).await;
        let home = m.coordinator().await;
        let issue = m.issue().await;
        let run = m.start(issue).await;
        let start = m.next().await;
        assert!(m.ack(&start, 2).await.unwrap());
        m.send(run, 1, turn(&start, true)).await;
        if stop {
            m.stop(run).await;
        } else {
            lost(&pool, m.link, run).await.unwrap();
        }
        let sent = m.act(comment(issue, "@Juniper @Lead")).await;
        assert!(sent.run_id.is_none());
        let calls = m.room_calls().await;
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].state, CallState::Pending);
        assert_eq!(calls[1].state, CallState::Missed);
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT delivery_run_id FROM pending_run_input WHERE id=?"
            )
            .bind(sent.message_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
            home.to_string()
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM run")
                .fetch_one(&pool)
                .await
                .unwrap(),
            2
        );
    }
}
