pub mod support;

use akaito_server::product::{
    ErrorCode::{Forbidden, NotFound},
    HumanAction, Tool,
    departments::Runtime,
    dispatch,
    issues::MessageStream::{Comments, Log},
    runs::{Delivery, RunStatus},
    scope::{Authorized, RunCredential, Scope},
    views::{
        ActorKind, CallQuery, CallState, DepartmentQuery, IssueQuery, MentionKind, MessageKind,
        ThreadQuery,
    },
};
use pyratite::IdentityId;
use sqlx::SqlitePool;
use support::{Team, TestWorkspace, database};
use uuid::Uuid;

const DEPARTMENTS: DepartmentQuery = DepartmentQuery { before: None };
const CALLS: CallQuery = CallQuery { before: None };
const ISSUES: IssueQuery = IssueQuery {
    before: None,
    department_id: None,
};
const THREAD: ThreadQuery = ThreadQuery {
    stream: None,
    messages_before: None,
    attempts_before: None,
    activity_before: None,
};

async fn owner(pool: &SqlitePool, ws: &TestWorkspace) -> Scope {
    Scope::owner_read(pool, ws.identity, ws.workspace_id)
        .await
        .unwrap()
}

async fn agent(pool: &SqlitePool, credential: &RunCredential, issue_id: Uuid) -> Scope {
    let tool = Tool::ReadIssue {
        issue_id,
        stream: None,
        messages_before: None,
        attempts_before: None,
        activity_before: None,
    };
    match Scope::agent(pool, credential, Uuid::new_v4(), &tool)
        .await
        .unwrap()
    {
        Authorized::Execute(scope) => scope,
        Authorized::Replay(_) => panic!("read unexpectedly replayed"),
    }
}

#[tokio::test]
async fn every_target_filter_and_anchor_stays_in_the_authorized_scope() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let second = Uuid::new_v4();
    team.add_issue(&pool, &ws, second, 2).await;
    let adjacent = Team::create(&pool, &ws, 2).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let foreign = Team::create(&pool, &other, 3).await;
    let filter = |id| IssueQuery {
        department_id: Some(id),
        ..ISSUES
    };
    let before = |id| IssueQuery {
        before: Some(id),
        ..ISSUES
    };

    let mut human = owner(&pool, &ws).await;
    assert_eq!(
        human
            .list_departments(DEPARTMENTS)
            .await
            .unwrap()
            .items
            .len(),
        2
    );
    assert_eq!(human.list_issues(ISSUES).await.unwrap().items.len(), 3);
    assert_eq!(
        human
            .list_issues(filter(team.id))
            .await
            .unwrap()
            .items
            .len(),
        2
    );
    assert_eq!(
        human
            .department_detail(foreign.id, THREAD)
            .await
            .unwrap_err(),
        NotFound
    );
    assert_eq!(
        human.issue_detail(foreign.issue, THREAD).await.unwrap_err(),
        NotFound
    );
    assert_eq!(
        human
            .list_departments(DepartmentQuery {
                before: Some(foreign.id)
            })
            .await
            .unwrap_err(),
        NotFound
    );
    assert_eq!(
        human.list_issues(filter(foreign.id)).await.unwrap_err(),
        NotFound
    );
    assert_eq!(
        human.list_issues(before(foreign.issue)).await.unwrap_err(),
        NotFound
    );
    assert_eq!(
        human
            .list_issues(IssueQuery {
                department_id: Some(team.id),
                before: Some(adjacent.issue),
            })
            .await
            .unwrap_err(),
        NotFound
    );

    // Reuse the authorized scope with different targets. The view queries
    // must enforce scope even if the caller changes the tool arguments.
    let mut lead = agent(&pool, &team.coordinator, team.issue).await;
    let items = lead.list_issues(ISSUES).await.unwrap().items;
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|i| i.department_id == team.id.to_string()));
    assert_eq!(
        lead.list_issues(before(second)).await.unwrap().items[0].id,
        team.issue.to_string()
    );
    lead.issue_detail(second, THREAD).await.unwrap();
    assert_eq!(
        lead.list_issues(filter(adjacent.id)).await.unwrap_err(),
        NotFound
    );
    assert_eq!(
        lead.list_issues(before(adjacent.issue)).await.unwrap_err(),
        NotFound
    );
    let mut worker = agent(&pool, &team.worker, team.issue).await;
    assert_eq!(worker.list_issues(ISSUES).await.unwrap_err(), Forbidden);
    assert_eq!(
        worker.issue_detail(second, THREAD).await.unwrap_err(),
        NotFound
    );
    for caller in [&mut lead, &mut worker] {
        assert_eq!(
            caller.list_departments(DEPARTMENTS).await.unwrap_err(),
            Forbidden
        );
        assert_eq!(
            caller.department_detail(team.id, THREAD).await.unwrap_err(),
            Forbidden
        );
        assert_eq!(
            caller.department_calls(team.id, CALLS).await.unwrap_err(),
            Forbidden
        );
        assert_eq!(
            caller
                .issue_detail(adjacent.issue, THREAD)
                .await
                .unwrap_err(),
            NotFound
        );
        assert_eq!(
            caller
                .issue_detail(foreign.issue, THREAD)
                .await
                .unwrap_err(),
            NotFound
        );
        assert_eq!(
            caller
                .issue_detail(team.issue, THREAD)
                .await
                .unwrap()
                .issue
                .id,
            team.issue.to_string()
        );
    }
}

