pub mod support;

use std::{collections::HashSet, sync::Arc};

use akaito_server::product::{
    ErrorCode::{
        self, ActorNameTaken, DepartmentNameTaken, Forbidden, InvalidInput, NotFound, RunActive,
        RunUnknown,
    },
    HumanAction, Receipt, Tool,
    departments::{DepartmentSettings, Runtime, store_result_mentions},
    scope::{Authorized, Scope},
    views::{ActorKind, MentionKind},
};
use pyratite::IdentityId;
use sqlx::{Row, SqlitePool};
use support::{Team, TestWorkspace, database};
use tokio::{sync::Barrier, task::JoinSet};
use uuid::Uuid;

fn settings(ws: &TestWorkspace, name: &str, coordinator: Option<&str>) -> DepartmentSettings {
    DepartmentSettings {
        name: name.into(),
        coordinator: None,
        coordinator_name: coordinator.map(str::to_owned),
        repository_id: ws.repository_id,
        runtime: Runtime::Fake,
        run_limit: 2.try_into().unwrap(),
    }
}

fn execute(authorized: Authorized) -> Scope {
    let Authorized::Execute(scope) = authorized else {
        panic!("unexpected replay")
    };
    scope
}

async fn owner(
    pool: &SqlitePool,
    ws: &TestWorkspace,
    action: &HumanAction,
) -> Result<Scope, ErrorCode> {
    Scope::human(pool, ws.identity, ws.workspace_id, Uuid::new_v4(), action)
        .await
        .map(execute)
}

async fn save(
    pool: &SqlitePool,
    ws: &TestWorkspace,
    id: Option<Uuid>,
    settings: DepartmentSettings,
) -> Result<Uuid, ErrorCode> {
    let action = match id {
        Some(department_id) => HumanAction::UpdateDepartment {
            department_id,
            settings,
        },
        None => HumanAction::CreateDepartment { settings },
    };
    let mut scope = owner(pool, ws, &action).await?;
    let receipt = match action {
        HumanAction::CreateDepartment { settings } => scope.create_department(settings).await?,
        HumanAction::UpdateDepartment {
            department_id,
            settings,
        } => scope.update_department(department_id, settings).await?,
        _ => unreachable!(),
    };
    let receipt = scope.commit(receipt).await?;
    assert_eq!(
        (
            receipt.issue_id,
            receipt.run_id,
            receipt.message_id,
            receipt.delivery
        ),
        (None, None, None, None)
    );
    Ok(receipt.department_id.parse().unwrap())
}

fn receipt(department: Uuid, issue: Option<Uuid>, message: Option<Uuid>) -> Receipt {
    Receipt {
        department_id: department.to_string(),
        issue_id: issue.map(|id| id.to_string()),
        run_id: None,
        message_id: message.map(|id| id.to_string()),
        delivery: None,
    }
}

async fn assign(
    pool: &SqlitePool,
    ws: &TestWorkspace,
    department: Uuid,
    issue_id: Uuid,
    fresh: bool,
) -> Result<String, ErrorCode> {
    let mut scope = owner(pool, ws, &HumanAction::StartIssue { issue_id, fresh }).await?;
    let id = scope
        .worker_for_issue(&department.to_string(), &issue_id.to_string(), fresh)
        .await?;
    scope
        .commit(receipt(department, Some(issue_id), None))
        .await?;
    Ok(id)
}

