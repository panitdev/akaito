use super::*;
use akaito_protocol::{ActorKind, MAX_RECENT, RecentMessage};

async fn worker(machine: &Machine, issue: Uuid, key: u8) -> Start {
    let run = machine.start(issue).await;
    let job = machine.next().await;
    assert_eq!(job.run_id, run);
    assert_eq!(machine.ack(&job, key).await, Ok(true));
    machine.send(run, 1, turn(&job, false)).await;
    job
}

async fn complete(machine: &Machine, key: u8) -> Start {
    let job = worker(machine, machine.issue().await, key).await;
    machine
        .send(job.run_id, 2, finish(Outcome::Succeeded))
        .await;
    job
}

fn notice(job: &Start, name: &str) -> RecentMessage {
    let issue = job.issue.as_ref().unwrap();
    RecentMessage {
        role: ActorKind::System,
        name: name.into(),
        text: format!(
            "#{} {} — {} (succeeded)",
            issue.number, issue.title, job.actor_name
        ),
    }
}

#[tokio::test]
async fn home_prompt_freezes_new_local_notices_and_never_steers_or_continues_for_a_notice() {
    let (_dir, pool) = database().await;
    let mut machine = Machine::create(&pool).await;
    let foreign = Machine::create(&pool).await;
    let prior = complete(&machine, 1).await;
    let (home, _) = machine.chat("go").await;
    let lead = machine.next().await;
    assert!(lead.recent == [notice(&prior, "Akaito")]);
    assert_eq!(machine.ack(&lead, 2).await, Ok(true));
    machine.send(home, 1, turn(&lead, false)).await;

    let during = complete(&machine, 3).await;
    complete(&foreign, 4).await;
    let mut settings = machine.settings();
    settings.name = "Other".into();
    let department = machine
        .act(HumanAction::CreateDepartment { settings })
        .await;
    let elsewhere = id(machine
        .act(HumanAction::CreateIssue {
            department_id: department.department_id.parse().unwrap(),
            title: "unrelated".into(),
            body: String::new(),
            origin_message_id: None,
        })
        .await
        .issue_id);
    let unrelated = worker(&machine, elsewhere, 5).await;
    machine
        .send(unrelated.run_id, 2, finish(Outcome::Succeeded))
        .await;

    let after = worker(&machine, machine.issue().await, 6).await;
    let (_, first) = machine.chat("  next\n").await;
    assert!(matches!(machine.job(false, &[home]).await, Job::Idle {}));
    assert!(machine.send(home, 2, finish(Outcome::Succeeded)).await);
    let frozen = machine.job(false, &[]).await;
    assert!(
        frozen
            == Job::Input {
                run_id: home,
                message_id: first,
                mode: InputMode::Prompt,
                body: "  next\n".into(),
                notices: vec![notice(&during, "Akaito")],
            }
    );
    machine
        .send(after.run_id, 2, finish(Outcome::Succeeded))
        .await;
    sqlx::query("UPDATE actor SET name = 'System' WHERE workspace_id = ? AND kind = 'system'")
        .bind(machine.ws.workspace_id.to_string())
        .execute(&pool)
        .await
        .unwrap();
    machine.link = connect(&pool, machine.ws.workspace_id, machine.ws.daemon_id).await;
    assert!(machine.job(false, &[]).await == frozen);
    input_ack(&pool, machine.link, home, first).await.unwrap();
    machine.send(home, 3, turn(&lead, true)).await;

    // The notice waits for a prompt even when the active turn accepts steering.
    assert!(matches!(machine.job(false, &[home]).await, Job::Idle {}));
    let (_, second) = machine.chat("second").await;
    assert!(
        machine.job(false, &[home]).await
            == Job::Input {
                run_id: home,
                message_id: second,
                mode: InputMode::Steer,
                body: "second".into(),
                notices: vec![],
            }
    );
    assert!(machine.send(home, 4, finish(Outcome::Succeeded)).await);
    assert!(
        machine.job(false, &[]).await
            == Job::Input {
                run_id: home,
                message_id: second,
                mode: InputMode::Prompt,
                body: "second".into(),
                notices: vec![notice(&after, "System")],
            }
    );
    input_ack(&pool, machine.link, home, second).await.unwrap();
    machine.send(home, 5, turn(&lead, false)).await;

    let last = worker(&machine, machine.issue().await, 7).await;
    let (_, third) = machine.chat("third").await;
    assert!(machine.send(home, 6, finish(Outcome::Succeeded)).await);
    let empty = machine.job(false, &[]).await;
    assert!(matches!(&empty, Job::Input { notices, .. } if notices.is_empty()));
    machine
        .send(last.run_id, 2, finish(Outcome::Succeeded))
        .await;
    assert!(machine.job(false, &[]).await == empty);
    input_ack(&pool, machine.link, home, third).await.unwrap();
    machine.send(home, 7, turn(&lead, false)).await;
    assert!(!machine.send(home, 8, finish(Outcome::Succeeded)).await);
    assert!(matches!(machine.job(true, &[]).await, Job::Idle {}));
    machine.chat("what changed?").await;
    assert!(
        machine
            .next()
            .await
            .recent
            .contains(&notice(&last, "System"))
    );
}

