pub mod support;

use akaito_server::product::{
    ErrorCode::{
        self, Forbidden, IdempotencyConflict, Internal, InvalidInput, IssueLimitReached, NotFound,
        RunActive, RunUnknown, Unauthorized,
    },
    HumanAction, Receipt, Tool,
    departments::{DepartmentSettings, Runtime},
    issues::{
        IssueStatus::{Canceled, Done, InProgress, InReview, Open},
        MessageStream,
    },
    runs::{Delivery, RunStatus, finish_run},
    scope::{Authorized, RunCredential, Scope},
    views::{ActorKind, IssueDetail, MentionKind, MessageKind, ThreadQuery},
};
use pyratite::IdentityId;
use sqlx::SqlitePool;
use support::{Team, TestWorkspace, database};
use uuid::Uuid;

const THREAD: ThreadQuery = ThreadQuery {
    stream: None,
    messages_before: None,
    attempts_before: None,
    activity_before: None,
};

fn id(value: &Option<String>) -> Uuid {
    value.as_ref().unwrap().parse().unwrap()
}

fn chat(department_id: Uuid, body: &str) -> HumanAction {
    HumanAction::Chat {
        department_id,
        body: body.into(),
    }
}

fn open(department_id: Uuid, origin_message_id: Option<Uuid>) -> HumanAction {
    HumanAction::CreateIssue {
        department_id,
        title: "새 작업".into(),
        body: String::new(),
        origin_message_id,
    }
}

fn start(issue_id: Uuid, fresh: bool) -> HumanAction {
    HumanAction::StartIssue { issue_id, fresh }
}

fn comment(issue_id: Uuid, body: &str) -> HumanAction {
    HumanAction::Comment {
        stream: None,
        issue_id,
        body: body.into(),
    }
}

fn create() -> Tool {
    Tool::CreateIssue {
        title: "Retry on disconnect".into(),
        body: "Keep the journal".into(),
    }
}

impl TestWorkspace {
    async fn human(
        &self,
        pool: &SqlitePool,
        key: Uuid,
        action: HumanAction,
    ) -> Result<Receipt, ErrorCode> {
        akaito_server::product::dispatch::human(pool, self.identity, self.workspace_id, key, action)
            .await
    }

    async fn owner(&self, pool: &SqlitePool) -> Scope {
        Scope::owner_read(pool, self.identity, self.workspace_id)
            .await
            .unwrap()
    }

    async fn issue(&self, pool: &SqlitePool, issue: Uuid) -> IssueDetail {
        self.owner(pool)
            .await
            .issue_detail(issue, THREAD)
            .await
            .unwrap()
    }

