//! Run with scripts/native-flow cargo run --locked --manifest-path desktop/Cargo.toml --example native_flow
use akaito_desktop::{Owner, Session, local::Operation, model::Step};
use serde_json::json;
use std::{
    env,
    io::{self, Write},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use uuid::Uuid;

fn wait<T>(mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(Instant::now() < deadline, "native flow timed out");
        sleep(Duration::from_millis(150));
    }
}
fn pair_local(api: &Owner, origin: &str) {
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf, process::Child};
    struct Machine(PathBuf, Option<Child>);
    impl Drop for Machine {
        fn drop(&mut self) {
            if let Some(child) = self.1.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let cli = env::var_os("AKAITO_TEST_DAEMON")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/debug/akaito"))
        .canonicalize()
        .expect("build the Akaito CLI first");
    let root = env::temp_dir().join(format!("ak-{}", Uuid::new_v4().simple()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let mut machine = Machine(root.clone(), None);
    let run = |op: Operation| op.launch(&root, Some(&root.join("daemon"))).unwrap();
    let known = api.index().unwrap().machines;
    run(Operation::Install(
        cli.into_os_string().into_string().unwrap(),
    ));
    run(Operation::Pair {
        server: origin.into(),
        code: api.pair().unwrap().code,
    });
    machine.1 = run(Operation::Start);
    let fresh = wait(|| {
        api.index()
            .unwrap()
            .machines
            .into_iter()
            .find(|m| m.status == "online" && !known.iter().any(|old| old.id == m.id))
    });
    assert_eq!(fresh.runtimes, ["fake"]);
    api.revoke(fresh.id).unwrap();
    assert!(
        api.index()
            .unwrap()
            .machines
            .iter()
            .any(|m| m.id == fresh.id && m.status == "revoked")
    );
}
fn main() {
    let var = |name: &str| {
        env::var(format!("AKAITO_NATIVE_{name}")).expect("launch via scripts/native-flow")
    };
    if env::args().nth(1).as_deref() != Some("--resume") {
        let auth = Session::login(&var("URL"), &var("USER"), &var("PASSWORD")).unwrap();
        let workspace = auth.account().workspaces[0].id;
        let saved = auth.saved().expect("missing cookie lifetime");
        drop(auth);

        // Stand in for the keyring across a process restart. Only the private
        // pipe carries the secret. The second process cannot repeat login.
        let mut child = Command::new(env::current_exe().unwrap())
            .arg("--resume")
            .env_remove("AKAITO_NATIVE_PASSWORD")
            .env_remove("AKAITO_NATIVE_USER")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &(&saved, workspace)).unwrap();
        let output = child.wait_with_output().unwrap();
        let record = serde_json::to_value(saved).unwrap();
        let token = record["value"].as_str().unwrap().as_bytes();
        for log in [&output.stdout, &output.stderr] {
            assert!(
                !log.windows(token.len()).any(|bytes| bytes == token),
                "session leaked in output"
            );
        }
        if !output.status.success() {
            io::stderr().write_all(&output.stderr).unwrap();
            panic!("resumed client failed");
        }
        return;
    }
    let (saved, workspace): (akaito_desktop::storage::Saved, Uuid) =
        serde_json::from_reader(io::stdin()).unwrap_or_else(|_| panic!("invalid test session"));
    let auth = saved.resume().unwrap();
    assert_eq!(auth.server(), var("URL"));
    let client = auth.open(workspace).unwrap();
    let dep = client.index().unwrap().departments.remove(0);
    let calls = client
        .calls(dep.id, None, false)
        .unwrap()
        .expect("department calls route");
    let msg = client
        .action(
            Uuid::new_v4(),
            &json!({"action":"chat","department_id":dep.id,"body":"Check reconnect"}),
        )
        .unwrap();
    let home = client.home(dep.id).unwrap();
    client
        .calls(dep.id, Some(&calls), false)
        .unwrap()
        .expect("calls refresh");
    assert!(
        home.thread
            .messages
            .items
            .iter()
            .any(|m| Some(m.id) == msg.message_id && m.actor.id == client.workspace().actor_id)
    );
    let issue = wait(|| {
        client
            .index()
            .unwrap()
            .issues
            .into_iter()
            .find(|i| i.latest_run.is_some())
    });
    assert_eq!(issue.opened_by.id, dep.coordinator.id);
    assert_eq!(issue.initiated_by.id, client.workspace().actor_id);
    let first = issue.latest_run.unwrap();
    let detail = || client.detail(dep.id, issue.id).unwrap();
    let current = || detail().issue.latest_run.unwrap();
    let mut progress = Default::default();
    let approval = wait(|| {
        progress = client
            .progress(first.id, std::mem::take(&mut progress))
            .unwrap();
        // The approval can arrive between the events and approvals requests.
        let approval = progress.approvals.first()?;
        progress.events.iter().any(
            |e| matches!(e.event,Step::RequestPending {approval_id} if approval_id==approval.id)
        ).then(|| approval.clone())
    });
    assert_eq!(approval.actor_id, first.actor.id);
    assert_eq!(
        client.decide(approval.id, true).unwrap().decided_by,
        Some(client.workspace().actor_id)
    );
    wait(|| {
        progress = client
            .progress(first.id, std::mem::take(&mut progress))
            .unwrap();
        (current().status == "running"
            && progress
                .events
                .iter()
                .any(|e| matches!(&e.event,Step::TextDelta{text} if text.contains("Waiting"))))
        .then_some(())
    });
    // Read the saved comment by receipt, including the independent routing
    // decisions made by the server. This workspace only runs the fake agent.
    let comment = |body: &str| {
        let response = client
            .action(
                Uuid::new_v4(),
                &json!({"action":"comment","issue_id":issue.id,"stream":"comments","body":body}),
            )
            .unwrap();
        let message = response.message_id.expect("saved comment");
        let timeline = client
            .detail_stream(dep.id, issue.id, akaito_desktop::model::Stream::Comments)
            .unwrap();
        timeline
            .thread
            .messages
            .items
            .into_iter()
            .find(|m| m.id == message)
            .expect("posted comment")
    };
    let named = comment(&format!("@\"{}\" 확인해 주세요.", first.actor.name));
    assert_eq!(named.addressed_to.len(), 1);
    assert_eq!(
        named.addressed_to[0].actor.as_ref().unwrap().id,
        first.actor.id
    );
    client
        .action(
            Uuid::new_v4(),
            &json!({"action":"stop_run","target_run_id":first.id}),
        )
        .unwrap();
    wait(|| (current().status == "canceled").then_some(()));
    let next = client
        .action(
            Uuid::new_v4(),
            &json!({"action":"start_issue","issue_id":issue.id}),
        )
        .unwrap();
    let run = wait(|| {
        let run = current();
        (Some(run.id) == next.run_id && run.status == "succeeded").then_some(run)
    });
    assert_ne!(run.id, first.id);
    assert_eq!(run.actor.id, first.actor.id);
    assert!(
        detail()
            .thread
            .messages
            .items
            .iter()
            .any(|m| m.actor.id == run.actor.id)
    );
    let plain = comment("Please check the result.");
    assert_eq!(plain.addressed_to.len(), 1);
    assert_eq!(
        plain.addressed_to[0].actor.as_ref().unwrap().id,
        dep.coordinator.id
    );
    pair_local(&client, auth.server());
    auth.logout().unwrap();
    assert!(matches!(saved.resume(), Err(akaito_desktop::Error::Ended)));
    assert!(matches!(client.index(), Err(akaito_desktop::Error::Ended)));
}
