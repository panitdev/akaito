use super::*;
use akaito_protocol::{ActorKind, MAX_RECENT};

#[tokio::test]
async fn the_attempt_keeps_its_session_repository_and_latest_history() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let issue = machine.issue().await;
    for n in 0..20 {
        machine
            .act(HumanAction::Comment {
                stream: None,
                issue_id: issue,
                body: format!("comment {n}"),
            })
            .await;
    }
    let trigger = machine
        .act(HumanAction::Comment {
            stream: None,
            issue_id: issue,
            body: "@Lead 확인".into(),
        })
        .await;
    let run = id(trigger.run_id);
    machine
        .act(HumanAction::Comment {
            stream: None,
            issue_id: issue,
            body: "not yet".into(),
        })
        .await;
    let new_repo = Uuid::new_v4();
    akaito_server::daemon::machines::register(&pool, machine.link, new_repo, "other", None)
        .await
        .unwrap();
    let mut settings = machine.settings();
    settings.repository_id = new_repo;
    settings.runtime = Runtime::OpenCode;
    machine
        .act(HumanAction::UpdateDepartment {
            department_id: machine.department,
            settings,
        })
        .await;

    let start = machine.next().await;
    assert_eq!(start.run_id, run);
    assert_eq!(start.repository_id, machine.ws.repository_id);
    assert_eq!(start.role, Role::Worker);
    assert_eq!(start.runtime, akaito_protocol::Runtime::Fake);
    assert_eq!(start.origin_message_id, Some(id(trigger.message_id)));
    assert_eq!(start.prompt, "@Lead 확인");
    let target = start.issue.as_ref().unwrap();
    assert_eq!(target.id, issue);
    assert_eq!(target.number, 1);
    assert_eq!(target.title, "Fix tests");
    assert_eq!(target.body, "한글 설명");
    assert_eq!(start.recent.len(), MAX_RECENT);
    for (n, m) in start.recent.iter().enumerate() {
        assert_eq!(m.role, ActorKind::Human);
        assert_eq!(m.name, "Mina");
        assert_eq!(m.text, format!("comment {}", n + 4));
    }
    assert_eq!(machine.ack(&start, 2).await, Ok(true));
    machine.send(run, 1, turn(&start, true)).await;
    machine.send(run, 2, finish(Outcome::Failed)).await;
    let next = machine.start(issue).await;
    let retry = machine.next().await;
    assert_eq!(retry.run_id, next);
    assert_eq!(retry.repository_id, start.repository_id);
    assert_eq!(retry.actor_id, start.actor_id);
    assert_ne!(retry.session_id, start.session_id);
    assert_eq!(retry.runtime, akaito_protocol::Runtime::OpenCode);
    assert!(retry.issue == start.issue);
    assert_eq!(retry.origin_message_id, None);
    assert!(!retry.prompt.trim().is_empty());
    assert_eq!(retry.last_result.as_deref(), Some("작업 결과"));
    assert!(retry.recent.iter().any(|item| item.text == "not yet"));
    assert!(!serde_json::to_string(&retry).unwrap().contains("/private"));
}