    async fn finish(&self, pool: &SqlitePool, run: Uuid, status: RunStatus) {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        finish_run(
            &mut tx,
            self.workspace_id,
            self.daemon_id,
            run,
            status,
            None,
            "@개발1 @Tansy @한별",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
}

async fn agent(
    pool: &SqlitePool,
    credential: &RunCredential,
    key: Uuid,
    tool: Tool,
) -> Result<Receipt, ErrorCode> {
    use akaito_server::product::dispatch::{self, ToolReply};
    let payload = serde_json::to_vec(&tool).unwrap();
    let ToolReply::Receipt(receipt) = dispatch::agent(pool, credential, key, &payload).await?
    else {
        panic!("expected a mutation receipt");
    };
    Ok(receipt)
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn home_and_issue_have_separate_turns_with_attributed_messages_statuses_and_notices() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let human = |action| ws.human(&pool, Uuid::new_v4(), action);
    let department = human(HumanAction::CreateDepartment {
        settings: DepartmentSettings {
            name: "개발".into(),
            coordinator: None,
            coordinator_name: Some("한별".into()),
            repository_id: ws.repository_id,
            runtime: Runtime::Fake,
            run_limit: 1.try_into().unwrap(),
        },
    })
    .await
    .unwrap();
    let department_id = department.department_id.parse().unwrap();
    let first = human(chat(department_id, "  @개발 연결을 고쳐 주세요.\n"))
        .await
        .unwrap();
    assert_eq!(first.delivery, Some(Delivery::Prompt));
    assert!(first.issue_id.is_none());
    let parent = id(&first.run_id);
    let coordinator = ws.activate(&pool, parent, [1; 32]).await;
    let lead = |tool| agent(&pool, &coordinator, Uuid::new_v4(), tool);
    let opened = lead(create()).await.unwrap();
    let issue_id = id(&opened.issue_id);
    let detail = ws.issue(&pool, issue_id).await;
    let owner_id = ws.actor_id.to_string();
    let coordinator_id = detail.issue.opened_by.id;
    assert_eq!(detail.issue.opened_by.name, "한별");
    assert_eq!(detail.issue.opened_by.kind, ActorKind::Coordinator);
    assert_eq!(detail.issue.initiated_by.id, owner_id);
    assert_eq!(detail.issue.department_id, first.department_id);
    assert_eq!(detail.issue.run_id, first.run_id);
    assert_eq!(detail.issue.origin_message_id, first.message_id);
    assert_eq!(detail.issue.number, 1);
    assert_eq!(detail.issue.status, Open);
    assert_eq!(detail.issue.title, "Retry on disconnect");
    assert_eq!(detail.body, "Keep the journal");
    assert!(detail.issue.worker.is_none());
    assert!(detail.thread.messages.items.is_empty());
    assert!(detail.thread.attempts.items.is_empty());

    let started = lead(Tool::StartIssue { issue_id }).await.unwrap();
    let child = id(&started.run_id);
    let worker = ws.activate(&pool, child, [2; 32]).await;
    let work = |tool| agent(&pool, &worker, Uuid::new_v4(), tool);
    let follow_up = human(chat(department_id, "One more thing")).await.unwrap();
    assert_eq!(follow_up.delivery, Some(Delivery::Queued));
    assert_eq!(follow_up.run_id, first.run_id);
    let next = human(open(department_id, Some(id(&follow_up.message_id))))
        .await
        .unwrap();
    let next = ws.issue(&pool, id(&next.issue_id)).await;
    assert_eq!(next.issue.opened_by.id, owner_id);
    assert_eq!(next.issue.initiated_by.id, owner_id);
    assert!(next.issue.run_id.is_none());
    assert_eq!(next.issue.origin_message_id, follow_up.message_id);
    assert_eq!(next.issue.status, Open);
    assert_eq!(next.issue.number, 2);
    assert!(next.body.is_empty());
    let from_human = human(comment(issue_id, "Test offline")).await.unwrap();
    let from_lead = lead(Tool::Comment {
        issue_id,
        body: "@개발 고쳐 주세요".into(),
    })
    .await
    .unwrap();
    let from_worker = work(Tool::Comment {
        issue_id,
        body: "@한별 준비됐어요".into(),
    })
    .await
    .unwrap();
    assert_eq!(from_human.delivery, Some(Delivery::Queued));
    assert_eq!(from_human.run_id, started.run_id);
    for response in [&from_lead, &from_worker] {
        assert_eq!(response.delivery, Some(Delivery::None));
        assert!(response.run_id.is_none());
    }

    let review = Tool::RequestReview { issue_id };
    let review_key = Uuid::new_v4();
    let accepted = agent(&pool, &worker, review_key, review).await.unwrap();
    assert_eq!(ws.issue(&pool, issue_id).await.issue.status, InReview);
    let before = count(&pool, "SELECT count(*) FROM activity").await;
    assert_eq!(human(start(issue_id, false)).await.unwrap(), started);
    assert_eq!(lead(Tool::StartIssue { issue_id }).await.unwrap(), started);
    assert_eq!(count(&pool, "SELECT count(*) FROM activity").await, before);
    assert_eq!(ws.issue(&pool, issue_id).await.issue.status, InReview);
    lead(Tool::SetStatus {
        issue_id,
        status: Done,
    })
    .await
    .unwrap();
    assert_eq!(work(Tool::RequestReview { issue_id }).await, Err(Forbidden));
    assert_eq!(
        agent(&pool, &worker, review_key, Tool::RequestReview { issue_id })
            .await
            .unwrap(),
        accepted
    );
    assert_eq!(ws.issue(&pool, issue_id).await.issue.status, Done);
    human(HumanAction::SetStatus {
        issue_id,
        status: Canceled,
    })
    .await
    .unwrap();
    assert_eq!(work(Tool::RequestReview { issue_id }).await, Err(Forbidden));

    ws.finish(&pool, parent, RunStatus::Succeeded).await;
    ws.finish(&pool, child, RunStatus::Succeeded).await;
    let detail = ws.issue(&pool, issue_id).await;
    let worker_id = detail.issue.worker.unwrap().id;
    assert_eq!(detail.issue.status, Canceled);
    let attempts = detail.thread.attempts.items;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].actor.id, worker_id);
    assert_eq!(attempts[0].parent_run_id, first.run_id);
    assert_eq!(attempts[0].origin_message_id, first.message_id);
    assert_eq!(attempts[0].initiated_by.id, owner_id);
    let comments = detail.thread.messages.items;
    assert_eq!(comments.len(), 4);
    for (message, author, caller, response) in [
        (&comments[0], &owner_id, &None, &from_human),
        (&comments[1], &coordinator_id, &first.run_id, &from_lead),
        (&comments[2], &worker_id, &started.run_id, &from_worker),
    ] {
        assert_eq!(message.kind, MessageKind::Comment);
        assert_eq!(&message.actor.id, author);
        assert_eq!(&message.run_id, caller);
        assert_eq!(message.initiated_by.id, owner_id);
        assert_eq!(Some(&message.id), response.message_id.as_ref());
        assert_eq!(
            message.delivery,
            if author == &owner_id {
                Delivery::Missed
            } else {
                Delivery::None
            }
        );
        assert_eq!(message.delivery_run_id, response.run_id);
    }
    assert_eq!(comments[1].mentions[0].kind, MentionKind::Department);
    assert_eq!(comments[2].mentions[0].kind, MentionKind::Coordinator);
    assert_eq!(comments[3].kind, MessageKind::Result);
    assert_eq!(comments[3].actor.id, worker_id);
    assert_eq!(comments[3].delivery, Delivery::None);
    let activity = detail.thread.activity.items;
    assert!(
        activity
            .iter()
            .all(|event| event.initiated_by.id == owner_id)
    );
    for event in &activity[..4] {
        assert_eq!(event.actor.id, coordinator_id);
        assert_eq!(event.run_id, first.run_id);
    }
    assert_eq!(activity[0].action, "issue_opened");
    assert_eq!(activity[1].action, "worker_assigned");
    assert_eq!(activity[2].action, "run_queued");
    assert_eq!(activity[2].after, started.run_id);
    let changes: Vec<_> = activity
        .iter()
        .filter(|a| a.action == "status_changed")
        .map(|a| {
            (
                &a.actor.id,
                &a.run_id,
                a.before.as_deref(),
                a.after.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        changes,
        [
            (
                &coordinator_id,
                &first.run_id,
                Some("open"),
                Some("in_progress")
            ),
            (
                &worker_id,
                &started.run_id,
                Some("in_progress"),
                Some("in_review")
            ),
            (
                &coordinator_id,
                &first.run_id,
                Some("in_review"),
                Some("done")
            ),
            (&owner_id, &None, Some("done"), Some("canceled")),
        ]
    );
    let home = ws
        .owner(&pool)
        .await
        .department_detail(department_id, THREAD)
        .await
        .unwrap()
        .thread;
    assert_eq!(home.attempts.items.len(), 1);
    assert_eq!(home.attempts.items[0].origin_message_id, first.message_id);
    let messages = home.messages.items;
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0].body, "  @개발 연결을 고쳐 주세요.\n");
    assert_eq!(messages[0].mentions[0].actor_id, coordinator_id);
    assert_eq!(messages[0].delivery, Delivery::Missed);
    assert_eq!(messages[1].delivery, Delivery::Missed);
    for message in &messages[..2] {
        assert_eq!(message.actor.id, owner_id);
        assert!(message.run_id.is_none());
        assert_eq!(message.delivery_run_id, first.run_id);
    }
    assert_eq!(messages[2].kind, MessageKind::Result);
    assert_eq!(messages[3].kind, MessageKind::Notice);
    assert_eq!(messages[3].actor.kind, ActorKind::System);
    assert_eq!(messages[3].source_run_id, started.run_id);
    assert_eq!(messages[3].linked_issue_id, opened.issue_id);
    assert_eq!(messages[3].delivery, Delivery::None);
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 2);
    assert_eq!(count(&pool, "SELECT count(*) FROM conversation").await, 3);
}

