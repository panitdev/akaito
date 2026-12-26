//! Real outbound driver, local MCP and server. Only the runtime is scripted.
use super::{Instance, owner::Owner, pair};
use akaito_daemon::{
    Error, Pairing, Store, driver, git, journal, link::Link, runtime::fake::Config,
};
use akaito_protocol::Server;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command, time::Duration};
use tokio::time::{interval, timeout};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(15);
const SCRIPT: &str = r#"{
    "coordinator": [[
        {"type":"create_issue","title":"Check the draft","body":""},
        {"type":"start_issue"},
        {"type":"finish","outcome":"succeeded","result":"Started"}
    ]],
    "worker": [[
        {"type":"read_issue"},
        {"type":"progress","summary":"Reading","update":"Checking","result":"Checked"},
        {"type":"approval","summary":"Post findings?","timeout_ms":60000},
        {"type":"comment","body":"Looks good"},
        {"type":"finish","outcome":"succeeded","result":"Checked"}
    ],[
        {"type":"echo"},
        {"type":"request_review"},
        {"type":"finish","outcome":"succeeded","result":"Ready for review"}
    ]],
    "continued_worker": [[
        {"type":"request_review"},
        {"type":"finish","outcome":"succeeded","result":"Rechecked"}
    ]]
}"#;

fn fixture_git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(repo)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "fixture git {}", args[0]);
    String::from_utf8(output.stdout).unwrap()
}

pub(super) fn items(page: &Value) -> &[Value] {
    page["items"].as_array().unwrap()
}

pub(super) fn id(value: &Value) -> Uuid {
    value.as_str().unwrap().parse().unwrap()
}