#[tokio::test]
async fn a_home_origin_is_not_a_worker_prompt_and_notices_use_the_original_worker() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let issue = machine.issue().await;
    let (home, origin) = machine.chat("private home message").await;
    let lead = machine.next().await;
    assert_eq!(machine.ack(&lead, 1).await, Ok(true));
    machine.send(home, 1, turn(&lead, true)).await;
    let credential = RunCredential::on_link(machine.link, home, [1; 32]);
    let tool = format!(r#"{{"tool":"start_issue","issue_id":"{issue}"}}"#);
    let ToolReply::Receipt(receipt) = agent(&pool, &credential, Uuid::new_v4(), tool.as_bytes())
        .await
        .unwrap()
    else {
        panic!("expected receipt")
    };
    let run = id(receipt.run_id);
    let task = machine.next().await;
    assert_eq!(task.run_id, run);
    assert_eq!(task.origin_message_id, Some(origin));
    assert!(!task.prompt.trim().is_empty());
    assert!(
        !serde_json::to_string(&task)
            .unwrap()
            .contains("private home message")
    );
    assert!(task.recent.is_empty());
    assert_eq!(machine.ack(&task, 2).await, Ok(true));
    machine.send(home, 2, finish(Outcome::Succeeded)).await;
    machine.send(run, 1, turn(&task, true)).await;
    machine.send(run, 2, finish(Outcome::Failed)).await;
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));

    machine
        .act(HumanAction::StartIssue {
            issue_id: issue,
            fresh: true,
        })
        .await;
    let replacement = machine.next().await;
    assert_ne!(task.actor_name, replacement.actor_name);
    assert_eq!(replacement.prompt, task.prompt);
    assert_eq!(machine.ack(&replacement, 3).await, Ok(true));
    machine.chat("what changed?").await;
    let next = machine.next().await;
    let notice = next.recent.last().unwrap();
    assert_eq!(notice.role, ActorKind::System);
    assert_eq!(notice.name, "Akaito");
    assert_eq!(
        notice.text,
        format!("#1 Fix tests — {} (failed)", task.actor_name)
    );
    let job = serde_json::to_string(&next).unwrap();
    assert!(!job.contains("/private"));
    assert!(!job.contains("한글 설명"));
}

#[tokio::test]
async fn retry_after_prelaunch_stop_recovers_the_mention_and_correction_without_receipting_them() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let issue_id = machine.issue().await;
    let comment = |body: &str| HumanAction::Comment {
        stream: None,
        issue_id,
        body: body.into(),
    };
    let old = machine.act(comment("@Lead prepare the change")).await;
    let run = id(old.run_id);
    machine.act(comment("Do not modify production")).await;
    machine.stop(run).await;
    machine.send(run, 1, finish(Outcome::Canceled)).await;
    machine.start(issue_id).await;
    machine.act(comment("pending for the new turn")).await;
    let retry = machine.next().await;
    let history: Vec<_> = retry
        .recent
        .iter()
        .filter(|m| m.role == ActorKind::Human)
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(
        history,
        ["@Lead prepare the change", "Do not modify production"]
    );
    let deliveries: Vec<String> =
        sqlx::query_scalar("SELECT delivery FROM message WHERE delivery_run_id = ? ORDER BY seq")
            .bind(run.to_string())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(deliveries, ["prompt", "queued"]);
}

#[tokio::test]
async fn a_thread_comment_after_stop_cannot_start_or_queue_work_but_remains_in_history() {
    use akaito_server::product::runs::Delivery;

    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let issue = machine.issue().await;
    let run = machine.start(issue).await;
    machine.stop(run).await;
    // The browser submitted this mention while Stop was still pending.
    let comment = || HumanAction::ThreadComment {
        stream: None,
        issue_id: issue,
        body: "@Lead still here".into(),
    };
    machine.send(run, 1, finish(Outcome::Canceled)).await;
    let key = Uuid::new_v4();
    let post = || {
        human(
            &pool,
            machine.ws.identity,
            machine.ws.workspace_id,
            key,
            comment(),
        )
    };
    let saved = post().await.unwrap();
    assert_eq!(saved.delivery, Some(Delivery::None));
    assert!(saved.run_id.is_none());
    let stream: String = sqlx::query_scalar("SELECT stream FROM message WHERE id = ?")
        .bind(&saved.message_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stream, "log");
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));

    machine.start(issue).await;
    let next = machine.next().await;
    assert!(next.recent.iter().any(|m| m.text == "@Lead still here"));
    assert_eq!(post().await.unwrap(), saved);
    assert_eq!(machine.ack(&next, 8).await, Ok(true));
    machine.send(next.run_id, 1, turn(&next, true)).await;
    let late = machine.act(comment()).await;
    assert_eq!(late.delivery, Some(Delivery::None));
    assert!(late.run_id.is_none());
    assert!(matches!(
        machine.job(true, &[next.run_id]).await,
        Job::Idle {}
    ));
}