#[tokio::test]
async fn concurrent_button_mentions_and_coordinator_start_converge_even_on_late_replay() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let opened = ws
        .human(&pool, Uuid::new_v4(), open(team.id, None))
        .await
        .unwrap();
    let issue_id = id(&opened.issue_id);
    let button_key = Uuid::new_v4();
    let second_key = Uuid::new_v4();
    let mention_key = Uuid::new_v4();
    let tool_key = Uuid::new_v4();
    let button = |key| ws.human(&pool, key, start(issue_id, false));
    let mention = || ws.human(&pool, mention_key, comment(issue_id, "🦉 @개발1 부탁해요"));
    let delegate = || {
        agent(
            &pool,
            &team.coordinator,
            tool_key,
            Tool::StartIssue { issue_id },
        )
    };
    let (a, b, c, d, e, f, g) = tokio::join!(
        button(button_key),
        button(second_key),
        button(button_key),
        mention(),
        mention(),
        delegate(),
        delegate()
    );
    let started = a.unwrap();
    let posted = d.unwrap();
    for other in [b, c, f, g] {
        assert_eq!(other.unwrap(), started);
    }
    assert_eq!(e.unwrap(), posted);
    assert_eq!(started.run_id, posted.run_id);
    assert_eq!(count(&pool, "SELECT count(*) FROM action_receipt").await, 5);
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 1);
    let detail = ws.issue(&pool, issue_id).await;
    assert_eq!(detail.issue.status, InProgress);
    assert_eq!(detail.thread.messages.items.len(), 1);
    assert_eq!(detail.thread.attempts.items.len(), 1);
    let attempt = &detail.thread.attempts.items[0];
    let message = &detail.thread.messages.items[0];
    assert_eq!(Some(&attempt.id), started.run_id.as_ref());
    assert_eq!(attempt.actor.id, detail.issue.worker.unwrap().id);
    assert_eq!(attempt.initiated_by.id, ws.actor_id.to_string());
    assert_eq!(message.delivery_run_id, started.run_id);
    assert_eq!(Some(message.delivery), posted.delivery);
    assert_eq!(
        message.mentions[0].actor_id,
        team.coordinator_id.to_string()
    );
    let caller = if attempt.parent_run_id.is_some() {
        assert_eq!(id(&attempt.parent_run_id), team.coordinator_run);
        assert_eq!(id(&attempt.origin_message_id), team.origin);
        assert_eq!(message.delivery, Delivery::Queued);
        team.coordinator_id
    } else {
        if message.delivery == Delivery::Prompt {
            assert_eq!(attempt.origin_message_id, posted.message_id);
        } else {
            assert_eq!(message.delivery, Delivery::Queued);
            assert!(attempt.origin_message_id.is_none());
        }
        ws.actor_id
    };
    for action in ["worker_assigned", "run_queued", "status_changed"] {
        let entries: Vec<_> = detail
            .thread
            .activity
            .items
            .iter()
            .filter(|a| a.action == action)
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].actor.id, caller.to_string());
        assert_eq!(entries[0].run_id, attempt.parent_run_id);
    }
    let run = id(&started.run_id);
    ws.activate(&pool, run, [3; 32]).await;
    ws.finish(&pool, run, RunStatus::Succeeded).await;
    ws.human(
        &pool,
        Uuid::new_v4(),
        HumanAction::SetStatus {
            issue_id,
            status: Done,
        },
    )
    .await
    .unwrap();
    assert_eq!(button(button_key).await.unwrap(), started);
    assert_eq!(button(second_key).await.unwrap(), started);
    assert_eq!(delegate().await.unwrap(), started);
    assert_eq!(mention().await.unwrap(), posted);
    assert_eq!(
        ws.human(&pool, mention_key, comment(issue_id, "Changed @개발1"))
            .await,
        Err(IdempotencyConflict)
    );
    let after = ws.issue(&pool, issue_id).await;
    assert_eq!(after.issue.status, Done);
    assert_eq!(after.thread.messages.items.len(), 2);
    assert_eq!(after.thread.attempts.items.len(), 1);
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 1);
}