#[tokio::test]
async fn coordinator_follows_renames_until_overridden_and_keeps_one_identity_and_home() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let id = save(&pool, &ws, None, settings(&ws, " 개발 ", None))
        .await
        .unwrap();
    let mut identity = None;
    for (name, requested, expected) in [
        ("개발", None, "개발"),
        ("백엔드", None, "백엔드"),
        ("백엔드", Some(" 한별 "), "한별"),
        ("서버", Some("한별"), "한별"),
        ("서버", Some("　"), "서버"),
        ("Backend", None, "Backend"),
    ] {
        if identity.is_some() {
            let saved = save(&pool, &ws, Some(id), settings(&ws, name, requested))
                .await
                .unwrap();
            assert_eq!(saved, id);
        }
        let row = sqlx::query(
            "SELECT d.name, a.id, a.name AS coordinator, a.name_overridden, d.home_id
             FROM department d
             JOIN actor a ON d.workspace_id = a.workspace_id AND d.coordinator_id = a.id
             JOIN conversation c ON d.workspace_id = c.workspace_id AND d.home_id = c.id
             WHERE d.id = ? AND a.kind = 'coordinator' AND c.kind = 'home'",
        )
        .bind(id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        let current = (row.get::<String, _>("id"), row.get::<String, _>("home_id"));
        assert_eq!(identity.get_or_insert_with(|| current.clone()), &current);
        assert_eq!(row.get::<&str, _>("name"), name);
        assert_eq!(row.get::<&str, _>("coordinator"), expected);
        assert_eq!(row.get::<bool, _>("name_overridden"), expected != name);
    }
    let history: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT action, before, after FROM activity
         WHERE actor_id = ? AND initiated_by = actor_id AND run_id IS NULL
           AND action IN ('department_renamed','coordinator_renamed') ORDER BY seq",
    )
    .bind(ws.actor_id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    let expected = [
        ("department_renamed", "개발", "백엔드"),
        ("coordinator_renamed", "개발", "백엔드"),
        ("coordinator_renamed", "백엔드", "한별"),
        ("department_renamed", "백엔드", "서버"),
        ("coordinator_renamed", "한별", "서버"),
        ("department_renamed", "서버", "Backend"),
        ("coordinator_renamed", "서버", "Backend"),
    ];
    assert_eq!(
        history,
        expected.map(|(a, b, c)| (a.into(), b.into(), c.into()))
    );
}

#[tokio::test]
async fn normalized_keys_are_workspace_local_and_settings_preserve_existing_worktrees() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let canonical = "Straße  한별";
    let equivalent = "ＳＴＲＡＳＳＥ　한별";
    save(&pool, &ws, None, settings(&ws, canonical, Some("별")))
        .await
        .unwrap();
    save(&pool, &other, None, settings(&other, equivalent, None))
        .await
        .unwrap();
    for department in [None, Some(team.id)] {
        assert_eq!(
            save(&pool, &ws, department, settings(&ws, equivalent, None)).await,
            Err(DepartmentNameTaken)
        );
        assert_eq!(
            save(&pool, &ws, department, settings(&other, "foreign", None)).await,
            Err(NotFound)
        );
    }
    for (name, coordinator) in [
        ("개발1", Some("ＴＡＮＳＹ")),
        ("tAnsy", Some("리드")),
        ("TANSY", None),
    ] {
        assert_eq!(
            save(&pool, &ws, Some(team.id), settings(&ws, name, coordinator)).await,
            Err(ActorNameTaken)
        );
    }
    let repository = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO repository (workspace_id, id, daemon_id, name) VALUES (?, ?, ?, 'new')",
    )
    .bind(ws.workspace_id.to_string())
    .bind(repository.to_string())
    .bind(ws.daemon_id.to_string())
    .execute(&pool)
    .await
    .unwrap();
    let mut replacement = settings(&ws, "개발1", Some("개발1"));
    replacement.repository_id = repository;
    replacement.runtime = Runtime::OpenCode;
    replacement.run_limit = 255.try_into().unwrap();
    save(&pool, &ws, Some(team.id), replacement).await.unwrap();
    let row = sqlx::query(
        "SELECT d.repository_id, d.runtime, d.run_limit, a.name_overridden,
                w.repository_id AS pinned, e.before, e.after
         FROM department d JOIN actor a ON a.id = d.coordinator_id
         JOIN worktree w ON w.id = ? JOIN activity e ON e.department_id = d.id
         WHERE d.id = ? AND e.action = 'department_updated'",
    )
    .bind(team.tree.to_string())
    .bind(team.id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        row.get::<String, _>("repository_id"),
        repository.to_string()
    );
    assert_eq!(row.get::<Runtime, _>("runtime"), Runtime::OpenCode);
    assert_eq!(row.get::<u8, _>("run_limit"), 255);
    assert!(row.get::<bool, _>("name_overridden"));
    assert_eq!(row.get::<String, _>("pinned"), ws.repository_id.to_string());
    for (column, limit) in [("before", 2), ("after", 255)] {
        let snapshot: serde_json::Value = serde_json::from_str(row.get(column)).unwrap();
        assert_eq!(snapshot["run_limit"], limit);
    }
}