#[tokio::test]
async fn stale_fresh_start_cannot_retire_a_replacement_and_replay_preserves_it() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let issue = m.issue().await;
    let run = m.start(issue).await;
    let first = m.next().await;
    assert_eq!(m.ack(&first, 1).await, Ok(true));
    m.send(run, 1, finish(Outcome::Failed)).await;
    let fresh = |key| {
        human(
            &pool,
            m.ws.identity,
            m.ws.workspace_id,
            key,
            HumanAction::StartFresh {
                issue_id: issue,
                expected_worker_id: first.actor_id,
            },
        )
    };
    let key = Uuid::new_v4();
    let saved = fresh(key).await.unwrap();
    let replacement = m.next().await;
    assert_ne!(replacement.actor_id, first.actor_id);
    assert_eq!(m.ack(&replacement, 2).await, Ok(true));
    m.send(replacement.run_id, 1, finish(Outcome::Failed)).await;
    assert_eq!(fresh(key).await.unwrap(), saved);
    assert_eq!(
        fresh(Uuid::new_v4()).await,
        Err(ErrorCode::IdempotencyConflict)
    );
    assert!(matches!(m.job(true, &[]).await, Job::Idle {}));
    let worker: String =
        sqlx::query_scalar("SELECT id FROM actor WHERE issue_id = ? AND retired_at IS NULL")
            .bind(issue.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(worker, replacement.actor_id.to_string());
}

#[tokio::test]
async fn mark_done_requires_the_same_review_and_latest_finished_run() {
    use akaito_server::product::issues::IssueStatus::{InReview, Open};
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let issue = m.issue().await;
    let status = |status| {
        m.act(HumanAction::SetStatus {
            issue_id: issue,
            status,
        })
    };
    let done = |reviewed: Option<Uuid>| {
        human(
            &pool,
            m.ws.identity,
            m.ws.workspace_id,
            Uuid::new_v4(),
            HumanAction::MarkDone {
                issue_id: issue,
                reviewed_run_id: reviewed,
            },
        )
    };
    let current = || {
        sqlx::query_scalar::<_, String>("SELECT status FROM issue WHERE id = ?")
            .bind(issue.to_string())
            .fetch_one(&pool)
    };
    status(InReview).await;
    done(None).await.unwrap();
    assert_eq!(current().await.unwrap(), "done");
    let first = m.start(issue).await;
    let a = m.next().await;
    assert_eq!(m.ack(&a, 1).await, Ok(true));
    m.send(first, 1, finish(Outcome::Failed)).await;
    status(InReview).await;
    assert_eq!(done(None).await, Err(ErrorCode::IdempotencyConflict));
    let next = m.start(issue).await;
    let b = m.next().await;
    assert_eq!(m.ack(&b, 2).await, Ok(true));
    status(InReview).await;
    assert_eq!(done(Some(first)).await, Err(ErrorCode::IdempotencyConflict));
    assert_eq!(done(Some(next)).await, Err(ErrorCode::IdempotencyConflict));
    m.send(next, 1, finish(Outcome::Failed)).await;
    assert_eq!(done(Some(first)).await, Err(ErrorCode::IdempotencyConflict));
    assert_eq!(current().await.unwrap(), "in_review");
    status(Open).await;
    assert_eq!(done(Some(next)).await, Err(ErrorCode::IdempotencyConflict));
    assert_eq!(current().await.unwrap(), "open");
    status(InReview).await;
    done(Some(next)).await.unwrap();
    assert_eq!(current().await.unwrap(), "done");
}