#[tokio::test]
async fn idle_mentions_require_a_human_and_match_the_current_issue_in_its_department() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let _other = Team::create(&pool, &ws, 2).await;
    let human = |action| ws.human(&pool, Uuid::new_v4(), action);
    let issue_id = id(&human(open(team.id, None)).await.unwrap().issue_id);
    sqlx::query(
        "UPDATE actor SET name = '한별', name_key = '한별', name_overridden = 1 WHERE id = ?",
    )
    .bind(team.coordinator_id.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let posted = agent(
        &pool,
        &team.coordinator,
        Uuid::new_v4(),
        Tool::Comment {
            issue_id,
            body: "@한별 @개발1".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(posted.delivery, Some(Delivery::None));
    for body in ["memo", "a@개발1.com", "@Tansy", "@개발2", "@한별123"] {
        let posted = human(comment(issue_id, body)).await.unwrap();
        assert_eq!(posted.delivery, Some(Delivery::None));
        assert!(posted.run_id.is_none());
    }
    let idle = ws.issue(&pool, issue_id).await;
    assert!(idle.issue.worker.is_none());
    assert!(idle.thread.attempts.items.is_empty());
    assert_eq!(idle.thread.messages.items[0].mentions.len(), 2);
    let mut worker = None;
    for body in ["@개발1 도와주세요", "@한별", "@juniper"] {
        let posted = human(comment(issue_id, body)).await.unwrap();
        assert_eq!(posted.delivery, Some(Delivery::Prompt));
        let detail = ws.issue(&pool, issue_id).await;
        let attempt = detail.issue.latest_run.unwrap();
        assert_eq!(attempt.origin_message_id, posted.message_id);
        assert_eq!(Some(attempt.id), posted.run_id);
        assert!(attempt.parent_run_id.is_none());
        let user = detail.thread.messages.items.last().unwrap();
        assert_eq!(user.delivery, Delivery::Prompt);
        assert_eq!(user.delivery_run_id, posted.run_id);
        assert_eq!(user.mentions.len(), 1);
        assert_eq!(
            worker.get_or_insert_with(|| attempt.actor.id.clone()),
            &attempt.actor.id
        );
        let run = id(&posted.run_id);
        ws.activate(&pool, run, [4; 32]).await;
        ws.finish(&pool, run, RunStatus::Failed).await;
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 3);

    let activity_comment = |body: &str| HumanAction::Comment {
        issue_id,
        body: body.into(),
        stream: Some(MessageStream::Comments),
    };
    let memo = human(activity_comment("memo")).await.unwrap();
    assert_eq!(memo.delivery, Some(Delivery::None));
    let addressed = human(activity_comment("@Juniper continue")).await.unwrap();
    assert_eq!(addressed.delivery, Some(Delivery::Prompt));
    let detail = ws.issue(&pool, issue_id).await;
    let message = detail.thread.messages.items.last().unwrap();
    assert_eq!(message.stream, MessageStream::Comments);
    assert_eq!(message.mentions[0].actor_id, worker.unwrap());
    assert_eq!(message.delivery_run_id, addressed.run_id);
}

#[tokio::test]
async fn stop_and_unknown_hold_the_checkout_until_proven_exit_and_a_new_human_action() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let human = |action| ws.human(&pool, Uuid::new_v4(), action);
    let issue_id = team.issue;
    let delegate = || {
        agent(
            &pool,
            &team.coordinator,
            Uuid::new_v4(),
            Tool::StartIssue { issue_id },
        )
    };
    human(HumanAction::SetStatus {
        issue_id,
        status: InReview,
    })
    .await
    .unwrap();
    for target_run_id in [team.worker_run, team.coordinator_run] {
        human(HumanAction::StopRun { target_run_id }).await.unwrap();
    }
    assert_eq!(
        id(&human(start(issue_id, false)).await.unwrap().run_id),
        team.worker_run
    );
    assert_eq!(human(start(issue_id, true)).await, Err(RunActive));
    for status in [RunStatus::Canceling, RunStatus::Unknown] {
        if status == RunStatus::Unknown {
            for run in [team.worker_run, team.coordinator_run] {
                ws.finish(&pool, run, status).await;
            }
            for fresh in [false, true] {
                assert_eq!(human(start(issue_id, fresh)).await, Err(RunUnknown));
            }
        }
        for action in [
            comment(issue_id, "@Tansy"),
            chat(team.id, "@개발1"),
            HumanAction::Comment {
                issue_id,
                body: "continue".into(),
                stream: Some(MessageStream::Log),
            },
        ] {
            let response = human(action).await.unwrap();
            assert_eq!(response.delivery, Some(Delivery::None));
            assert!(response.run_id.is_none());
        }
        let detail = ws.issue(&pool, issue_id).await;
        assert_eq!(detail.issue.status, InReview);
        assert_eq!(detail.issue.worker.unwrap().id, team.worker_id.to_string());
        assert_eq!(detail.issue.latest_run.unwrap().status, status);
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM message WHERE body LIKE '@%' AND delivery = 'none' AND delivery_run_id IS NULL").await, 4);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM command WHERE kind = 'start'").await,
        0
    );

    ws.finish(&pool, team.coordinator_run, RunStatus::Canceled)
        .await;
    let parent = human(chat(team.id, "Try again")).await.unwrap();
    let lead = ws.activate(&pool, id(&parent.run_id), [5; 32]).await;
    assert_eq!(delegate().await, Err(Unauthorized));
    let new_delegate = || agent(&pool, &lead, Uuid::new_v4(), Tool::StartIssue { issue_id });
    assert_eq!(new_delegate().await, Err(RunUnknown));
    ws.finish(&pool, team.worker_run, RunStatus::Interrupted)
        .await;
    assert_eq!(new_delegate().await, Err(Forbidden));
    let retry = human(start(issue_id, false)).await.unwrap();
    let run = id(&retry.run_id);
    let binding = |run: Uuid| {
        sqlx::query_as::<_, (String, String, String)>(
            "SELECT actor_id, session_id, worktree_id FROM run WHERE id = ?",
        )
        .bind(run.to_string())
        .fetch_one(&pool)
    };
    let (actor, session, tree) = binding(run).await.unwrap();
    assert_eq!(actor, team.worker_id.to_string());
    assert_eq!(session, team.session.to_string());
    assert_eq!(tree, team.tree.to_string());
    let old = ws.activate(&pool, run, [6; 32]).await;
    assert_eq!(human(start(issue_id, true)).await, Err(RunActive));
    ws.finish(&pool, run, RunStatus::Failed).await;
    let fresh_key = Uuid::new_v4();
    let fresh = || ws.human(&pool, fresh_key, start(issue_id, true));
    let replacement = fresh().await.unwrap();
    let new_run = id(&replacement.run_id);
    let (new_actor, new_session, new_tree) = binding(new_run).await.unwrap();
    assert_ne!(new_actor, actor);
    assert_ne!(new_session, session);
    assert_eq!(new_tree, tree);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM actor WHERE retired_at IS NOT NULL"
        )
        .await,
        1
    );
    assert_eq!(
        agent(
            &pool,
            &old,
            Uuid::new_v4(),
            Tool::RequestReview { issue_id }
        )
        .await,
        Err(Unauthorized)
    );
    ws.activate(&pool, new_run, [7; 32]).await;
    ws.finish(&pool, new_run, RunStatus::Succeeded).await;
    assert_eq!(fresh().await.unwrap(), replacement);
    let retired = human(comment(issue_id, "@Tansy")).await.unwrap();
    assert_eq!(retired.delivery, Some(Delivery::None));
    let detail = ws.issue(&pool, issue_id).await;
    assert_eq!(detail.thread.attempts.items.len(), 3);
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
    assert_eq!(detail.issue.worker.unwrap().id, new_actor);
}