#[tokio::test]
async fn cursors_must_belong_to_the_exact_stream_even_in_the_same_department() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other = Team::create(&pool, &ws, 2).await;
    let sibling = Uuid::new_v4();
    team.add_issue(&pool, &ws, sibling, 2).await;
    let (home, issue, adjacent, comment) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let (w, h, d, i, thread, d2) = (
        ws.workspace_id,
        ws.actor_id,
        team.id,
        team.issue,
        team.thread,
        other.id,
    );
    sqlx::raw_sql(&format!(
        "INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id, initiated_by, action, created_at)
         VALUES ('{w}', '{home}', '{d}', NULL, '{h}', '{h}', 'rename', 7),
                ('{w}', '{issue}', '{d}', '{i}', '{h}', '{h}', 'status', 7),
                ('{w}', '{adjacent}', '{d2}', NULL, '{h}', '{h}', 'rename', 7);
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body, created_at)
         VALUES ('{w}', '{comment}', '{thread}', '{h}', '{h}', 'Test', 7);"
    )).execute(&pool).await.unwrap();

    let mut human = owner(&pool, &ws).await;
    let mut worker = agent(&pool, &team.worker, team.issue).await;
    let message_before = |id| ThreadQuery {
        messages_before: Some(id),
        ..THREAD
    };
    let attempt_before = |id| ThreadQuery {
        attempts_before: Some(id),
        ..THREAD
    };
    let activity_before = |id| ThreadQuery {
        activity_before: Some(id),
        ..THREAD
    };
    for query in [
        message_before(comment),
        message_before(other.origin),
        attempt_before(team.worker_run),
        attempt_before(other.coordinator_run),
        activity_before(issue),
        activity_before(adjacent),
    ] {
        assert_eq!(
            human.department_detail(d, query).await.unwrap_err(),
            NotFound
        );
    }
    // The sibling is readable by this coordinator, but no row of the
    // first issue is a valid anchor in the sibling's thread.
    let mut lead = agent(&pool, &team.coordinator, sibling).await;
    lead.issue_detail(sibling, THREAD).await.unwrap();
    for query in [
        message_before(comment),
        attempt_before(team.worker_run),
        activity_before(issue),
    ] {
        assert_eq!(
            lead.issue_detail(sibling, query).await.unwrap_err(),
            NotFound
        );
    }
    for query in [
        message_before(team.origin),
        message_before(issue),
        attempt_before(team.coordinator_run),
        attempt_before(other.worker_run),
        activity_before(home),
        activity_before(team.worker_run),
    ] {
        assert_eq!(worker.issue_detail(i, query).await.unwrap_err(), NotFound);
    }
    let home = human.department_detail(d, THREAD).await.unwrap().thread;
    assert_eq!(home.activity.items.len(), 1);
    assert!(home.activity.items[0].issue_id.is_none());
    let previous = worker
        .issue_detail(i, message_before(comment))
        .await
        .unwrap()
        .thread;
    assert!(previous.messages.items.is_empty());
    assert_eq!(previous.activity.items.len(), 1);
    assert_eq!(previous.attempts.items.len(), 1);
}