#[tokio::test]
async fn stale_settings_cannot_restore_a_repository_or_change_the_limit() {
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let repo = Uuid::new_v4();
    akaito_server::daemon::machines::register(&pool, m.link, repo, "other", None)
        .await
        .unwrap();
    let save = |key, settings: DepartmentSettings| {
        human(
            &pool,
            m.ws.identity,
            m.ws.workspace_id,
            key,
            HumanAction::SaveDepartment {
                department_id: m.department,
                expected_settings: m.settings(),
                settings,
            },
        )
    };
    let key = Uuid::new_v4();
    let switch = || {
        save(
            key,
            DepartmentSettings {
                repository_id: repo,
                ..m.settings()
            },
        )
    };
    let saved = switch().await.unwrap();
    assert_eq!(switch().await.unwrap(), saved);
    let changed = DepartmentSettings {
        run_limit: 3.try_into().unwrap(),
        ..m.settings()
    };
    assert_eq!(
        save(Uuid::new_v4(), changed).await,
        Err(ErrorCode::IdempotencyConflict)
    );
    let state: (String, i64) =
        sqlx::query_as("SELECT repository_id, run_limit FROM department WHERE id = ?")
            .bind(m.department.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(state, (repo.to_string(), 1));
}

#[tokio::test]
async fn only_acknowledged_recent_comments_are_passed_on_after_stop() {
    use akaito_server::product::{runs::Delivery, scope::Scope, views::ThreadQuery};
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let issue = machine.issue().await;
    let run = machine.start(issue).await;
    let start = machine.next().await;
    assert_eq!(machine.ack(&start, 1).await, Ok(true));
    machine.send(run, 1, turn(&start, true)).await;
    // Identical text on both sides of the window must not match by value.
    for _ in 0..MAX_RECENT {
        machine
            .act(HumanAction::Comment {
                stream: None,
                issue_id: issue,
                body: "correction".into(),
            })
            .await;
    }
    machine.stop(run).await;
    machine.send(run, 2, finish(Outcome::Canceled)).await;
    let deliveries = || async {
        Scope::owner_read(&pool, machine.ws.identity, machine.ws.workspace_id)
            .await
            .unwrap()
            .issue_detail(
                issue,
                ThreadQuery {
                    stream: None,
                    messages_before: None,
                    attempts_before: None,
                    activity_before: None,
                },
            )
            .await
            .unwrap()
            .thread
            .messages
            .items
            .into_iter()
            .filter(|m| m.delivery_run_id.is_some())
            .map(|m| m.delivery)
            .collect::<Vec<_>>()
    };
    assert_eq!(deliveries().await, vec![Delivery::Missed; MAX_RECENT]);
    let next = machine.start(issue).await;
    let retry = machine.next().await;
    assert_eq!(retry.recent.len(), MAX_RECENT);
    assert_eq!(deliveries().await, vec![Delivery::Missed; MAX_RECENT]);
    assert_eq!(machine.ack(&retry, 2).await, Ok(true));
    let mut expected = vec![Delivery::Included; MAX_RECENT];
    expected[0] = Delivery::Missed;
    assert_eq!(deliveries().await, expected);
    machine.send(next, 1, turn(&retry, true)).await;
    let comment = machine
        .act(HumanAction::Comment {
            stream: None,
            issue_id: issue,
            body: "received".into(),
        })
        .await;
    assert!(matches!(
        machine.job(false, &[next]).await,
        Job::Input { .. }
    ));
    input_ack(&pool, machine.link, next, id(comment.message_id))
        .await
        .unwrap();
    machine.send(next, 2, finish(Outcome::Succeeded)).await;
    expected.push(Delivery::Delivered);
    assert_eq!(deliveries().await, expected);
}

#[tokio::test]
async fn log_posts_prompt_and_steer_the_worker_but_thread_posts_only_enter_history() {
    use akaito_server::product::{
        ErrorCode::IdempotencyConflict,
        issues::MessageStream::{Comments, Log},
        runs::Delivery,
    };

    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let issue_id = machine.issue().await;
    let note = |stream| HumanAction::ThreadComment {
        issue_id,
        body: "@Lead memo".into(),
        stream,
    };
    let post = |key, action| {
        human(
            &pool,
            machine.ws.identity,
            machine.ws.workspace_id,
            key,
            action,
        )
    };
    let note_key = Uuid::new_v4();
    let saved = post(note_key, note(Some(Comments))).await.unwrap();
    assert_eq!(saved.delivery, Some(Delivery::None));
    assert_eq!(
        post(note_key, note(Some(Log))).await,
        Err(IdempotencyConflict)
    );
    assert_eq!(
        machine.act(note(Some(Log))).await.delivery,
        Some(Delivery::None)
    );
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));

    let message = |stream| HumanAction::Comment {
        issue_id,
        body: "Start without a mention".into(),
        stream,
    };
    let key = Uuid::new_v4();
    let sent = post(key, message(Some(Log))).await.unwrap();
    assert_eq!(sent.delivery, Some(Delivery::Prompt));
    let start = machine.next().await;
    assert_eq!(start.role, Role::Worker);
    assert_eq!(start.run_id, id(sent.run_id.clone()));
    assert_eq!(start.origin_message_id, Some(id(sent.message_id.clone())));
    assert_eq!(start.prompt, "Start without a mention");
    assert_eq!(start.recent.len(), 2);
    assert!(start.recent.iter().all(|m| m.text == "@Lead memo"));
    assert_eq!(machine.ack(&start, 1).await, Ok(true));
    let run = start.run_id;
    machine.send(run, 1, turn(&start, true)).await;

    assert_eq!(post(key, message(Some(Log))).await.unwrap(), sent);
    assert_eq!(post(note_key, note(Some(Comments))).await.unwrap(), saved);
    for stream in [None, Some(Comments)] {
        assert_eq!(post(key, message(stream)).await, Err(IdempotencyConflict));
    }
    assert_eq!(
        machine.act(note(Some(Comments))).await.delivery,
        Some(Delivery::None)
    );
    assert!(matches!(machine.job(false, &[run]).await, Job::Idle {}));
    let queued = machine
        .act(HumanAction::Comment {
            issue_id,
            body: "Also run tests".into(),
            stream: Some(Log),
        })
        .await;
    assert_eq!(queued.delivery, Some(Delivery::Queued));
    assert_eq!(queued.run_id, sent.run_id);
    assert!(
        machine.job(false, &[run]).await
            == Job::Input {
                run_id: run,
                message_id: id(queued.message_id),
                mode: InputMode::Steer,
                body: "Also run tests".into(),
                notices: vec![],
            }
    );
}