#[tokio::test]
async fn coordinator_creation_quota_serializes_concurrent_calls_and_resets_per_run() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let keys: [Uuid; 8] = std::array::from_fn(|_| Uuid::new_v4());
    let submit = |i| agent(&pool, &team.coordinator, keys[i], create());
    let (a, b, c, d, e, f, g, h) = tokio::join!(
        submit(0),
        submit(1),
        submit(2),
        submit(3),
        submit(4),
        submit(5),
        submit(6),
        submit(7)
    );
    let mut numbers = Vec::new();
    let mut fifth = None;
    for (key, result) in keys.into_iter().zip([a, b, c, d, e, f, g, h]) {
        match result {
            Ok(receipt) => {
                let issue = ws.issue(&pool, id(&receipt.issue_id)).await.issue;
                assert_eq!(issue.opened_by.id, team.coordinator_id.to_string());
                assert_eq!(id(&issue.run_id), team.coordinator_run);
                assert_eq!(id(&issue.origin_message_id), team.origin);
                numbers.push(issue.number);
                // The fixture already contains the human's issue #1.
                if issue.number == 6 {
                    fifth = Some((key, receipt));
                }
            }
            Err(error) => assert_eq!(error, IssueLimitReached),
        }
    }
    numbers.sort_unstable();
    assert_eq!(numbers, [2, 3, 4, 5, 6]);
    let (key, receipt) = fifth.unwrap();
    assert_eq!(
        agent(&pool, &team.coordinator, key, create())
            .await
            .unwrap(),
        receipt
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM conversation WHERE kind = 'issue'"
        )
        .await,
        6
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM activity WHERE action = 'issue_opened'"
        )
        .await,
        5
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM action_receipt").await, 5);
    ws.finish(&pool, team.coordinator_run, RunStatus::Succeeded)
        .await;
    assert_eq!(
        agent(&pool, &team.coordinator, key, create()).await,
        Err(Unauthorized)
    );
    let next = ws
        .human(&pool, Uuid::new_v4(), chat(team.id, "Next batch"))
        .await
        .unwrap();
    let new_run = ws.activate(&pool, id(&next.run_id), [8; 32]).await;
    for (offset, key) in std::iter::once(key)
        .chain(keys.into_iter().filter(|k| *k != key))
        .take(5)
        .enumerate()
    {
        let created = agent(&pool, &new_run, key, create()).await.unwrap();
        assert_ne!(created.issue_id, receipt.issue_id);
        let issue = ws.issue(&pool, id(&created.issue_id)).await.issue;
        assert_eq!(issue.number, 7 + offset as i64);
        assert_eq!(issue.opened_by.id, team.coordinator_id.to_string());
        assert_eq!(issue.run_id, next.run_id);
        assert_eq!(issue.origin_message_id, next.message_id);
    }
    assert_eq!(
        agent(&pool, &new_run, Uuid::new_v4(), create()).await,
        Err(IssueLimitReached)
    );
    let other = Team::create(&pool, &ws, 2).await;
    let separate = ws
        .human(&pool, Uuid::new_v4(), open(other.id, None))
        .await
        .unwrap();
    assert_eq!(
        ws.issue(&pool, id(&separate.issue_id)).await.issue.number,
        2
    );
}

#[tokio::test]
async fn unauthorized_and_out_of_scope_writes_commit_nothing() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let adjacent = Team::create(&pool, &ws, 2).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let foreign = Team::create(&pool, &other, 3).await;
    let issue_id = team.issue;
    let human = |action| ws.human(&pool, Uuid::new_v4(), action);
    let work = |tool| agent(&pool, &team.worker, Uuid::new_v4(), tool);
    let lead = |tool| agent(&pool, &team.coordinator, Uuid::new_v4(), tool);
    for tool in [
        create(),
        Tool::StartIssue { issue_id },
        Tool::SetStatus {
            issue_id,
            status: InReview,
        },
        Tool::SetStatus {
            issue_id,
            status: Canceled,
        },
        Tool::SetStatus {
            issue_id,
            status: Done,
        },
    ] {
        assert_eq!(work(tool).await, Err(Forbidden));
    }
    assert_eq!(lead(Tool::RequestReview { issue_id }).await, Err(Forbidden));
    for target in [&adjacent, &foreign] {
        assert_eq!(
            human(open(team.id, Some(target.origin))).await,
            Err(NotFound)
        );
        let issue_id = target.issue;
        assert_eq!(work(Tool::RequestReview { issue_id }).await, Err(NotFound));
        for tool in [
            Tool::StartIssue { issue_id },
            Tool::SetStatus {
                issue_id,
                status: Done,
            },
            Tool::Comment {
                issue_id,
                body: "@개발1".into(),
            },
        ] {
            assert_eq!(lead(tool).await, Err(NotFound));
        }
    }
    for action in [
        chat(foreign.id, "Hi"),
        open(foreign.id, None),
        start(foreign.issue, true),
        comment(foreign.issue, "@개발3"),
        HumanAction::SetStatus {
            issue_id: foreign.issue,
            status: Canceled,
        },
    ] {
        assert_eq!(human(action).await, Err(NotFound));
    }
    let sibling = Uuid::new_v4();
    team.add_issue(&pool, &ws, sibling, 2).await;
    assert_eq!(
        work(Tool::Comment {
            issue_id: sibling,
            body: "@개발1".into()
        })
        .await,
        Err(NotFound)
    );
    assert_eq!(
        work(Tool::RequestReview { issue_id: sibling }).await,
        Err(NotFound)
    );

    // Also guard the operation boundary when the trusted caller already
    // holds a valid scope for a different tool or issue.
    let Authorized::Execute(mut scope) = Scope::agent(
        &pool,
        &team.worker,
        Uuid::new_v4(),
        &Tool::RequestReview { issue_id },
    )
    .await
    .unwrap() else {
        panic!("unexpected replay")
    };
    assert_eq!(scope.create_issue(None, "New", "").await, Err(Forbidden));
    assert_eq!(scope.start_issue(issue_id, false).await, Err(Forbidden));
    assert_eq!(scope.chat(team.id, "Hi").await, Err(Forbidden));
    assert_eq!(scope.set_status(issue_id, Done).await, Err(Forbidden));
    assert_eq!(
        scope.comment(sibling, "Hi", None, false).await,
        Err(NotFound)
    );
    assert_eq!(scope.request_review(sibling).await, Err(NotFound));
    drop(scope);
    let Authorized::Execute(mut scope) = Scope::agent(
        &pool,
        &team.coordinator,
        Uuid::new_v4(),
        &Tool::StartIssue { issue_id },
    )
    .await
    .unwrap() else {
        panic!("unexpected replay")
    };
    assert_eq!(scope.start_issue(issue_id, true).await, Err(Forbidden));
    assert_eq!(scope.set_status(adjacent.issue, Done).await, Err(NotFound));
    assert_eq!(
        scope.comment(adjacent.issue, "Hi", None, false).await,
        Err(NotFound)
    );
    assert_eq!(
        scope.create_issue(Some(adjacent.id), "Test", "").await,
        Err(Forbidden)
    );
    drop(scope);
    assert_eq!(count(&pool, "SELECT count(*) FROM issue").await, 4);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM issue WHERE status <> 'open'").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM message").await, 3);
    for table in ["activity", "action_receipt", "command"] {
        assert_eq!(
            count(&pool, &format!("SELECT count(*) FROM {table}")).await,
            0
        );
    }
}