#[tokio::test]
async fn dropped_settings_transaction_leaves_no_partial_creation() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let action = HumanAction::CreateDepartment {
        settings: settings(&ws, "Web", None),
    };
    let mut scope = owner(&pool, &ws, &action).await.unwrap();
    scope
        .create_department(settings(&ws, "Web", None))
        .await
        .unwrap();
    drop(scope);
    let counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM department), (SELECT count(*) FROM conversation),
                (SELECT count(*) FROM actor WHERE kind = 'coordinator'), (SELECT count(*) FROM activity)",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(counts, (0, 0, 0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn concurrent_assignments_exhaust_the_words_without_colliding_or_stealing_aliases() {
    let (_dir, pool) = database().await;
    let ws = Arc::new(TestWorkspace::create(&pool, IdentityId::new()).await);
    let team = Team::create(&pool, &ws, 1).await;
    save(
        &pool,
        &ws,
        Some(team.id),
        settings(&ws, "Ｊｕｎｉｐｅｒ", Some("ALDER")),
    )
    .await
    .unwrap();
    let mut issues = Vec::new();
    for number in 2..=42 {
        let issue = Uuid::new_v4();
        team.add_issue(&pool, &ws, issue, number).await;
        issues.push(issue);
    }
    let same = issues[0];
    issues.extend([same; 5]);
    let barrier = Arc::new(Barrier::new(issues.len()));
    let mut tasks = JoinSet::new();
    for issue in issues {
        let pool = pool.clone();
        let ws = Arc::clone(&ws);
        let barrier = Arc::clone(&barrier);
        tasks.spawn(async move {
            barrier.wait().await;
            (
                issue,
                assign(&pool, &ws, team.id, issue, false).await.unwrap(),
            )
        });
    }
    let mut same_id = None;
    while let Some(result) = tasks.join_next().await {
        let (issue, worker) = result.unwrap();
        if issue == same {
            assert_eq!(same_id.get_or_insert_with(|| worker.clone()), &worker);
        }
    }
    let workers: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, name_key FROM actor WHERE department_id = ? AND kind = 'worker'",
    )
    .bind(team.id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(workers.len(), 42);
    let keys: HashSet<_> = workers
        .iter()
        .map(|(name, key)| {
            assert_eq!(&name.to_lowercase(), key);
            key.as_str()
        })
        .collect();
    assert_eq!(keys.len(), workers.len());
    assert!(!keys.contains("juniper") && !keys.contains("alder"));
    assert_eq!(keys.iter().filter(|s| !s.contains(' ')).count(), 6);
    assert!(keys.contains("juniper 2") && keys.contains("tansy 6"));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM activity WHERE action = 'worker_assigned'"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        41
    );
    save(&pool, &ws, Some(team.id), settings(&ws, "Juniper", None))
        .await
        .unwrap();
}

