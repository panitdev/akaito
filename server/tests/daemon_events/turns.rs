use super::*;
use akaito_protocol::Checkout;
use akaito_server::product::runs::{Delivery, mark_running_in, reserve_start_in};

fn started(checkout: Option<Checkout>, native: &str) -> RuntimeEvent {
    RuntimeEvent::TurnStarted {
        native_ref: Some(native.into()),
        history_lost: false,
        can_steer: true,
        checkout,
    }
}

fn checkout(tree: Uuid, base: String) -> Checkout {
    Checkout {
        branch: format!("akaito/{tree}"),
        base_revision: base,
    }
}

pub(super) fn worker_started(tree: Uuid) -> RuntimeEvent {
    started(Some(checkout(tree, "a".repeat(40))), "worker")
}

async fn start(pool: &SqlitePool, ws: &TestWorkspace, issue_id: Uuid) -> Uuid {
    let receipt = action(
        pool,
        ws,
        HumanAction::StartIssue {
            issue_id,
            fresh: false,
        },
    )
    .await;
    receipt.run_id.unwrap().parse().unwrap()
}

async fn admit(pool: &SqlitePool, link: Connection, run: Uuid, launch: bool) {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    link.check(&mut tx).await.unwrap();
    let reserved = reserve_start_in(&mut tx, link.workspace_id, link.daemon_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reserved.run_id, run);
    if launch {
        mark_running_in(&mut tx, link.workspace_id, link.daemon_id, run, [42; 32])
            .await
            .unwrap();
        sqlx::query("UPDATE command SET payload = '{}', acked_at = 3 WHERE id = ?")
            .bind(reserved.command_id.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
}

async fn delivery(pool: &SqlitePool, message: impl ToString) -> Delivery {
    sqlx::query_scalar("SELECT delivery FROM message WHERE id = ?")
        .bind(message.to_string())
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn checkout_is_worker_only_pinned_across_attempts_and_replay_cannot_rewind_a_session() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let tree = team.tree;
    let pinned = checkout(tree, "a".repeat(40));
    for wrong in [
        None,
        Some(checkout(Uuid::new_v4(), "a".repeat(40))),
        Some(checkout(tree, "g".repeat(40))),
        Some(checkout(tree, "0".repeat(64))),
        Some(checkout(tree, "b".repeat(39))),
    ] {
        assert_eq!(
            send(&pool, link, run, 1, &started(wrong, "bad")).await,
            Err(InvalidInput)
        );
    }
    let first = started(Some(pinned.clone()), "first");
    assert_eq!(
        send(&pool, link, team.coordinator_run, 1, &first).await,
        Err(InvalidInput)
    );
    assert_eq!(delivery(&pool, team.origin).await, Delivery::Prompt);
    assert_eq!(send(&pool, link, run, 1, &first).await, Ok((1, false)));
    let progress = RuntimeEvent::TextDelta {
        text: "진행".into(),
    };
    send(&pool, link, run, 2, &progress).await.unwrap();
    let changed = started(Some(pinned.clone()), "replacement");
    for duplicate in [&first, &changed] {
        assert_eq!(
            send(&pool, link, run, 3, duplicate).await,
            Err(InvalidInput)
        );
    }
    assert_eq!(send(&pool, link, run, 1, &first).await, Ok((2, false)));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 2));
    let saved: String = sqlx::query_scalar("SELECT native_ref FROM runtime_session WHERE id = ?")
        .bind(team.session.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, "first");
    send(&pool, link, run, 3, &finished(Outcome::Succeeded))
        .await
        .unwrap();

    let next = start(&pool, &ws, team.issue).await;
    admit(&pool, link, next, true).await;
    let changed = started(Some(checkout(tree, "b".repeat(64))), "changed");
    assert_eq!(
        send(&pool, link, next, 1, &changed).await,
        Err(IdempotencyConflict)
    );
    assert_eq!(state(&pool, next).await, (RunStatus::Running, 0));
    let resumed = started(Some(pinned.clone()), "second");
    send(&pool, link, next, 1, &resumed).await.unwrap();
    assert_eq!(send(&pool, link, run, 1, &first).await, Ok((3, false)));
    let stored: (String, String, String) = sqlx::query_as(
        "SELECT t.branch, t.base_revision, s.native_ref FROM worktree t
         JOIN runtime_session s ON t.workspace_id = s.workspace_id AND t.issue_id = s.issue_id
         WHERE t.id = ? AND s.id = ?",
    )
    .bind(tree.to_string())
    .bind(team.session.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        stored,
        (pinned.branch, pinned.base_revision, "second".into())
    );
}