#[tokio::test]
async fn mention_limit_command_and_receipt_failures_roll_back_the_entire_start() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let opened = ws
        .human(&pool, Uuid::new_v4(), open(team.id, None))
        .await
        .unwrap();
    let issue_id = id(&opened.issue_id);
    let over = "@개발1 ".repeat(65);
    for action in [chat(team.id, &over), comment(issue_id, &over)] {
        assert_eq!(
            ws.human(&pool, Uuid::new_v4(), action).await,
            Err(InvalidInput)
        );
    }
    for credential in [&team.worker, &team.coordinator] {
        let tool = Tool::Comment {
            issue_id: team.issue,
            body: over.clone(),
        };
        assert_eq!(
            agent(&pool, credential, Uuid::new_v4(), tool).await,
            Err(InvalidInput)
        );
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM message").await, 1);
    assert_eq!(count(&pool, "SELECT count(*) FROM action_receipt").await, 1);
    ws.finish(&pool, team.worker_run, RunStatus::Succeeded)
        .await;
    ws.finish(&pool, team.coordinator_run, RunStatus::Succeeded)
        .await;
    sqlx::query(
        "CREATE TRIGGER fail_start BEFORE INSERT ON command WHEN NEW.kind = 'start'
         BEGIN SELECT RAISE(ABORT, 'failed command'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    let key = Uuid::new_v4();
    let limit = "@개발1 ".repeat(64);
    let post = || ws.human(&pool, key, comment(issue_id, &limit));
    assert_eq!(post().await, Err(Internal));
    for action in [
        chat(team.id, &limit),
        start(issue_id, false),
        start(team.issue, true),
    ] {
        assert_eq!(ws.human(&pool, Uuid::new_v4(), action).await, Err(Internal));
    }
    let assert_rolled_back = || async {
        for (table, expected) in [
            ("actor", 4),
            ("worktree", 1),
            ("runtime_session", 2),
            ("run", 2),
            ("command", 0),
            ("message", 4),
            ("activity", 3),
            ("action_receipt", 1),
        ] {
            assert_eq!(
                count(&pool, &format!("SELECT count(*) FROM {table}")).await,
                expected,
                "{table}"
            );
        }
        assert_eq!(
            count(
                &pool,
                "SELECT count(*) FROM actor WHERE retired_at IS NOT NULL"
            )
            .await,
            0
        );
        assert_eq!(count(&pool, "SELECT count(*) FROM message m JOIN message_mention n ON n.message_id = m.id WHERE m.kind = 'comment'").await, 0);
        let idle = ws.issue(&pool, issue_id).await;
        assert!(idle.issue.worker.is_none());
        assert_eq!(idle.issue.status, Open);
        assert_eq!(idle.thread.activity.items.len(), 1);
        assert!(idle.thread.attempts.items.is_empty());
        assert!(idle.thread.messages.items.is_empty());
    };
    assert_rolled_back().await;
    sqlx::query("DROP TRIGGER fail_start")
        .execute(&pool)
        .await
        .unwrap();
    // Fail only once the command, prompt and status change are all staged.
    sqlx::query(
        "CREATE TRIGGER fail_receipt BEFORE INSERT ON action_receipt WHEN EXISTS (
            SELECT 1 FROM command c JOIN message m ON m.delivery_run_id = c.run_id
            JOIN issue i ON i.conversation_id = m.conversation_id
            JOIN activity a ON a.issue_id = i.id
            WHERE c.run_id = NEW.run_id AND c.kind = 'start' AND m.delivery = 'prompt'
              AND i.status = 'in_progress' AND a.action = 'status_changed')
         BEGIN SELECT RAISE(ABORT, 'failed receipt'); END",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(post().await, Err(Internal));
    assert_rolled_back().await;
    sqlx::query("DROP TRIGGER fail_receipt")
        .execute(&pool)
        .await
        .unwrap();
    let accepted = post().await.unwrap();
    assert_eq!(accepted.delivery, Some(Delivery::Prompt));
    assert_eq!(post().await.unwrap(), accepted);
    let active = ws.issue(&pool, issue_id).await;
    assert_eq!(active.thread.messages.items[0].mentions.len(), 64);
    assert_eq!(
        active.thread.attempts.items[0].origin_message_id,
        accepted.message_id
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 1);
}

#[tokio::test]
async fn human_follow_ups_stay_with_their_own_turn_before_admission_and_during_approval() {
    use akaito_server::product::runs::{mark_running, reserve_start};

    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    ws.finish(&pool, team.coordinator_run, RunStatus::Succeeded)
        .await;
    let human = |action| ws.human(&pool, Uuid::new_v4(), action);
    let issue_id = id(&human(open(team.id, None)).await.unwrap().issue_id);
    let started = human(start(issue_id, false)).await.unwrap();
    let run = id(&started.run_id);
    let post = || human(comment(issue_id, "@개발1 update"));
    let queued = post().await.unwrap();
    let reserve = || reserve_start(&pool, ws.workspace_id, ws.daemon_id);
    assert_eq!(reserve().await.unwrap().unwrap().run_id, run);
    let starting = post().await.unwrap();
    mark_running(&pool, ws.workspace_id, ws.daemon_id, run, [9; 32])
        .await
        .unwrap();
    sqlx::query("UPDATE run SET status = 'waiting_approval' WHERE id = ?")
        .bind(run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let waiting = post().await.unwrap();
    for receipt in [queued, starting, waiting] {
        assert_eq!(receipt.delivery, Some(Delivery::Queued));
        assert_eq!(receipt.run_id, started.run_id);
    }
    let detail = ws.issue(&pool, issue_id).await;
    assert_eq!(detail.thread.attempts.items.len(), 1);
    assert_eq!(detail.thread.messages.items.len(), 3);
    for message in detail.thread.messages.items {
        assert_eq!(message.delivery, Delivery::Queued);
        assert_eq!(message.delivery_run_id, started.run_id);
    }
    assert_eq!(
        detail.issue.latest_run.unwrap().status,
        RunStatus::WaitingApproval
    );

    // Both issue slots are occupied. Home gets its own prompt and run.
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let send = |key| ws.human(&pool, key, chat(team.id, "Continue"));
    let (a, b, c) = tokio::join!(send(first), send(second), send(first));
    let a = a.unwrap();
    let b = b.unwrap();
    assert_eq!(a, c.unwrap());
    assert_eq!(a.run_id, b.run_id);
    assert_ne!(a.run_id, started.run_id);
    let (prompt, queued) = if a.delivery == Some(Delivery::Prompt) {
        (&a, &b)
    } else {
        (&b, &a)
    };
    assert_eq!(prompt.delivery, Some(Delivery::Prompt));
    assert_eq!(queued.delivery, Some(Delivery::Queued));
    let home = id(&prompt.run_id);
    assert_eq!(reserve().await.unwrap().unwrap().run_id, home);
    let thread = ws
        .owner(&pool)
        .await
        .department_detail(team.id, THREAD)
        .await
        .unwrap()
        .thread;
    let latest = thread.attempts.items.last().unwrap();
    assert_eq!(latest.origin_message_id, prompt.message_id);
    assert_eq!(latest.status, RunStatus::Starting);
    ws.finish(&pool, home, RunStatus::Failed).await;
    assert_eq!(send(first).await.unwrap(), a);
    assert_eq!(send(second).await.unwrap(), b);
    assert_eq!(count(&pool, "SELECT count(*) FROM command").await, 2);
}

#[tokio::test]
async fn issue_edits_are_owner_only_and_do_not_interrupt_or_overwrite_other_fields() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let edit = |title: Option<&str>, body: Option<&str>| HumanAction::UpdateIssue {
        issue_id: team.issue,
        title: title.map(String::from),
        body: body.map(String::from),
    };
    let key = Uuid::new_v4();
    assert_eq!(
        other.human(&pool, key, edit(Some("X"), None)).await,
        Err(NotFound)
    );
    assert_eq!(
        ws.human(&pool, key, edit(None, None)).await,
        Err(InvalidInput)
    );
    let (first, second) = tokio::join!(
        ws.human(&pool, key, edit(Some("제목"), None)),
        ws.human(&pool, Uuid::new_v4(), edit(None, Some("private text")))
    );
    second.unwrap();
    let receipt = first.unwrap();
    let detail = ws.issue(&pool, team.issue).await;
    assert_eq!(detail.issue.title, "제목");
    assert_eq!(detail.body, "private text");
    let run = detail.issue.latest_run.unwrap();
    assert_eq!(run.status, RunStatus::Running);
    assert_eq!(run.id, team.worker_run.to_string());
    let events = detail.thread.activity.items;
    assert_eq!(events.len(), 2);
    for row in events {
        assert_eq!(row.actor.id, ws.actor_id.to_string());
        if row.action == "title_changed" {
            assert_eq!(row.before.as_deref(), Some("Fix"));
            assert_eq!(row.after.as_deref(), Some("제목"));
        } else {
            assert_eq!(row.action, "body_changed");
            assert_eq!((row.before, row.after), (None, None));
        }
    }
    ws.human(
        &pool,
        Uuid::new_v4(),
        edit(Some("제목"), Some("private text")),
    )
    .await
    .unwrap();
    let same = ws.issue(&pool, team.issue).await;
    assert_eq!(same.issue.updated_at, detail.issue.updated_at);
    assert_eq!(same.thread.activity.items.len(), 2);
    ws.human(&pool, Uuid::new_v4(), edit(Some("Last"), Some("")))
        .await
        .unwrap();
    assert_eq!(
        ws.human(&pool, key, edit(Some("제목"), None))
            .await
            .unwrap(),
        receipt
    );
    assert_eq!(
        ws.human(&pool, key, edit(Some("Other"), None)).await,
        Err(IdempotencyConflict)
    );
    let last = ws.issue(&pool, team.issue).await;
    assert_eq!(last.issue.title, "Last");
    assert!(last.body.is_empty());
    assert_eq!(last.thread.activity.items.len(), 4);
}

#[test]
fn issue_edits_reuse_creation_limits() {
    use serde_json::json;
    let issue_id = Uuid::new_v4();
    let mut action = json!({"action":"update_issue","issue_id":issue_id,"title":"가".repeat(240),"body":"나".repeat(16384)});
    assert!(serde_json::from_value::<HumanAction>(action.clone()).is_ok());
    for (field, value) in [
        ("title", json!("가".repeat(241))),
        ("body", json!("나".repeat(16385))),
        ("title", json!(" ")),
        ("body", json!(null)),
        ("title", json!(null)),
    ] {
        let mut invalid = action.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<HumanAction>(invalid).is_err());
    }
    action.as_object_mut().unwrap().remove("action");
    action["tool"] = json!("update_issue");
    assert!(serde_json::from_value::<Tool>(action).is_err());
}

#[tokio::test]
async fn labels_are_atomic_normalized_scoped_and_bounded() {
    use akaito_server::product::issues::Priority;
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let issue_id = team.issue;
    let add = |label: &str| HumanAction::AddLabel {
        issue_id,
        label: label.into(),
    };
    let remove = |label: &str| HumanAction::RemoveLabel {
        issue_id,
        label: label.into(),
    };
    let priority = || HumanAction::SetPriority {
        issue_id,
        priority: Priority::High,
    };
    let save = |action| ws.human(&pool, Uuid::new_v4(), action);
    for action in [priority(), add("test"), remove("test")] {
        assert_eq!(
            other.human(&pool, Uuid::new_v4(), action).await,
            Err(NotFound)
        );
    }
    for name in ["", "  ", "two\nlines", &"한".repeat(41)] {
        assert_eq!(save(add(name)).await, Err(InvalidInput));
    }
    let key = Uuid::new_v4();
    let (a, b, c) = tokio::join!(
        ws.human(&pool, key, add("  Straße  Q ")),
        save(add("다른")),
        save(priority())
    );
    let first = a.unwrap();
    b.unwrap();
    c.unwrap();
    save(add("ＳＴＲＡＳＳＥ q")).await.unwrap();
    save(priority()).await.unwrap();
    let detail = ws.issue(&pool, issue_id).await;
    assert_eq!(detail.issue.priority, Priority::High);
    assert_eq!(detail.labels, ["Straße  Q", "다른"]);
    assert_eq!(detail.known_labels.unwrap(), detail.labels);
    assert_eq!(detail.thread.activity.items.len(), 3);
    let another = Team::create(&pool, &ws, 2).await;
    save(HumanAction::AddLabel {
        issue_id: another.issue,
        label: "STRASSE q".into(),
    })
    .await
    .unwrap();
    save(remove("strasse q")).await.unwrap();
    assert_eq!(
        ws.human(&pool, key, add("  Straße  Q ")).await.unwrap(),
        first
    );
    let detail = ws.issue(&pool, issue_id).await;
    assert_eq!(detail.labels, ["다른"]);
    assert_eq!(detail.known_labels.unwrap().len(), 2);
    assert_eq!(
        detail
            .thread
            .activity
            .items
            .last()
            .unwrap()
            .before
            .as_deref(),
        Some("Straße  Q")
    );
    save(HumanAction::RemoveLabel {
        issue_id: another.issue,
        label: "straße q".into(),
    })
    .await
    .unwrap();
    assert_eq!(
        ws.issue(&pool, issue_id).await.known_labels.unwrap(),
        ["다른"]
    );
    for n in 1..16 {
        save(add(&format!("test {n}"))).await.unwrap();
    }
    assert_eq!(
        save(add("one more")).await,
        Err(ErrorCode::LabelLimitReached)
    );
    assert_eq!(
        ws.issue(&pool, issue_id).await.known_labels.unwrap().len(),
        16
    );
    sqlx::query(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<240)
        INSERT INTO label SELECT ?, 'more'||x, 'more'||x FROM n",
    )
    .bind(ws.workspace_id.to_string())
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        save(HumanAction::AddLabel {
            issue_id: another.issue,
            label: "new".into()
        })
        .await,
        Err(ErrorCode::LabelLimitReached)
    );
    save(HumanAction::AddLabel {
        issue_id: another.issue,
        label: "다른".into(),
    })
    .await
    .unwrap();
    for tool in ["add_label", "remove_label", "set_priority"] {
        assert!(
            serde_json::from_value::<Tool>(serde_json::json!({"tool":tool,"issue_id":issue_id}))
                .is_err()
        );
    }
}