#[tokio::test]
async fn lists_page_by_creation_time_then_id_without_skips_on_timestamp_ties() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let mut departments = Vec::new();
    let mut issues = Vec::new();
    for seed in 1..=52 {
        let team = Team::create(&pool, &ws, seed).await;
        departments.push(team.id);
        issues.push(team.issue);
    }
    // All timestamps in each list are equal except the smallest ID, which
    // must sort first, ahead of the tied records.
    for (table, ids) in [("department", &mut departments), ("issue", &mut issues)] {
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.rotate_right(1);
        sqlx::query(&format!(
            "UPDATE {table} SET created_at = 10 WHERE workspace_id = ? AND id = ?"
        ))
        .bind(ws.workspace_id.to_string())
        .bind(ids[0].to_string())
        .execute(&pool)
        .await
        .unwrap();
    }
    let mut human = owner(&pool, &ws).await;
    for (start, end) in [(0, 50), (50, 52), (2, 52), (52, 52)] {
        let cursor = |ids: &[Uuid]| (start != 0).then(|| ids[start - 1]);
        let next = |ids: &[Uuid]| (end < ids.len()).then(|| ids[end - 1].to_string());
        let page = human
            .list_departments(DepartmentQuery {
                before: cursor(&departments),
            })
            .await
            .unwrap();
        assert_eq!(page.next_before, next(&departments));
        assert!(
            page.items
                .into_iter()
                .map(|d| d.id)
                .eq(departments[start..end].iter().map(Uuid::to_string))
        );
        let page = human
            .list_issues(IssueQuery {
                before: cursor(&issues),
                ..ISSUES
            })
            .await
            .unwrap();
        assert_eq!(page.next_before, next(&issues));
        assert!(
            page.items
                .into_iter()
                .map(|i| i.id)
                .eq(issues[start..end].iter().map(Uuid::to_string))
        );
    }
}

#[tokio::test]
async fn calls_page_by_delivery_even_when_one_message_straddles_the_cursor() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (w, d, t, h, lead, worker) = (
        ws.workspace_id,
        team.id,
        team.thread,
        ws.actor_id,
        team.coordinator_id,
        team.worker_id,
    );
    // A human message can have two targets. Use tied timestamps throughout.
    let mut tx = pool.begin().await.unwrap();
    for n in 1..=50 {
        let id = Uuid::from_u128(n);
        sqlx::raw_sql(&format!(
            "INSERT INTO message (workspace_id,id,conversation_id,actor_id,initiated_by,body,created_at)
             VALUES ('{w}','{id}','{t}','{h}','{h}','@Tansy',7);
             INSERT INTO message_mention (workspace_id,message_id,start,end,actor_id,kind)
             VALUES ('{w}','{id}',0,6,'{worker}','worker');
             INSERT INTO agent_call (workspace_id,department_id,message_id,target_actor_id,state,input_prefix,created_at)
             VALUES ('{w}','{d}','{id}','{worker}','pending','',7);"
        )).execute(&mut *tx).await.unwrap();
        if n == 1 {
            sqlx::raw_sql(&format!(
                "INSERT INTO agent_call (workspace_id,department_id,message_id,target_actor_id,state,input_prefix,created_at,finished_at)
                 VALUES ('{w}','{d}','{id}','{lead}','missed','',7,8);"
            )).execute(&mut *tx).await.unwrap();
        }
    }
    tx.commit().await.unwrap();
    let mut human = owner(&pool, &ws).await;
    let first = human.department_calls(d, CALLS).await.unwrap();
    assert!(
        first
            .items
            .iter()
            .map(|c| c.message_id.clone())
            .eq((1..=50).rev().map(|n| Uuid::from_u128(n).to_string()))
    );
    let last = first.items.last().unwrap();
    assert_eq!(first.next_before.as_ref(), Some(&last.id));
    let next = human
        .department_calls(
            d,
            CallQuery {
                before: first.next_before,
            },
        )
        .await
        .unwrap();
    assert_eq!(next.next_before, None);
    assert_eq!(next.items.len(), 1);
    let older = &next.items[0];
    assert_ne!(older.id, last.id);
    assert_eq!(older.message_id, last.message_id);
    assert_eq!(older.exchange_id, last.exchange_id);
    assert_eq!(older.exchange_id, older.message_id);
    for c in [older, last] {
        assert_eq!(c.sender.kind, ActorKind::Human);
        assert_eq!(c.mentions[0].name, "Tansy");
    }
    let thread = human.issue_detail(team.issue, THREAD).await.unwrap().thread;
    let recipients = &thread.messages.items[0].addressed_to;
    assert_eq!(recipients.len(), 2);
    for (recipient, call, actor, state) in [
        (&recipients[0], older, worker, CallState::Pending),
        (&recipients[1], last, lead, CallState::Missed),
    ] {
        assert_eq!(recipient.actor.as_ref().unwrap().id, actor.to_string());
        assert_eq!(recipient.state, state);
        assert_eq!(call.target.as_ref().unwrap().id, actor.to_string());
        assert_eq!(call.state, state);
    }
}