#[tokio::test]
async fn worker_receives_current_fields_without_overflowing_history() {
    use akaito_server::product::issues::Priority;
    let (_dir, pool) = database().await;
    let m = Machine::create(&pool).await;
    let issue_id = m.issue().await;
    for n in 0..MAX_RECENT {
        m.act(HumanAction::ThreadComment {
            issue_id,
            stream: None,
            body: format!("note {n}"),
        })
        .await;
    }
    m.act(HumanAction::UpdateIssue {
        issue_id,
        title: Some("Edited".into()),
        body: Some("한".repeat(16384)),
    })
    .await;
    m.act(HumanAction::SetPriority {
        issue_id,
        priority: Priority::Urgent,
    })
    .await;
    m.act(HumanAction::AddLabel {
        issue_id,
        label: "작업".into(),
    })
    .await;
    let related_id = m.issue().await;
    m.act(HumanAction::AddRelation {
        issue_id,
        related_id,
    })
    .await;
    m.start(issue_id).await;
    let job = m.next().await;
    job.validate().unwrap();
    let issue = job.issue.unwrap();
    assert_eq!(issue.title, "Edited");
    assert_eq!(issue.body, "한".repeat(16384));
    assert_eq!(job.recent.len(), MAX_RECENT);
    let meta = job.recent.first().unwrap();
    assert_eq!(meta.role, ActorKind::System);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&meta.text).unwrap(),
        serde_json::json!({"priority":"urgent","labels":["작업"],"related_numbers":[2]})
    );
}