#[tokio::test]
async fn relations_are_symmetric_once_scoped_and_private_to_owners() {
    use akaito_server::product::dispatch;
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let a = team.issue;
    let b = Team::create(&pool, &ws, 2).await.issue;
    let foreign = Team::create(&pool, &other, 3).await.issue;
    let save = |action| ws.human(&pool, Uuid::new_v4(), action);
    let add = |issue_id, related_id| HumanAction::AddRelation {
        issue_id,
        related_id,
    };
    let remove = |issue_id, related_id| HumanAction::RemoveRelation {
        issue_id,
        related_id,
    };
    assert_eq!(save(add(a, a)).await, Err(InvalidInput));
    assert_eq!(save(add(a, foreign)).await, Err(NotFound));
    assert_eq!(save(remove(foreign, b)).await, Err(NotFound));
    save(HumanAction::UpdateIssue {
        issue_id: b,
        title: Some("Private title".into()),
        body: None,
    })
    .await
    .unwrap();
    let key = Uuid::new_v4();
    let (ab, ba) = tokio::join!(ws.human(&pool, key, add(a, b)), save(add(b, a)));
    let receipt = ab.unwrap();
    ba.unwrap();
    assert_eq!(count(&pool, "SELECT count(*) FROM issue_relation").await, 1);
    for (id, other, title) in [(a, b, "#1 Private title"), (b, a, "#1 Fix")] {
        let detail = ws.issue(&pool, id).await;
        let related = detail.related.unwrap();
        assert_eq!(related.len(), 1);
        assert_eq!(related[0].id, other.to_string());
        let events = detail
            .thread
            .activity
            .items
            .iter()
            .filter(|e| e.action == "relation_added")
            .collect::<Vec<_>>();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].after.as_deref(), Some(title));
    }
    for credential in [&team.worker, &team.coordinator] {
        let read =
            serde_json::to_vec(&serde_json::json!({"tool":"read_issue","issue_id":a})).unwrap();
        let detail = dispatch::agent(&pool, credential, Uuid::new_v4(), &read)
            .await
            .unwrap();
        let value = serde_json::to_value(detail).unwrap();
        assert_eq!(value["related_numbers"], serde_json::json!([1]));
        assert!(value.get("related").is_none() && value.get("known_labels").is_none());
        assert!(!value.to_string().contains("Private title"));
        assert!(!value.to_string().contains(&b.to_string()));
    }
    save(remove(b, a)).await.unwrap();
    save(remove(a, b)).await.unwrap();
    assert_eq!(ws.human(&pool, key, add(a, b)).await.unwrap(), receipt);
    for (id, title) in [(a, "#1 Private title"), (b, "#1 Fix")] {
        let detail = ws.issue(&pool, id).await;
        assert!(detail.related.unwrap().is_empty());
        let event = detail.thread.activity.items.last().unwrap();
        assert_eq!(event.action, "relation_removed");
        assert_eq!(event.before.as_deref(), Some(title));
    }
}