#[tokio::test]
async fn thread_streams_page_independently_in_insertion_order_and_keep_the_latest_attempt() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (w, h, t, d, i, first_run) = (
        ws.workspace_id,
        ws.actor_id,
        team.thread,
        team.id,
        team.issue,
        team.worker_run,
    );
    // Deliberately decreasing IDs, ties on time, and a clock regression.
    let message = |n: u128| Uuid::from_u128(100 - n);
    let attempt = |n: u128| Uuid::from_u128(200 - n);
    let event = |n: u128| Uuid::from_u128(300 - n);
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE run SET status = 'failed', credential_hash = NULL WHERE workspace_id = ? AND id = ?")
        .bind(w.to_string())
        .bind(first_run.to_string())
        .execute(&mut *tx)
        .await.unwrap();
    // Two runtime sessions can have attempts in this conversation.
    let second_session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO runtime_session (workspace_id, id, department_id, issue_id, actor_id,
                                      conversation_id, repository_id, daemon_id, runtime)
         SELECT workspace_id, ?, department_id, issue_id, actor_id,
                conversation_id, repository_id, daemon_id, 'codex'
         FROM runtime_session WHERE workspace_id = ? AND id = ?",
    )
    .bind(second_session.to_string())
    .bind(w.to_string())
    .bind(team.session.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    for n in 1..=52 {
        let session = if n % 2 == 0 {
            team.session
        } else {
            second_session
        };
        let (m, r, e) = (message(n), attempt(n), event(n));
        let time = if n < 52 { 5 } else { 4 };
        sqlx::raw_sql(&format!(
            "INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body, created_at)
             VALUES ('{w}', '{m}', '{t}', '{h}', '{h}', '{n}', {time});
             INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id, initiated_by, action, created_at)
             VALUES ('{w}', '{e}', '{d}', '{i}', '{h}', '{h}', 'comment', {time});
             INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id,
                              repository_id, worktree_id, initiated_by, status, created_at)
             SELECT workspace_id, '{r}', department_id, issue_id, actor_id, '{session}', daemon_id,
                    repository_id, worktree_id, initiated_by, 'failed', {time}
             FROM run WHERE workspace_id = '{w}' AND id = '{first_run}';"
        )).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();

    let mut human = owner(&pool, &ws).await;
    let page = human.issue_detail(i, THREAD).await.unwrap().thread;
    assert_eq!(page.messages.next_before, Some(message(3).to_string()));
    assert_eq!(page.attempts.next_before, Some(attempt(3).to_string()));
    assert_eq!(page.activity.next_before, Some(event(3).to_string()));
    assert!(
        page.messages
            .items
            .into_iter()
            .map(|m| m.id)
            .eq((3..=52).map(|n| message(n).to_string()))
    );
    assert!(
        page.attempts
            .items
            .into_iter()
            .map(|r| r.id)
            .eq((3..=52).map(|n| attempt(n).to_string()))
    );
    assert!(
        page.activity
            .items
            .into_iter()
            .map(|e| e.id)
            .eq((3..=52).map(|n| event(n).to_string()))
    );
    let detail = human
        .issue_detail(
            i,
            ThreadQuery {
                stream: None,
                messages_before: Some(message(2)),
                attempts_before: Some(attempt(3)),
                activity_before: Some(event(4)),
            },
        )
        .await
        .unwrap();
    assert_eq!(detail.issue.latest_run.unwrap().id, attempt(52).to_string());
    let page = detail.thread;
    assert_eq!(page.messages.next_before, None);
    assert_eq!(page.attempts.next_before, None);
    assert_eq!(page.activity.next_before, None);
    assert_eq!(page.messages.items.len(), 1);
    assert_eq!(page.messages.items[0].id, message(1).to_string());
    assert!(
        page.attempts
            .items
            .into_iter()
            .map(|r| r.id)
            .eq([first_run, attempt(1), attempt(2)].map(|id| id.to_string()))
    );
    assert!(
        page.activity
            .items
            .into_iter()
            .map(|e| e.id)
            .eq((1..=3).map(|n| event(n).to_string()))
    );
    let home = human.department_detail(d, THREAD).await.unwrap().thread;
    assert!(home.activity.items.is_empty());
    assert_eq!(home.messages.items.len(), 1);
    assert_eq!(home.attempts.items.len(), 1);
    assert_eq!(home.attempts.items[0].id, team.coordinator_run.to_string());
}