#[tokio::test]
async fn only_one_human_prompt_at_a_time_and_replay_always_returns_the_current_decision() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.coordinator_run;
    let first = started(None, "home");
    let success = finished(Outcome::Succeeded);
    let chat = || HumanAction::Chat {
        department_id: team.id,
        body: "다음".into(),
    };
    let mut messages = vec![];
    for _ in 0..2 {
        messages.push(action(&pool, &ws, chat()).await.message_id.unwrap());
    }
    sqlx::query("UPDATE message SET delivery = 'steer' WHERE id = ?")
        .bind(&messages[0])
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 1, &success).await, Err(InvalidInput));
    assert_eq!(delivery(&pool, team.origin).await, Delivery::Prompt);
    assert_eq!(delivery(&pool, &messages[0]).await, Delivery::Steer);
    assert_eq!(send(&pool, link, run, 1, &first).await, Ok((1, false)));
    assert_eq!(delivery(&pool, team.origin).await, Delivery::Delivered);
    for (index, message) in messages.iter().enumerate() {
        let seq = index as i64 * 2 + 2;
        for (number, value) in [
            (seq, &success),
            (seq, &success),
            (1, &first),
            (seq + 2, &first),
        ] {
            assert_eq!(send(&pool, link, run, number, value).await, Ok((seq, true)));
        }
        assert_eq!(
            send(&pool, link, run, seq + 1, &success).await,
            Err(InvalidInput)
        );
        assert_eq!(state(&pool, run).await, (RunStatus::Running, seq));
        if index == 0 {
            assert_eq!(delivery(&pool, &messages[1]).await, Delivery::Queued);
        }
        assert_eq!(
            send(&pool, link, run, seq + 1, &first).await,
            Ok((seq + 1, false))
        );
        assert_eq!(delivery(&pool, message).await, Delivery::Prompt);
        // A real start still needs input_ack before the next success.
        assert_eq!(
            send(&pool, link, run, seq + 2, &success).await,
            Err(InvalidInput)
        );
        assert_eq!(state(&pool, run).await, (RunStatus::Running, seq + 1));
        // Simulate input_ack arriving after TurnStarted but before TurnFinished.
        sqlx::query("UPDATE message SET delivery = 'delivered' WHERE id = ?")
            .bind(message)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            send(&pool, link, run, seq, &success).await,
            Ok((seq + 1, false))
        );
    }
    assert_eq!(send(&pool, link, run, 6, &success).await, Ok((6, false)));
    let totals: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM message WHERE kind = 'result'),
                (SELECT count(*) FROM message WHERE kind = 'notice'),
                (SELECT count(*) FROM run_event WHERE turn_continues = 1)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(totals, (1, 0, 2));
}

#[tokio::test]
async fn a_worker_never_consumes_a_home_prompt_and_agent_comments_and_notices_cannot_continue() {
    let (_dir, pool) = database().await;
    let (_, team, link) = fixture(&pool).await;
    let run = team.worker_run;
    let home = team.coordinator_run;
    // Even a misdirected delivery with the same origin belongs to another conversation.
    sqlx::query("UPDATE run SET origin_message_id = ? WHERE id = ?")
        .bind(team.origin.to_string())
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let invalid = sqlx::query("UPDATE message SET delivery_run_id = ? WHERE id = ?")
        .bind(run.to_string())
        .bind(team.origin.to_string())
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        invalid.as_database_error().unwrap().message(),
        "invalid_delivery"
    );
    let first = started(Some(checkout(team.tree, "b".repeat(64))), "worker");
    send(&pool, link, run, 1, &first).await.unwrap();
    assert_eq!(delivery(&pool, team.origin).await, Delivery::Prompt);
    sqlx::query("UPDATE message SET delivery = 'queued' WHERE id = ?")
        .bind(team.origin.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let comment = format!(
        r#"{{"tool":"comment","issue_id":"{}","body":"@개발1 continue"}}"#,
        team.issue
    );
    let credential = RunCredential::on_link(link, run, Sha256::digest(run.as_bytes()).into());
    agent(&pool, &credential, Uuid::new_v4(), comment.as_bytes())
        .await
        .unwrap();
    let success = finished(Outcome::Succeeded);
    assert_eq!(send(&pool, link, run, 2, &success).await, Ok((2, false)));
    assert_eq!(delivery(&pool, team.origin).await, Delivery::Queued);
    // Restore the pending initial prompt for its actual owner.
    sqlx::query("UPDATE message SET delivery = 'prompt' WHERE id = ?")
        .bind(team.origin.to_string())
        .execute(&pool)
        .await
        .unwrap();
    send(&pool, link, home, 1, &started(None, "home"))
        .await
        .unwrap();
    assert_eq!(send(&pool, link, home, 2, &success).await, Ok((2, false)));
    assert_eq!(state(&pool, home).await, (RunStatus::Succeeded, 2));
}