async fn wait_for<T>(what: &str, mut poll: impl AsyncFnMut() -> Option<T>) -> T {
    timeout(LIMIT, async {
        let mut tick = interval(Duration::from_millis(20));
        loop {
            tick.tick().await;
            if let Some(value) = poll().await {
                return value;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

// A server commit can precede its acknowledgement. Wait for the journal too.
async fn completed(owner: &Owner<'_>, store: &Store, run: Uuid) -> Value {
    let state = wait_for("terminal acknowledgement", async || {
        let state = journal::state(store, run).await.unwrap()?;
        (state.phase == journal::Phase::Terminal).then_some(state)
    })
    .await;
    let page = owner.get(&format!("runs/{run}/events")).await;
    assert_eq!(state.acked, state.through);
    assert_eq!(page["next_after"], state.acked);
    assert_eq!(
        items(&page).last().unwrap()["event"],
        json!({"type":"turn_finished","outcome":"succeeded"})
    );
    page
}

pub(super) async fn pair_project(
    app: &Instance,
    owner: &Owner<'_>,
    store: &Store,
    origin: String,
    repo: &Path,
) -> (Uuid, Uuid) {
    let issued = app
        .expect(owner.request("pairing-codes", Some(json!({}))), 201)
        .await;
    let mut link = Link::connect(&format!("http://{}", app.addr))
        .await
        .unwrap();
    let Server::Paired {
        workspace_id,
        daemon_id,
        token,
    } = link
        .request(&pair(issued["code"].as_str().unwrap()))
        .await
        .unwrap()
    else {
        panic!("expected pairing response");
    };
    assert_eq!(workspace_id, owner.workspace);
    store
        .save_pairing(&Pairing {
            origin,
            workspace_id,
            daemon_id,
            token,
        })
        .await
        .unwrap();

    fs::create_dir(repo).unwrap();
    fixture_git(repo, &["init", "--initial-branch=main", "--template="]);
    let original = repo.join("draft");
    fs::write(&original, "base").unwrap();
    fixture_git(repo, &["add", "draft"]);
    fixture_git(repo, &["commit", "-m", "fixture"]);
    fs::write(&original, "owner edit").unwrap();
    let repository = git::register(store, repo).await.unwrap().repository_id;
    (daemon_id, repository)
}

#[tokio::test]
async fn paired_driver_runs_a_coordinator_and_continues_its_worker_in_place() {
    let app = Instance::start().await;
    let owner = Owner::new(&app, "mina").await;
    let other = Owner::new(&app, "jun").await;
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("d")).await.unwrap();
    let repo = tmp.path().join("project");
    let (daemon_id, repository) =
        pair_project(&app, &owner, &store, format!("http://{}", app.addr), &repo).await;
    let script = tmp.path().join("script.json");
    fs::write(&script, SCRIPT).unwrap();
    let driver = tokio::spawn(driver::run(
        store.clone(),
        Config::load(Some(&script)).unwrap(),
    ));

    let machine = wait_for("repository registration", async || {
        let page = owner.get("machines").await;
        let machine = items(&page).first()?;
        machine["repositories"][0]
            .is_object()
            .then(|| machine.clone())
    })
    .await;
    assert_eq!(machine["id"], json!(daemon_id));
    assert_eq!(machine["status"], "online");
    assert_eq!(
        machine["repositories"],
        json!([{"id":repository,"name":"project","default_branch":"main"}])
    );

    let action = |body| app.expect(owner.action(Uuid::new_v4(), &body), 200);
    let created = action(json!({"action":"create_department","settings":{
        "name":"개발","repository_id":repository,"runtime":"fake"
    }}))
    .await;
    let department = id(&created["department_id"]);
    let chat =
        action(json!({"action":"chat","department_id":department,"body":"Check the draft"})).await;
    completed(&owner, &store, id(&chat["run_id"])).await;
    let home_path = format!("departments/{department}");
    let home = owner.get(&home_path).await;
    let coordinator = &home["department"]["coordinator"];
    assert_eq!(coordinator["kind"], "coordinator");
    let reply = &items(&home["thread"]["messages"])[1];
    assert_eq!(reply["actor"], *coordinator);
    assert_eq!(reply["run_id"], chat["run_id"]);
    assert_eq!(reply["initiated_by"]["id"], json!(owner.actor));
    assert_eq!(reply["body"], "Started");

    let pending = wait_for("worker approval", async || {
        items(&owner.get("approvals").await).first().cloned()
    })
    .await;
    let issue_id = id(&pending["issue_id"]);
    let run = id(&pending["run_id"]);
    let issue_path = format!("issues/{issue_id}");
    let detail = owner.get(&issue_path).await;
    let issue = &detail["issue"];
    let worker = &issue["worker"];
    let attempt = &issue["latest_run"];
    assert_eq!(issue["opened_by"], *coordinator);
    assert_eq!(issue["run_id"], chat["run_id"]);
    assert_eq!(issue["origin_message_id"], chat["message_id"]);
    assert_eq!(issue["initiated_by"]["id"], json!(owner.actor));
    assert_eq!(issue["status"], "in_progress");
    assert_eq!(worker["kind"], "worker");
    assert!(!worker["name"].as_str().unwrap().is_empty());
    assert_eq!(worker["id"], pending["actor_id"]);
    assert_eq!(attempt["actor"], *worker);
    assert_eq!(attempt["id"], pending["run_id"]);
    assert_eq!(attempt["parent_run_id"], chat["run_id"]);
    assert_eq!(attempt["initiated_by"]["id"], json!(owner.actor));
    assert_eq!(attempt["status"], "waiting_approval");
    assert!(items(&detail["thread"]["messages"]).is_empty());

    let progress = owner.get(&format!("runs/{run}/events")).await;
    let events = items(&progress);
    assert_eq!(events[0]["event"]["history_lost"], false);
    assert!(
        events
            .iter()
            .any(|row| row["event"] == json!({"type":"tool_updated","summary":"Checking"}))
    );
    let request = &events.last().unwrap()["event"];
    assert_eq!(request["type"], "request_pending");
    assert_eq!(request["approval_id"], pending["id"]);
    assert_eq!(request["summary"], "Post findings?");

    let follow_up =
        action(json!({"action":"comment","issue_id":issue_id,"body":"검토 요청"})).await;
    assert_eq!(follow_up["delivery"], "queued");
    let decision = format!("approvals/{}/decision", id(&pending["id"]));
    let grant = |user: &Owner| user.request(&decision, Some(json!({"decision":"allow_once"})));
    app.not_found(grant(&other)).await;
    app.expect(grant(&owner), 200).await;
    let events = completed(&owner, &store, run).await;
    assert!(
        items(&events)
            .iter()
            .any(|row| row["event"] == json!({"type":"text_delta","text":"검토 요청"}))
    );
    let history = owner.get(&format!("approvals?run_id={run}")).await;
    let answer = &items(&history)[0];
    assert_eq!(answer["id"], pending["id"]);
    assert_eq!(answer["decided_by"], json!(owner.actor));
    assert_eq!(answer["allowed"], true);

    let finished = owner.get(&issue_path).await;
    assert_eq!(finished["issue"]["status"], "in_review");
    let thread = &finished["thread"];
    let [input, comment, result] = items(&thread["messages"]) else {
        panic!("expected one follow-up, one worker comment and one result");
    };
    assert_eq!(input["id"], follow_up["message_id"]);
    assert_eq!(input["actor"]["id"], json!(owner.actor));
    assert_eq!(input["delivery"], "delivered");
    assert_eq!(input["delivery_run_id"], json!(run));
    assert_eq!(comment["kind"], "comment");
    assert_eq!(comment["body"], "Looks good");
    assert_eq!(result["kind"], "result");
    assert_eq!(result["body"], "Ready for review");
    let review = items(&thread["activity"])
        .iter()
        .find(|a| a["action"] == "status_changed" && a["after"] == "in_review")
        .unwrap();
    for row in [comment, result, review] {
        assert_eq!(row["actor"], *worker);
        assert_eq!(row["run_id"], json!(run));
        assert_eq!(row["initiated_by"]["id"], json!(owner.actor));
    }

    // The fake cannot edit files. Leave an uncommitted change between attempts.
    let branch = detail["branch"].as_str().unwrap();
    let tree: Uuid = branch.strip_prefix("akaito/").unwrap().parse().unwrap();
    let checkout = store.dir().join("worktrees").join(tree.to_string());
    let draft = checkout.join("draft");
    assert_eq!(fs::read_to_string(&draft).unwrap(), "base");
    fs::write(&draft, "retained edit").unwrap();
    let next = action(json!({"action":"start_issue","issue_id":issue_id})).await;
    let continued = id(&next["run_id"]);
    assert_ne!(continued, run);
    let events = completed(&owner, &store, continued).await;
    assert_eq!(items(&events)[0]["event"]["history_lost"], true);
    let resumed = owner.get(&issue_path).await;
    assert_eq!(resumed["branch"], branch);
    assert_eq!(resumed["issue"]["worker"], *worker);
    let latest = &resumed["issue"]["latest_run"];
    assert_eq!(latest["id"], json!(continued));
    assert_eq!(latest["actor"], *worker);
    assert_eq!(latest["initiated_by"]["id"], json!(owner.actor));
    assert!(latest.get("parent_run_id").is_some_and(Value::is_null));
    assert_eq!(latest["status"], "succeeded");
    let result = items(&resumed["thread"]["messages"]).last().unwrap();
    assert_eq!(result["kind"], "result");
    assert_eq!(result["actor"], *worker);
    assert_eq!(result["run_id"], json!(continued));
    assert_eq!(result["body"], "Rechecked");

    let home = owner.get(&home_path).await;
    assert_eq!(items(&home["thread"]["attempts"]).len(), 1);
    let [_, _, first, second] = items(&home["thread"]["messages"]) else {
        panic!("expected one linked notice per worker attempt");
    };
    for (notice, source) in [(first, run), (second, continued)] {
        assert_eq!(notice["kind"], "notice");
        assert_eq!(notice["actor"]["kind"], "system");
        assert_eq!(notice["initiated_by"]["id"], json!(owner.actor));
        assert_eq!(notice["linked_issue_id"], json!(issue_id));
        assert_eq!(notice["source_run_id"], json!(source));
    }

    let revoke = format!("machines/{daemon_id}/revoke");
    app.expect(owner.request(&revoke, Some(json!({}))), 200)
        .await;
    assert_eq!(
        timeout(LIMIT, driver).await.unwrap().unwrap(),
        Err(Error::Revoked)
    );
    store.try_lock().unwrap().unlock().unwrap();
    for (dir, head, edit) in [
        (&repo, "main", "owner edit"),
        (&checkout, branch, "retained edit"),
    ] {
        assert_eq!(fs::read_to_string(dir.join("draft")).unwrap(), edit);
        assert_eq!(
            fixture_git(dir, &["status", "--porcelain", "--branch"]),
            format!("## {head}\n M draft\n")
        );
    }
}