#[tokio::test]
async fn colliding_ids_in_a_second_workspace_do_not_change_any_view_or_validate_its_cursors() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (w, other, d, i, h, origin, coordinator) = (
        ws.workspace_id,
        Uuid::new_v4(),
        team.id,
        team.issue,
        ws.actor_id,
        team.origin,
        team.coordinator_id,
    );
    let (message, event, run) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let foreign_comment = Uuid::new_v4();
    sqlx::raw_sql(&format!(
        "UPDATE runtime_session SET native_ref = 'PRIVATE-session';
         UPDATE run SET native_stop_reason = 'PRIVATE-stop';
         UPDATE worktree SET base_revision = 'PRIVATE-revision', branch = 'akaito/1';
         UPDATE message SET body = '@개발1';
         INSERT INTO message_mention (workspace_id, message_id, start, end, actor_id, kind)
         VALUES ('{w}', '{origin}', 0, 4, '{coordinator}', 'department');"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let snapshot = async || {
        let mut human = owner(&pool, &ws).await;
        serde_json::json!([
            human.list_departments(DEPARTMENTS).await.unwrap(),
            human.department_detail(d, THREAD).await.unwrap(),
            human.department_calls(d, CALLS).await.unwrap(),
            human.list_issues(ISSUES).await.unwrap(),
            human.issue_detail(i, THREAD).await.unwrap()
        ])
    };
    let expected = snapshot().await;
    let text = expected.to_string();
    for private in [
        "PRIVATE",
        "credential_hash",
        "native_ref",
        "native_stop_reason",
        "base_revision",
        "session_id",
        "workspace_id",
        "name_key",
        "\"seq\"",
        "\"path\"",
    ] {
        assert!(!text.contains(private), "exposed {private}");
    }

    // Reuse all public IDs, including both actors of the workspace, but
    // give the records different contents and add some foreign-only IDs.
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(&format!(
        "INSERT INTO workspace (workspace_id, owner_identity_id, name, owner_actor_id, system_actor_id)
         SELECT '{other}', owner_identity_id, 'Other', owner_actor_id, system_actor_id
         FROM workspace WHERE workspace_id = '{w}';
         INSERT INTO daemon (workspace_id, id, name) SELECT '{other}', id, 'Laptop' FROM daemon WHERE workspace_id = '{w}';
         INSERT INTO repository (workspace_id, id, daemon_id, name) SELECT '{other}', id, daemon_id, 'storefront' FROM repository WHERE workspace_id = '{w}';
         INSERT INTO department (workspace_id, id, name, name_key, coordinator_id, home_id, repository_id, runtime, created_at)
         SELECT '{other}', id, 'Web', 'web', coordinator_id, home_id, repository_id, runtime, 2
         FROM department WHERE workspace_id = '{w}';
         INSERT INTO conversation (workspace_id, id, department_id, kind, issue_id)
         SELECT '{other}', id, department_id, kind, issue_id FROM conversation WHERE workspace_id = '{w}';
         INSERT INTO actor (workspace_id, id, kind, name, name_key, department_id)
         SELECT '{other}', id, kind, 'Other ' || name, name_key, department_id
         FROM actor WHERE workspace_id = '{w}' AND kind != 'worker';
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body, created_at)
         SELECT '{other}', id, conversation_id, actor_id, initiated_by, 'Other chat', 2
         FROM message WHERE workspace_id = '{w}';
         INSERT INTO message_mention (workspace_id, message_id, start, end, actor_id, kind)
         VALUES ('{other}', '{origin}', 0, 4, '{coordinator}', 'coordinator');
         INSERT INTO issue (workspace_id, id, department_id, number, title, body, opened_by, initiated_by,
                            conversation_id, created_at, updated_at)
         SELECT '{other}', id, department_id, number, 'Other issue', 'Other text', opened_by, initiated_by,
                conversation_id, 3, 3 FROM issue WHERE workspace_id = '{w}';
         INSERT INTO actor (workspace_id, id, kind, name, name_key, department_id, issue_id)
         SELECT '{other}', id, kind, 'Fern', 'fern', department_id, issue_id
         FROM actor WHERE workspace_id = '{w}' AND kind = 'worker';
         INSERT INTO worktree (workspace_id, id, issue_id, repository_id, branch)
         SELECT '{other}', id, issue_id, repository_id, 'other-branch' FROM worktree WHERE workspace_id = '{w}';
         INSERT INTO runtime_session (workspace_id, id, department_id, issue_id, actor_id, conversation_id,
                                      repository_id, daemon_id, runtime)
         SELECT '{other}', id, department_id, issue_id, actor_id, conversation_id, repository_id, daemon_id, runtime
         FROM runtime_session WHERE workspace_id = '{w}';
         INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id,
                          repository_id, worktree_id, initiated_by, status, created_at)
         SELECT '{other}', id, department_id, issue_id, actor_id, session_id, daemon_id,
                repository_id, worktree_id, initiated_by, 'waiting_approval', 6
         FROM run WHERE workspace_id = '{w}';
         INSERT INTO run (workspace_id, id, department_id, issue_id, actor_id, session_id, daemon_id,
                          repository_id, worktree_id, initiated_by, status, created_at)
         SELECT '{other}', '{run}', department_id, issue_id, actor_id, session_id, daemon_id,
                repository_id, worktree_id, initiated_by, 'failed', 8
         FROM run WHERE workspace_id = '{w}' AND issue_id = '{i}';
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body, created_at)
         VALUES ('{other}', '{message}', '{thread}', '{h}', '{h}', 'Other log', 9);
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, body, stream, created_at)
         VALUES ('{other}', '{foreign_comment}', '{thread}', '{h}', '{h}', 'Other comment', 'comments', 9);
         INSERT INTO agent_call (workspace_id, department_id, message_id, state, input_prefix, created_at, finished_at)
         VALUES ('{other}', '{d}', '{message}', 'missed', '', 9, 9);
         INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id, initiated_by, action, created_at)
         VALUES ('{other}', '{event}', '{d}', '{i}', '{h}', '{h}', 'status', 9);",
         thread = team.thread,
    )).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(snapshot().await, expected);
    let mut human = owner(&pool, &ws).await;
    let cursor = CallQuery {
        before: Some(message.to_string()),
    };
    assert_eq!(
        human.department_calls(d, cursor).await.unwrap_err(),
        NotFound
    );
    for (stream, foreign) in [(Log, message), (Comments, foreign_comment)] {
        let filter = ThreadQuery {
            stream: Some(stream),
            ..THREAD
        };
        let page = human.issue_detail(i, filter).await.unwrap();
        assert!(page.thread.messages.items.is_empty());
        let cursor = ThreadQuery {
            stream: Some(stream),
            messages_before: Some(foreign),
            ..THREAD
        };
        assert_eq!(human.issue_detail(i, cursor).await.unwrap_err(), NotFound);
    }
    for query in [
        ThreadQuery {
            messages_before: Some(message),
            ..THREAD
        },
        ThreadQuery {
            attempts_before: Some(run),
            ..THREAD
        },
        ThreadQuery {
            activity_before: Some(event),
            ..THREAD
        },
    ] {
        assert_eq!(human.issue_detail(i, query).await.unwrap_err(), NotFound);
    }
}