#[tokio::test]
async fn candidates_page_before_joining_and_both_ends_enforce_the_limit() {
    use akaito_server::product::views::CandidateQuery;
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let root = team.issue;
    let save = |action| ws.human(&pool, Uuid::new_v4(), action);
    for _ in 0..51 {
        save(open(team.id, None)).await.unwrap();
    }
    let search = |q: &str, before| CandidateQuery {
        q: q.into(),
        before,
    };
    let first = ws
        .owner(&pool)
        .await
        .candidates(root, search("작업", None))
        .await
        .unwrap();
    assert_eq!(first.items.len(), 50);
    assert!(
        first
            .items
            .windows(2)
            .all(|w| (w[0].created_at, &w[0].id) > (w[1].created_at, &w[1].id))
    );
    let cursor = first.next_before.unwrap().parse().unwrap();
    let next = ws
        .owner(&pool)
        .await
        .candidates(root, search("작업", Some(cursor)))
        .await
        .unwrap();
    assert_eq!(next.items.len(), 1);
    assert!(next.next_before.is_none());
    for item in first.items {
        save(HumanAction::AddRelation {
            issue_id: root,
            related_id: item.id.parse().unwrap(),
        })
        .await
        .unwrap();
    }
    let last = &next.items[0];
    let free = last.id.parse().unwrap();
    assert_eq!(
        save(HumanAction::AddRelation {
            issue_id: free,
            related_id: root
        })
        .await,
        Err(ErrorCode::RelationLimitReached)
    );
    assert!(ws.issue(&pool, free).await.related.unwrap().is_empty());
    assert_eq!(ws.issue(&pool, root).await.related.unwrap().len(), 50);
    for query in [
        "".into(),
        format!("#{}", last.number),
        last.number.to_string(),
    ] {
        let candidates = ws
            .owner(&pool)
            .await
            .candidates(root, search(&query, None))
            .await
            .unwrap();
        assert_eq!(candidates.items.len(), 1);
        assert_eq!(candidates.items[0].id, last.id);
    }
}