#[tokio::test]
async fn only_a_fresh_start_after_termination_retires_the_worker_and_preserves_its_name() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let start = |fresh| assign(&pool, &ws, team.id, team.issue, fresh);
    for status in [
        "queued",
        "starting",
        "running",
        "waiting_approval",
        "canceling",
        "unknown",
    ] {
        sqlx::query("UPDATE run SET status = ?, credential_hash = NULL WHERE id = ?")
            .bind(status)
            .bind(team.worker_run.to_string())
            .execute(&pool)
            .await
            .unwrap();
        let expected = if status == "unknown" {
            RunUnknown
        } else {
            RunActive
        };
        assert_eq!(start(true).await, Err(expected), "{status}");
    }
    sqlx::query("UPDATE run SET status = 'failed', ended_at = 22 WHERE id = ?")
        .bind(team.worker_run.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(start(false).await.unwrap(), team.worker_id.to_string());

    let mut scope = owner(
        &pool,
        &ws,
        &HumanAction::StartIssue {
            issue_id: team.issue,
            fresh: true,
        },
    )
    .await
    .unwrap();
    scope
        .worker_for_issue(&team.id.to_string(), &team.issue.to_string(), true)
        .await
        .unwrap();
    drop(scope);
    assert_eq!(start(false).await.unwrap(), team.worker_id.to_string());
    let replacement = start(true).await.unwrap();
    assert_ne!(replacement, team.worker_id.to_string());
    assert_eq!(start(false).await.unwrap(), replacement);
    assert_ne!(start(true).await.unwrap(), replacement);
    let active: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT id, name, retired_at IS NOT NULL FROM actor WHERE issue_id = ? ORDER BY rowid",
    )
    .bind(team.issue.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(active.len(), 3);
    assert_eq!(
        active[0],
        (team.worker_id.to_string(), "Tansy".into(), true)
    );
    assert_eq!(active[1], (replacement, "Juniper".into(), true));
    assert_eq!(active[2].1, "Alder");
    assert!(!active[2].2);
    for (name, coordinator) in [
        ("새 이름", Some("Ｔａｎｓｙ")),
        ("TANSY", Some("별")),
        ("ＪＵＮＩＰＥＲ", None),
    ] {
        assert_eq!(
            save(&pool, &ws, Some(team.id), settings(&ws, name, coordinator)).await,
            Err(ActorNameTaken)
        );
    }
    let history: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, CASE WHEN action = 'worker_retired' THEN before ELSE after END
         FROM activity WHERE actor_id = ? AND initiated_by = actor_id AND run_id IS NULL
           AND issue_id = ? ORDER BY seq",
    )
    .bind(ws.actor_id.to_string())
    .bind(team.issue.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        history,
        [
            ("worker_retired".into(), active[0].0.clone()),
            ("worker_assigned".into(), active[1].0.clone()),
            ("worker_retired".into(), active[1].0.clone()),
            ("worker_assigned".into(), active[2].0.clone()),
        ]
    );
}

#[tokio::test]
async fn only_humans_change_settings_and_only_humans_or_this_coordinator_can_assign() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let other = TestWorkspace::create(&pool, ws.identity).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other_department = Team::create(&pool, &ws, 2).await;
    let foreign = Team::create(&pool, &other, 1).await;
    let issue_id = Uuid::new_v4();
    team.add_issue(&pool, &ws, issue_id, 2).await;
    let department = team.id.to_string();
    let mut human = owner(
        &pool,
        &ws,
        &HumanAction::StartIssue {
            issue_id,
            fresh: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        human
            .worker_for_issue(&department, &foreign.issue.to_string(), false)
            .await,
        Err(NotFound)
    );
    assert_eq!(
        human
            .worker_for_issue(&department, &other_department.issue.to_string(), false)
            .await,
        Err(NotFound)
    );
    assert_eq!(
        human
            .update_department(foreign.id, settings(&ws, "Web", None))
            .await,
        Err(NotFound)
    );
    assert_eq!(
        human.create_department(settings(&other, "Web", None)).await,
        Err(NotFound)
    );
    drop(human);
    for (credential, tool) in [
        (
            &team.worker,
            Tool::Comment {
                issue_id: team.issue,
                body: "Hi".into(),
            },
        ),
        (&team.coordinator, Tool::StartIssue { issue_id }),
    ] {
        let mut agent = execute(
            Scope::agent(&pool, credential, Uuid::new_v4(), &tool)
                .await
                .unwrap(),
        );
        assert_eq!(
            agent.create_department(settings(&ws, "New", None)).await,
            Err(Forbidden)
        );
        assert_eq!(
            agent
                .update_department(team.id, settings(&ws, "New", None))
                .await,
            Err(Forbidden)
        );
        assert_eq!(
            agent
                .worker_for_issue(&department, &issue_id.to_string(), true)
                .await,
            Err(Forbidden)
        );
        if matches!(tool, Tool::Comment { .. }) {
            assert_eq!(
                agent
                    .worker_for_issue(&department, &team.issue.to_string(), false)
                    .await,
                Err(Forbidden)
            );
            continue;
        }
        assert_eq!(
            agent
                .worker_for_issue(
                    &other_department.id.to_string(),
                    &other_department.issue.to_string(),
                    false
                )
                .await,
            Err(NotFound)
        );
        let id = agent
            .worker_for_issue(&department, &issue_id.to_string(), false)
            .await
            .unwrap();
        agent
            .commit(receipt(team.id, Some(issue_id), None))
            .await
            .unwrap();
        let log: (String, String, String, String) = sqlx::query_as(
            "SELECT actor_id, run_id, initiated_by, after FROM activity WHERE issue_id = ? AND action = 'worker_assigned'",
        ).bind(issue_id.to_string()).fetch_one(&pool).await.unwrap();
        assert_eq!(
            log,
            (
                team.coordinator_id.to_string(),
                team.coordinator_run.to_string(),
                ws.actor_id.to_string(),
                id
            )
        );
    }
}