#[tokio::test]
async fn history_resolves_current_names_but_preserves_original_text_workers_and_initiators() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let second = Uuid::new_v4();
    team.add_issue(&pool, &ws, second, 2).await;
    let (w, h, d, i, t, home) = (
        ws.workspace_id,
        ws.actor_id,
        team.id,
        team.issue,
        team.thread,
        team.home,
    );
    let (c, lead, worker, run) = (
        team.coordinator_id,
        team.coordinator_run,
        team.worker_id,
        team.worker_run,
    );
    let (comment, next_worker) = (Uuid::new_v4(), Uuid::new_v4());
    let original = "🦉 @개발1 @Atlas @Tansy";
    sqlx::raw_sql(&format!(
        "UPDATE actor SET name = 'Atlas', name_key = 'atlas', name_overridden = 1 WHERE id = '{c}';
         UPDATE run SET status = 'succeeded', ended_at = 10, credential_hash = NULL,
                        parent_run_id = '{lead}', origin_message_id = '{}' WHERE id = '{run}';
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by,
                              body, delivery, delivery_run_id, created_at)
         VALUES ('{w}', '{comment}', '{t}', '{h}', '{h}', '{original}', 'delivered', '{run}', 6);
         INSERT INTO message_mention (workspace_id, message_id, start, end, actor_id, kind) VALUES
           ('{w}', '{comment}', 14, 20, '{worker}', 'worker'),
           ('{w}', '{comment}', 2, 6, '{c}', 'department'),
           ('{w}', '{comment}', 7, 13, '{c}', 'coordinator');
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, run_id, initiated_by,
                              kind, body, created_at) VALUES
           ('{w}', '{}', '{t}', '{c}', '{lead}', '{h}', 'comment', 'Checking', 7),
           ('{w}', '{}', '{t}', '{worker}', '{run}', '{h}', 'result', 'Ready', 10);
         INSERT INTO message (workspace_id, id, conversation_id, actor_id, initiated_by, kind,
                              body, source_run_id, linked_issue_id, created_at)
         SELECT '{w}', '{}', '{home}', system_actor_id, '{h}', 'notice', 'Done', '{run}', '{i}', 10
         FROM workspace WHERE workspace_id = '{w}';
         INSERT INTO activity (workspace_id, id, department_id, issue_id, actor_id, run_id,
                               initiated_by, action, before, after, created_at) VALUES
           ('{w}', '{}', '{d}', '{i}', '{c}', '{lead}', '{h}', 'start', 'open', 'in_progress', 5),
           ('{w}', '{}', '{d}', '{i}', '{worker}', '{run}', '{h}', 'status', 'in_progress', 'in_review', 10),
           ('{w}', '{}', '{d}', NULL, '{h}', NULL, '{h}', 'rename', '개발1', 'Backend', 11);
         UPDATE department SET name = 'Backend', name_key = 'backend' WHERE id = '{d}';
         UPDATE actor SET name = '한별', name_key = '한별' WHERE id = '{c}';
         UPDATE actor SET retired_at = 12 WHERE id = '{worker}';
         INSERT INTO actor (workspace_id, id, kind, department_id, issue_id, name, name_key)
         VALUES ('{w}', '{next_worker}', 'worker', '{d}', '{i}', 'Juniper', 'juniper');",
        team.origin, Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(),
    )).execute(&pool).await.unwrap();

    let mut human = owner(&pool, &ws).await;
    let home = human.department_detail(d, THREAD).await.unwrap();
    assert_eq!(home.department.name, "Backend");
    assert!(home.department.name_overridden);
    assert_eq!(home.department.coordinator.name, "한별");
    let rename = &home.thread.activity.items[0];
    assert_eq!(rename.actor.kind, ActorKind::Human);
    assert_eq!(rename.before.as_deref(), Some("개발1"));
    assert_eq!(rename.after.as_deref(), Some("Backend"));
    let notice = &home.thread.messages.items[1];
    assert_eq!(notice.actor.kind, ActorKind::System);
    assert_eq!(notice.kind, MessageKind::Notice);
    assert_eq!(notice.linked_issue_id, Some(i.to_string()));
    assert_eq!(notice.source_run_id, Some(run.to_string()));
    assert_eq!(notice.initiated_by.id, h.to_string());

    let opened = human.issue_detail(second, THREAD).await.unwrap().issue;
    assert_eq!(opened.opened_by.kind, ActorKind::Coordinator);
    assert_eq!(opened.opened_by.name, "한별");
    assert_eq!(opened.run_id, Some(lead.to_string()));
    assert_eq!(opened.initiated_by.id, h.to_string());
    assert_eq!(opened.origin_message_id, Some(team.origin.to_string()));
    assert!(opened.worker.is_none() && opened.latest_run.is_none());
    let detail = human.issue_detail(i, THREAD).await.unwrap();
    let issue = detail.issue;
    assert_eq!(issue.opened_by.kind, ActorKind::Human);
    assert_eq!(issue.worker.unwrap().id, next_worker.to_string());
    let latest = issue.latest_run.unwrap();
    assert_eq!(latest.actor.name, "Tansy");
    assert_eq!(latest.actor.id, worker.to_string());
    assert_eq!(latest.initiated_by.id, h.to_string());
    assert_eq!(latest.parent_run_id, Some(lead.to_string()));
    assert_eq!(latest.origin_message_id, Some(team.origin.to_string()));
    assert_eq!(latest.status, RunStatus::Succeeded);
    assert_eq!(latest.started_at, Some(5));
    assert_eq!(latest.ended_at, Some(10));
    let messages = detail.thread.messages.items;
    let comment = &messages[0];
    assert_eq!(comment.actor.kind, ActorKind::Human);
    assert_eq!(comment.body, original);
    assert_eq!(comment.delivery, Delivery::Delivered);
    assert_eq!(comment.delivery_run_id, Some(run.to_string()));
    assert_eq!(comment.mentions.len(), 3);
    for (mention, (start, end, kind, actor, name)) in comment.mentions.iter().zip([
        (2, 6, MentionKind::Department, c, "Backend"),
        (7, 13, MentionKind::Coordinator, c, "한별"),
        (14, 20, MentionKind::Worker, worker, "Tansy"),
    ]) {
        assert_eq!(
            (mention.start, mention.end, mention.kind),
            (start, end, kind)
        );
        assert_eq!(mention.actor_id, actor.to_string());
        assert_eq!(mention.name, name);
    }
    assert_eq!(messages[2].kind, MessageKind::Result);
    for (pos, actor, name, run) in [(0, c, "한별", lead), (1, worker, "Tansy", run)] {
        let message = &messages[pos + 1];
        let event = &detail.thread.activity.items[pos];
        assert_eq!(message.actor.id, actor.to_string());
        assert_eq!(message.actor.name, name);
        assert_eq!(message.run_id, Some(run.to_string()));
        assert_eq!(message.initiated_by.id, h.to_string());
        assert!(message.mentions.is_empty());
        assert_eq!(event.actor.id, actor.to_string());
        assert_eq!(event.actor.name, name);
        assert_eq!(event.run_id, Some(run.to_string()));
        assert_eq!(event.initiated_by.id, h.to_string());
    }
}