#[tokio::test]
async fn continuation_keeps_only_the_latest_notices_and_advances_past_older_ones() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    let (home, _) = machine.chat("go").await;
    let lead = machine.next().await;
    assert_eq!(machine.ack(&lead, 1).await, Ok(true));
    machine.send(home, 1, turn(&lead, false)).await;
    let mut all = Vec::new();
    for i in 0..MAX_RECENT + 2 {
        let finished = complete(&machine, i as u8 + 2).await;
        all.push(notice(&finished, "Akaito"));
    }
    let (_, message) = machine.chat("now").await;
    assert!(machine.send(home, 2, finish(Outcome::Succeeded)).await);
    let Job::Input { notices, .. } = machine.job(false, &[]).await else {
        panic!("expected input")
    };
    assert!(notices == all[2..]);
    input_ack(&pool, machine.link, home, message).await.unwrap();
    machine.send(home, 3, turn(&lead, false)).await;
    machine.chat("more").await;
    assert!(machine.send(home, 4, finish(Outcome::Succeeded)).await);
    assert!(
        matches!(machine.job(false, &[]).await, Job::Input { notices, .. } if notices.is_empty())
    );
}

#[tokio::test]
async fn worker_continuations_have_no_home_context() {
    let (_dir, pool) = database().await;
    let machine = Machine::create(&pool).await;
    complete(&machine, 1).await;
    let issue_id = machine.issue().await;
    let job = worker(&machine, issue_id, 2).await;
    let receipt = machine
        .act(HumanAction::Comment {
            stream: None,
            issue_id,
            body: "continue".into(),
        })
        .await;
    assert!(
        machine
            .send(job.run_id, 2, finish(Outcome::Succeeded))
            .await
    );
    assert!(
        machine.job(false, &[]).await
            == Job::Input {
                run_id: job.run_id,
                message_id: id(receipt.message_id),
                mode: InputMode::Prompt,
                body: "continue".into(),
                notices: vec![],
            }
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM home_notice_context")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn older_active_homes_receive_a_scoped_cursor_and_workers_cannot_own_one() {
    use sqlx::migrate::Migrate;
    use support::Team;

    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let migrations = sqlx::migrate!();
    {
        let mut db = pool.acquire().await.unwrap();
        db.ensure_migrations_table().await.unwrap();
        for migration in migrations.iter().filter(|m| m.version < 7) {
            db.apply(migration).await.unwrap();
        }
    }
    let ws = TestWorkspace::create(&pool, IdentityId::new()).await;
    let team = Team::create(&pool, &ws, 1).await;
    let other = TestWorkspace::create(&pool, IdentityId::new()).await;
    let foreign = Team::create(&pool, &other, 2).await;
    migrations.run(&pool).await.unwrap();
    let contexts: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT run_id, through_seq, notices FROM home_notice_context WHERE workspace_id = ?",
    )
    .bind(ws.workspace_id.to_string())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        contexts,
        [(team.coordinator_run.to_string(), 0, "[]".into())]
    );
    for run in [team.worker_run, foreign.coordinator_run] {
        assert!(
            sqlx::query(
                "INSERT INTO home_notice_context (workspace_id, department_id, run_id, through_seq)
             VALUES (?, ?, ?, 0)",
            )
            .bind(ws.workspace_id.to_string())
            .bind(team.id.to_string())
            .bind(run.to_string())
            .execute(&pool)
            .await
            .is_err()
        );
    }
    assert!(
        sqlx::query("UPDATE home_notice_context SET message_id = ? WHERE workspace_id = ?",)
            .bind(foreign.origin.to_string())
            .bind(ws.workspace_id.to_string())
            .execute(&pool)
            .await
            .is_err()
    );
}