// Message insertion belongs to the issue module. Seed the exact comment
// its dispatcher will have inserted before calling store_mentions.
async fn comment(
    pool: &SqlitePool,
    ws: &TestWorkspace,
    team: &Team,
    issue: Option<Uuid>,
    author: ActorKind,
    body: &str,
) -> Result<(bool, Uuid), ErrorCode> {
    let (actor, run, credential) = match author {
        ActorKind::Human => (ws.actor_id, None, None),
        ActorKind::Coordinator => (
            team.coordinator_id,
            Some(team.coordinator_run),
            Some(&team.coordinator),
        ),
        ActorKind::Worker => (team.worker_id, Some(team.worker_run), Some(&team.worker)),
        ActorKind::System => unreachable!(),
    };
    let message = Uuid::new_v4();
    let issue_id = issue.map(|i| i.to_string());
    sqlx::query(
        "INSERT INTO message (workspace_id, id, conversation_id, actor_id, run_id, initiated_by, body, created_at)
         SELECT workspace_id, ?, id, ?, ?, ?, ?, 100 FROM conversation
         WHERE workspace_id = ? AND department_id = ? AND issue_id IS ?",
    )
    .bind(message.to_string()).bind(actor.to_string()).bind(run.map(|id| id.to_string()))
    .bind(ws.actor_id.to_string()).bind(body).bind(ws.workspace_id.to_string())
    .bind(team.id.to_string()).bind(&issue_id).execute(pool).await.unwrap();
    let mut scope = if let Some(credential) = credential {
        let tool = Tool::Comment {
            issue_id: issue.unwrap(),
            body: body.into(),
        };
        execute(Scope::agent(pool, credential, Uuid::new_v4(), &tool).await?)
    } else {
        let action = match issue {
            Some(issue_id) => HumanAction::Comment {
                stream: None,
                issue_id,
                body: body.into(),
            },
            None => HumanAction::Chat {
                department_id: team.id,
                body: body.into(),
            },
        };
        owner(pool, ws, &action).await?
    };
    let trigger = scope
        .store_mentions(
            &team.id.to_string(),
            issue_id.as_deref(),
            &message.to_string(),
            body,
        )
        .await?;
    scope.commit(receipt(team.id, issue, Some(message))).await?;
    Ok((trigger, message))
}

async fn mentions(pool: &SqlitePool, message: Uuid) -> Vec<(String, MentionKind, String)> {
    sqlx::query_as(
        "SELECT substr(m.body, x.start + 1, x.end - x.start), x.kind, x.actor_id
         FROM message_mention x JOIN message m ON m.workspace_id = x.workspace_id AND m.id = x.message_id
         WHERE x.message_id = ? ORDER BY x.start",
    ).bind(message.to_string()).fetch_all(pool).await.unwrap()
}