#[tokio::test]
async fn only_new_issues_follow_repository_changes_and_only_live_issue_runs_count() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let (second, repo, machine) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (w, d, i) = (ws.workspace_id, team.id, team.issue);
    team.add_issue(&pool, &ws, second, 2).await;
    sqlx::raw_sql(&format!(
        "INSERT INTO daemon (workspace_id, id, name) VALUES ('{w}', '{machine}', 'Laptop');
         INSERT INTO repository (workspace_id, id, daemon_id, name)
         VALUES ('{w}', '{repo}', '{machine}', 'storefront');
         UPDATE department SET repository_id = '{repo}', runtime = 'opencode', run_limit = 7;
         UPDATE issue SET body = 'Reproduce the race' WHERE id = '{i}';
         UPDATE worktree SET branch = 'akaito/1';"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let mut human = owner(&pool, &ws).await;
    let department = human.department_detail(d, THREAD).await.unwrap().department;
    assert_eq!(department.runtime, Runtime::OpenCode);
    assert_eq!(department.run_limit, 7);
    assert_eq!(department.repository.daemon_id, machine.to_string());
    let retained = human.issue_detail(i, THREAD).await.unwrap();
    assert_eq!(retained.body, "Reproduce the race");
    assert_eq!(retained.branch.as_deref(), Some("akaito/1"));
    assert_eq!(retained.repository.id, ws.repository_id.to_string());
    assert_eq!(retained.repository.daemon_name, "Desktop");
    let unstarted = human.issue_detail(second, THREAD).await.unwrap();
    assert!(unstarted.branch.is_none());
    assert_eq!(unstarted.repository.id, repo.to_string());
    assert_eq!(unstarted.repository.name, "storefront");
    drop(human);

    for (state, started_at, expected) in [
        ("starting", Some(5), 1),
        ("running", Some(5), 1),
        ("waiting_approval", Some(5), 1),
        ("canceling", Some(5), 1),
        ("canceling", None, 0),
        ("queued", None, 0),
        ("unknown", Some(5), 0),
        ("interrupted", Some(5), 0),
        ("succeeded", Some(5), 0),
        ("failed", Some(5), 0),
        ("canceled", Some(5), 0),
    ] {
        sqlx::query("UPDATE run SET status = ?, started_at = ?, credential_hash = NULL WHERE workspace_id = ? AND issue_id = ?")
            .bind(state)
            .bind(started_at)
            .bind(w.to_string())
            .bind(i.to_string())
            .execute(&pool)
            .await.unwrap();
        let mut human = owner(&pool, &ws).await;
        let page = human.list_departments(DEPARTMENTS).await.unwrap();
        assert_eq!(
            page.items[0].active_runs, expected,
            "{state} started at {started_at:?}"
        );
    }
}

#[tokio::test]
async fn interleaved_issue_messages_page_separately_and_reject_the_other_streams_cursor() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    for n in 0..52 {
        for stream in [Log, Comments] {
            let note = HumanAction::ThreadComment {
                issue_id: team.issue,
                body: n.to_string(),
                stream: Some(stream),
            };
            dispatch::human(&pool, ws.identity, ws.workspace_id, Uuid::new_v4(), note)
                .await
                .unwrap();
        }
    }
    let mut human = owner(&pool, &ws).await;
    for (stream, other) in [(Log, Comments), (Comments, Log)] {
        let query = |stream, messages_before| ThreadQuery {
            stream: Some(stream),
            messages_before,
            ..THREAD
        };
        let first = human
            .issue_detail(team.issue, query(stream, None))
            .await
            .unwrap()
            .thread
            .messages;
        assert_eq!(first.items.len(), 50);
        for (n, message) in first.items.iter().enumerate() {
            assert_eq!(message.stream, stream);
            assert_eq!(message.body, (n + 2).to_string());
        }
        let anchor = first.next_before.unwrap();
        assert_eq!(anchor, first.items[0].id);
        let before = Some(anchor.parse().unwrap());
        assert_eq!(
            human
                .issue_detail(team.issue, query(other, before))
                .await
                .unwrap_err(),
            NotFound
        );
        let last = human
            .issue_detail(team.issue, query(stream, before))
            .await
            .unwrap()
            .thread
            .messages;
        assert!(last.next_before.is_none());
        assert!(last.items.iter().all(|m| m.stream == stream));
        assert!(last.items.iter().map(|m| m.body.as_str()).eq(["0", "1"]));
    }
}
