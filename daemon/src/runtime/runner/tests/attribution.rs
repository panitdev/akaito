//! Test-only fake worker. The production fake cannot launch Git.
use std::{fmt::Write, fs, path::Path, process::Command};

use super::{Behavior, Fixture, Role};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "")
        .current_dir(dir)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

// Derive each trailer from the worker instructions and prompt JSON.
// Only the independent check below sees the original Start.
pub(super) fn commit(cwd: &Path, prompt: &str) {
    let (rules, data) = prompt.rsplit_once('\n').unwrap();
    assert!(rules.contains("retain the machine's Git author"));
    let data: serde_json::Value = serde_json::from_str(data).unwrap();
    let mut message = String::from("Answer\n\n");
    for line in rules.lines().filter(|line| line.starts_with("Akaito-")) {
        let (name, path) = line.strip_suffix('>').unwrap().split_once(": <").unwrap();
        let value = path.split('.').fold(&data, |object, key| &object[key]);
        writeln!(message, "{name}: {}", value.as_str().unwrap()).unwrap();
    }
    fs::write(cwd.join("answer.txt"), "done").unwrap();
    git(cwd, &["add", "answer.txt"]);
    git(cwd, &["commit", "-m", &message]);
}

#[tokio::test]
async fn worker_commit_preserves_machine_author_and_exact_akaito_trailers() {
    let f = Fixture::new(Role::Worker).await;
    let repo = f.store.dir().with_file_name("project");
    git(&repo, &["config", "--local", "user.name", "Fixture Owner"]);
    git(
        &repo,
        &["config", "--local", "user.email", "owner@example.invalid"],
    );
    let base = git(&repo, &["rev-parse", "HEAD"]);
    f.finish(f.probe(Behavior::Commit).await).await;

    let issue = f.start.issue.as_ref().unwrap();
    let branch = format!("akaito/{}", issue.worktree_id);
    let recorded = git(
        &repo,
        &[
            "show",
            "-s",
            "--format=%an <%ae>%n%(trailers:only,unfold)",
            &branch,
        ],
    );
    assert_eq!(
        recorded,
        format!(
            "Fixture Owner <owner@example.invalid>\nAkaito-Agent: {}\nAkaito-Issue: {}\nAkaito-Run: {}",
            f.start.actor_id, issue.id, f.start.run_id
        )
    );
    assert_eq!(
        git(&repo, &["show", &format!("{branch}:answer.txt")]),
        "done"
    );
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), base);
    assert!(!repo.join("answer.txt").exists());
}
