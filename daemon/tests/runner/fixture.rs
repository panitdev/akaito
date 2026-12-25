use std::{fs, path::Path, process::Command, time::Duration};

use akaito_protocol::{IssueContext, Role, Runtime, RuntimeEvent, Secret, Start};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::daemon::{Pairing, Store, git, journal};

pub struct Fixture {
    _tmp: TempDir,
    pub store: Store,
    pub start: Start,
}

impl Fixture {
    pub async fn new(role: Role) -> Self {
        let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("test-results");
        fs::create_dir_all(&parent).unwrap();
        let tmp = tempfile::tempdir_in(parent).unwrap();
        let repo = tmp.path().join("project");
        fs::create_dir(&repo).unwrap();
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["commit", "--quiet", "--allow-empty", "-m", "fixture"],
        ] {
            assert!(
                Command::new("/usr/bin/git")
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_ALLOW_PROTOCOL", "")
                    .current_dir(&repo)
                    .args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "user.name=Fixture",
                        "-c",
                        "user.email=test@example.invalid",
                    ])
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let store = Store::open(&tmp.path().join("d")).await.unwrap();
        store
            .save_pairing(&Pairing {
                origin: "https://example.invalid".into(),
                workspace_id: Uuid::new_v4(),
                daemon_id: Uuid::new_v4(),
                token: Secret([3; 32]),
            })
            .await
            .unwrap();
        let reg = git::register(&store, &repo).await.unwrap();
        let start = Start {
            run_id: Uuid::new_v4(),
            command_id: Uuid::new_v4(),
            repository_id: reg.repository_id,
            department_id: Uuid::new_v4(),
            department_name: "개발".into(),
            session_id: Uuid::new_v4(),
            actor_id: Uuid::new_v4(),
            actor_name: "Juniper".into(),
            role,
            runtime: Runtime::Fake,
            issue: (role == Role::Worker).then(|| IssueContext {
                id: Uuid::new_v4(),
                worktree_id: Uuid::new_v4(),
                number: 1,
                title: "제목".into(),
                body: "Issue body".into(),
            }),
            prompt: "Do this. 작업을 시작하세요.".into(),
            origin_message_id: None,
            recent: vec![],
            last_result: None,
        };
        Self {
            _tmp: tmp,
            store,
            start,
        }
    }

    pub async fn launch(&self) -> journal::Launch {
        journal::start(&self.store, &self.start).await.unwrap();
        journal::launch(&self.store, self.start.run_id, self.start.command_id, true)
            .await
            .unwrap()
            .unwrap()
    }

    pub fn retry(&mut self) {
        self.start.run_id = Uuid::new_v4();
        self.start.command_id = Uuid::new_v4();
    }

    pub async fn wait(&self, ready: impl Fn(journal::State) -> bool) -> journal::State {
        timeout(Duration::from_secs(10), async {
            loop {
                let state = journal::state(&self.store, self.start.run_id)
                    .await
                    .unwrap()
                    .unwrap();
                if ready(state) {
                    return state;
                }
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap()
    }

    pub async fn events(&self) -> Vec<RuntimeEvent> {
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT payload FROM run_event WHERE run_id=? ORDER BY seq")
                .bind(self.start.run_id.to_string())
                .fetch_all(self.store.pool())
                .await
                .unwrap();
        rows.into_iter()
            .map(|row| serde_json::from_str(&row).unwrap())
            .collect()
    }
}