#[tokio::test]
async fn mentions_preserve_unicode_scalar_ranges_and_actor_ids_through_renames() {
    use MentionKind::{Coordinator, Department, Worker};
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    save(
        &pool,
        &ws,
        Some(team.id),
        settings(&ws, "한별", Some("İpek")),
    )
    .await
    .unwrap();
    let text = "🦉 @한별! (@한별), @İpek @I\u{0307}pek… @ＴＡＮＳＹ.";
    let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, text)
        .await
        .unwrap();
    assert!(trigger);
    save(&pool, &ws, Some(team.id), settings(&ws, "Backend", None))
        .await
        .unwrap();
    let lead = team.coordinator_id.to_string();
    let ranges = mentions(&pool, id).await;
    assert_eq!(
        ranges,
        [
            ("@한별".into(), Department, lead.clone()),
            ("@한별".into(), Department, lead.clone()),
            ("@İpek".into(), Coordinator, lead.clone()),
            ("@I\u{0307}pek".into(), Coordinator, lead.clone()),
            ("@ＴＡＮＳＹ".into(), Worker, team.worker_id.to_string()),
        ]
    );
    let first: (i64, i64, String, String) = sqlx::query_as(
        "SELECT x.start, x.end, a.name, m.body FROM message_mention x
         JOIN message m ON m.id = x.message_id JOIN actor a ON a.id = x.actor_id
         WHERE x.message_id = ? ORDER BY x.start LIMIT 1",
    )
    .bind(id.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(first, (2, 5, "Backend".into(), text.into()));
    let text = "@Backend, @한별 @İpek";
    let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, text)
        .await
        .unwrap();
    assert!(trigger);
    assert_eq!(
        mentions(&pool, id).await,
        [("@Backend".into(), Coordinator, lead)]
    );
}

#[tokio::test]
async fn quoted_names_support_escaped_quotes_and_slashes_and_do_not_match_substrings() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    save(
        &pool,
        &ws,
        Some(team.id),
        settings(&ws, "두 단어", Some(r#"Lead "Q"\R"#)),
    )
    .await
    .unwrap();
    let text = r#"@"두　 단어", @"LEAD \"Q\"\\R"!"#;
    let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, text)
        .await
        .unwrap();
    assert!(trigger);
    let actor = team.coordinator_id.to_string();
    assert_eq!(
        mentions(&pool, id).await,
        [
            (
                r#"@"두　 단어""#.into(),
                MentionKind::Department,
                actor.clone()
            ),
            (
                r#"@"LEAD \"Q\"\\R""#.into(),
                MentionKind::Coordinator,
                actor
            ),
        ]
    );
    let invalid = r#"@두 단어 @"두 단어"가 @"LEAD \"Q\"\R" test@"두 단어" @Tansy2
        @Tansy-back @Tansy_dev @Tansy.domain @Tansy@abc @@Tansy foo@Tansy "foo"@Tansy
        @Tansy님 @Tansy's @"Tansy"worker @"no closing @Tansy"#;
    let (trigger, id) = comment(
        &pool,
        &ws,
        &team,
        Some(team.issue),
        ActorKind::Human,
        invalid,
    )
    .await
    .unwrap();
    assert!(!trigger);
    assert!(mentions(&pool, id).await.is_empty());
}