#[tokio::test]
async fn unlaunched_stops_require_sequenced_cancellation_even_before_admission() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let canceled = finished(Outcome::Canceled);
    for (admitted, stop_acked) in [(false, true), (true, false)] {
        let issue = Uuid::new_v4();
        team.add_issue(&pool, &ws, issue, if admitted { 3 } else { 2 })
            .await;
        let run = start(&pool, &ws, issue).await;
        if admitted {
            admit(&pool, link, run, false).await;
        }
        assert_eq!(
            send(&pool, link, run, 1, &canceled).await,
            Err(InvalidInput)
        );
        action(&pool, &ws, HumanAction::StopRun { target_run_id: run }).await;
        if stop_acked {
            sqlx::query("UPDATE command SET acked_at = 3 WHERE kind = 'stop' AND run_id = ?")
                .bind(run.to_string())
                .execute(&pool)
                .await
                .unwrap();
        }
        for value in [
            finished(Outcome::Succeeded),
            finished(Outcome::Failed),
            pending(Uuid::new_v4(), "bad", 1),
        ] {
            assert_eq!(send(&pool, link, run, 1, &value).await, Err(InvalidInput));
        }
        assert_eq!(send(&pool, link, run, 2, &canceled).await, Ok((0, false)));
        assert_eq!(state(&pool, run).await, (RunStatus::Canceling, 0));
        assert_eq!(send(&pool, link, run, 1, &canceled).await, Ok((1, false)));
        assert_eq!(state(&pool, run).await, (RunStatus::Canceled, 1));
    }
}

#[tokio::test]
async fn a_start_button_attempt_cannot_finish_successfully_before_its_checkout_is_bound() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let issue = Uuid::new_v4();
    team.add_issue(&pool, &ws, issue, 2).await;
    let run = start(&pool, &ws, issue).await;
    admit(&pool, link, run, true).await;
    let success = finished(Outcome::Succeeded);
    assert_eq!(send(&pool, link, run, 1, &success).await, Err(InvalidInput));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 0));
    let tree: String = sqlx::query_scalar(
        "SELECT t.id FROM run r
         JOIN worktree t ON t.workspace_id = r.workspace_id AND t.id = r.worktree_id
         JOIN runtime_session s ON s.workspace_id = r.workspace_id AND s.id = r.session_id
         WHERE r.id = ? AND r.origin_message_id IS NULL AND t.branch IS NULL
           AND t.base_revision IS NULL AND s.native_ref IS NULL
           AND NOT EXISTS (SELECT 1 FROM message WHERE run_id = r.id OR source_run_id = r.id)",
    )
    .bind(run.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    let pending_user = action(
        &pool,
        &ws,
        HumanAction::Comment {
            stream: None,
            issue_id: issue,
            body: "next".into(),
        },
    )
    .await
    .message_id
    .unwrap();
    let progress = RuntimeEvent::TextDelta {
        text: "opening".into(),
    };
    assert_eq!(send(&pool, link, run, 1, &progress).await, Ok((1, false)));
    assert_eq!(send(&pool, link, run, 2, &success).await, Err(InvalidInput));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 1));
    assert_eq!(delivery(&pool, &pending_user).await, Delivery::Queued);
    let valid = worker_started(tree.parse().unwrap());
    send(&pool, link, run, 2, &valid).await.unwrap();
    assert_eq!(send(&pool, link, run, 3, &success).await, Ok((3, true)));
    assert_eq!(delivery(&pool, pending_user).await, Delivery::Prompt);
}

#[tokio::test]
async fn acknowledged_follow_up_input_alone_never_opens_the_next_turn() {
    let (_dir, pool) = database().await;
    let (ws, team, link) = fixture(&pool).await;
    let run = team.coordinator_run;
    let chat = || HumanAction::Chat {
        department_id: team.id,
        body: "next".into(),
    };
    let accepted = action(&pool, &ws, chat()).await.message_id.unwrap();
    let queued = action(&pool, &ws, chat()).await.message_id.unwrap();
    let success = finished(Outcome::Succeeded);
    send(&pool, link, run, 1, &started(None, "home"))
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 2, &success).await, Ok((2, true)));
    assert_eq!(delivery(&pool, &accepted).await, Delivery::Prompt);
    sqlx::query("UPDATE message SET delivery = 'delivered' WHERE id = ?")
        .bind(&accepted)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 3, &success).await, Err(InvalidInput));
    assert_eq!(send(&pool, link, run, 2, &success).await, Ok((2, true)));
    let progress = RuntimeEvent::Usage {
        input_tokens: 7,
        output_tokens: 1,
    };
    send(&pool, link, run, 3, &progress).await.unwrap();
    assert_eq!(send(&pool, link, run, 4, &success).await, Err(InvalidInput));
    assert_eq!(state(&pool, run).await, (RunStatus::Running, 3));
    assert_eq!(delivery(&pool, &accepted).await, Delivery::Delivered);
    assert_eq!(delivery(&pool, &queued).await, Delivery::Queued);
    send(&pool, link, run, 4, &started(None, "home"))
        .await
        .unwrap();
    assert_eq!(send(&pool, link, run, 5, &success).await, Ok((5, true)));
    assert_eq!(delivery(&pool, queued).await, Delivery::Prompt);
}