#[tokio::test]
async fn triggers_require_a_human_issue_comment_and_targets_are_local_and_current() {
    use ActorKind::{Coordinator, Human, Worker};
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other = Team::create(&pool, &ws, 2).await;
    let issue = Uuid::new_v4();
    team.add_issue(&pool, &ws, issue, 2).await;
    for (author, target, trigger, count) in [
        (Human, Some(team.issue), true, 2),
        (Human, None, false, 1),
        (Coordinator, Some(team.issue), false, 2),
        (Worker, Some(team.issue), false, 2),
    ] {
        let (actual, id) = comment(&pool, &ws, &team, target, author, "@개발1 @Tansy @개발2")
            .await
            .unwrap();
        assert_eq!(actual, trigger);
        assert_eq!(mentions(&pool, id).await.len(), count);
    }
    let text = "@Tansy @개발2";
    for (target, expected) in [(team.issue, true), (issue, false)] {
        let (actual, _) = comment(&pool, &ws, &team, Some(target), Human, text)
            .await
            .unwrap();
        assert_eq!(actual, expected);
    }
    sqlx::query(
        "UPDATE run SET status = 'succeeded', credential_hash = NULL, ended_at = 10 WHERE id = ?",
    )
    .bind(team.worker_run.to_string())
    .execute(&pool)
    .await
    .unwrap();
    assign(&pool, &ws, team.id, team.issue, true).await.unwrap();
    let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), Human, text)
        .await
        .unwrap();
    assert!(!trigger);
    assert!(mentions(&pool, id).await.is_empty());

    let mut scope = owner(
        &pool,
        &ws,
        &HumanAction::Comment {
            stream: None,
            issue_id: team.issue,
            body: text.into(),
        },
    )
    .await
    .unwrap();
    for (department, target, body) in [
        (team.id, team.issue, "@개발1"),
        (team.id, issue, text),
        (other.id, team.issue, text),
    ] {
        assert_eq!(
            scope
                .store_mentions(
                    &department.to_string(),
                    Some(&target.to_string()),
                    &id.to_string(),
                    body
                )
                .await,
            Err(NotFound)
        );
    }
    drop(scope);
    let tool = Tool::Comment {
        issue_id: team.issue,
        body: text.into(),
    };
    let mut agent = execute(
        Scope::agent(&pool, &team.coordinator, Uuid::new_v4(), &tool)
            .await
            .unwrap(),
    );
    assert_eq!(
        agent
            .store_mentions(
                &team.id.to_string(),
                Some(&team.issue.to_string()),
                &id.to_string(),
                text
            )
            .await,
        Err(NotFound)
    );
}

async fn store_result(pool: &SqlitePool, ws: &TestWorkspace, team: &Team, body: &str) -> Uuid {
    let id = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO message (workspace_id, id, conversation_id, actor_id, run_id, initiated_by, kind, body, created_at)
         VALUES (?, ?, ?, ?, ?, ?, 'result', ?, 22)",
    ).bind(ws.workspace_id.to_string()).bind(id.to_string()).bind(team.thread.to_string())
        .bind(team.worker_id.to_string()).bind(team.worker_run.to_string()).bind(ws.actor_id.to_string())
        .bind(body).execute(&mut *tx).await.unwrap();
    store_result_mentions(
        &mut tx,
        &ws.workspace_id.to_string(),
        &id.to_string(),
        false,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

#[tokio::test]
async fn excess_comment_mentions_fail_atomically_and_results_keep_their_unformatted_remainder() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let text = "@개발1 ".repeat(65);
    assert_eq!(
        comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, &text).await,
        Err(InvalidInput)
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM message_mention")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    let result = text + &"🦉".repeat(16_384);
    let id = store_result(&pool, &ws, &team, &result).await;
    assert_eq!(mentions(&pool, id).await.len(), 64);
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT body FROM message WHERE id = ?")
            .bind(id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap(),
        result
    );
}

#[tokio::test]
async fn bare_names_accept_unicode_marks_and_sentence_punctuation_for_people_and_agents() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    save(
        &pool,
        &ws,
        Some(team.id),
        settings(&ws, "เว็บ", Some("ليلى")),
    )
    .await
    .unwrap();
    let lead = team.coordinator_id.to_string();
    for author in [ActorKind::Human, ActorKind::Coordinator, ActorKind::Worker] {
        let text = "@เว็บ @ليلى، @ليلى؟";
        let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), author, text)
            .await
            .unwrap();
        assert_eq!(trigger, author == ActorKind::Human);
        assert_eq!(
            mentions(&pool, id).await,
            [
                ("@เว็บ".into(), MentionKind::Department, lead.clone()),
                ("@ليلى".into(), MentionKind::Coordinator, lead.clone()),
                ("@ليلى".into(), MentionKind::Coordinator, lead.clone()),
            ]
        );
    }
}

#[tokio::test]
async fn quoted_addresses_and_ambiguous_punctuation_do_not_trigger_workers() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    for text in [
        r#""@Tansy"@example.com"#,
        r#"Use "fix" then "@Tansy"@example.com"#,
        r#""foo "@Tansy"#,
        r#"mailto:"foo "@Tansy"#,
        r#""one @Tansy two"@example.com"#,
        r#""one \" @Tansy two"@example.com"#,
        r#"@Tansy"@example.com"#,
        "@Tansy.@example.com",
    ] {
        let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, text)
            .await
            .unwrap();
        assert!(!trigger, "{text}");
        assert!(mentions(&pool, id).await.is_empty(), "{text}");
    }
    for text in [
        r#"Use "fix" then "@Tansy""#,
        r#"Use "fix \"this\"" then "@Tansy""#,
        r#"Use "fix" then @"Tansy""#,
    ] {
        let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, text)
            .await
            .unwrap();
        assert!(trigger, "{text}");
        let found = mentions(&pool, id).await;
        assert_eq!(found.len(), 1, "{text}");
        assert_eq!(found[0].2, team.worker_id.to_string(), "{text}");
    }
    for text in ["@Tansy, @개발1", "@Tansy,@개발1"] {
        let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), ActorKind::Human, text)
            .await
            .unwrap();
        assert!(trigger);
        assert_eq!(mentions(&pool, id).await.len(), 2, "{text}");
    }
}

#[tokio::test]
async fn result_length_limit_cannot_turn_a_domain_prefix_into_a_worker_mention() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let body = " ".repeat(16_378) + "@Tansy.domain";
    let id = store_result(&pool, &ws, &team, &body).await;
    assert!(mentions(&pool, id).await.is_empty());

    let other = Team::create(&pool, &ws, 2).await;
    let body = " ".repeat(16_378) + "@Tansy";
    let id = store_result(&pool, &ws, &other, &body).await;
    assert_eq!(
        mentions(&pool, id).await,
        [(
            "@Tansy".into(),
            MentionKind::Worker,
            other.worker_id.to_string()
        )]
    );
}

#[tokio::test]
async fn internal_joiners_are_part_of_the_bare_name_and_must_match_exactly() {
    let (_dir, pool) = database().await;
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let department = "نرم\u{200c}افزار";
    let coordinator = "क्\u{200d}ष";
    save(
        &pool,
        &ws,
        Some(team.id),
        settings(&ws, department, Some(coordinator)),
    )
    .await
    .unwrap();
    let text = format!("@{department} @{coordinator}");
    let lead = team.coordinator_id.to_string();
    for author in [ActorKind::Human, ActorKind::Worker] {
        let (trigger, id) = comment(&pool, &ws, &team, Some(team.issue), author, &text)
            .await
            .unwrap();
        assert_eq!(trigger, author == ActorKind::Human);
        assert_eq!(
            mentions(&pool, id).await,
            [
                (
                    format!("@{department}"),
                    MentionKind::Department,
                    lead.clone()
                ),
                (
                    format!("@{coordinator}"),
                    MentionKind::Coordinator,
                    lead.clone()
                ),
            ]
        );
    }
    let invalid = "@نرمافزار @نرم\u{200d}افزار @क्ष @क्\u{200c}ष @Tan\u{200c}sy @Tansy\u{200d}";
    let (trigger, id) = comment(
        &pool,
        &ws,
        &team,
        Some(team.issue),
        ActorKind::Human,
        invalid,
    )
    .await
    .unwrap();
    assert!(!trigger);
    assert!(mentions(&pool, id).await.is_empty());
}
