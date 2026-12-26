use std::{fs, process::Command, time::Duration};

use akaito_daemon::{Error, Pairing, Result, Store, driver, git, runtime::fake::Config};
use akaito_protocol::{
    Client, ErrorCode, Job, LocalCursor, RemoteCursor, Role, RunStatus, Runtime, RuntimeEvent,
    Secret, Server, Start,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(8);
type Task = JoinHandle<Result<()>>;

pub struct Fixture {
    tmp: TempDir,
    pub store: Store,
    pub pairing: Pairing,
    listener: TcpListener,
}

pub struct Peer(WebSocketStream<TcpStream>);

pub fn finish() -> Value {
    json!({"type":"finish","outcome":"succeeded","result":"완료했습니다."})
}

pub fn remote(run_id: Uuid, status: RunStatus, cursor: i64) -> RemoteCursor {
    RemoteCursor {
        run_id,
        status,
        cursor,
        turn_continues: false,
    }
}

impl Fixture {
    pub async fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("d")).await.unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let pairing = Pairing {
            origin: format!("http://{}", listener.local_addr().unwrap()),
            workspace_id: Uuid::new_v4(),
            daemon_id: Uuid::new_v4(),
            token: Secret([4; 32]),
        };
        store.save_pairing(&pairing).await.unwrap();
        Self {
            tmp,
            store,
            pairing,
            listener,
        }
    }

    pub async fn register(&self, name: &str) -> Start {
        let repo = self.tmp.path().join(name);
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
        let reg = git::register(&self.store, &repo).await.unwrap();
        Start {
            command_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            repository_id: reg.repository_id,
            session_id: Uuid::new_v4(),
            department_id: Uuid::new_v4(),
            department_name: "개발".into(),
            actor_id: Uuid::new_v4(),
            actor_name: "개발".into(),
            runtime: Runtime::Fake,
            role: Role::Coordinator,
            issue: None,
            origin_message_id: None,
            prompt: "Test".into(),
            recent: vec![],
            last_result: None,
        }
    }

    pub fn run(&self, script: Value) -> Task {
        let path = self.tmp.path().join("script.json");
        fs::write(&path, script.to_string()).unwrap();
        tokio::spawn(driver::run(
            self.store.clone(),
            Config::load(Some(&path)).unwrap(),
        ))
    }

    pub async fn accept(&self) -> Peer {
        self.accept_with(vec![Runtime::Fake]).await
    }

    pub async fn accept_with(&self, runtimes: Vec<Runtime>) -> Peer {
        let (stream, _) = timeout(LIMIT, self.listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut peer = Peer(accept_async(stream).await.unwrap());
        assert!(
            peer.read().await
                == Client::Login {
                    runtimes,
                    token: self.pairing.token.clone(),
                }
        );
        assert!(matches!(self.store.try_lock(), Err(Error::Locked)));
        peer
    }

    pub async fn login(&self) -> Peer {
        let mut peer = self.accept().await;
        peer.send(Server::Welcome {
            workspace_id: self.pairing.workspace_id,
            daemon_id: self.pairing.daemon_id,
        })
        .await;
        peer
    }

    pub async fn open(&self, start: &Start, remote: Option<RemoteCursor>) -> Peer {
        let mut peer = self.login().await;
        let local = peer.local(None).await;
        let runs: Vec<_> = remote.into_iter().collect();
        assert_eq!(local.len(), runs.len());
        if let Some(cursor) = runs.first() {
            assert_eq!(local[0].run_id, cursor.run_id);
            assert!((local[0].acked..=local[0].through).contains(&cursor.cursor));
        }
        peer.send(Server::Synced { runs, next: None }).await;
        peer.registration(start, "project").await;
        peer
    }

    pub async fn ends(&self, task: Task, error: Error) {
        assert_eq!(timeout(LIMIT, task).await.unwrap().unwrap(), Err(error));
        self.store.try_lock().unwrap().unlock().unwrap();
        assert!(fs::read_dir(self.store.dir()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with('m')
        }));
    }
}

impl Peer {
    pub async fn read(&mut self) -> Client {
        let Some(Ok(Message::Text(text))) = timeout(LIMIT, self.0.next()).await.unwrap() else {
            panic!("expected a request");
        };
        Client::decode(&text).unwrap()
    }

    pub async fn local(&mut self, expected: Option<Uuid>) -> Vec<LocalCursor> {
        let Client::Sync { local, after } = self.read().await else {
            panic!("expected sync");
        };
        assert_eq!(after, expected);
        local
    }

    pub async fn send(&mut self, frame: Server) {
        self.0
            .send(Message::text(frame.encode().unwrap()))
            .await
            .unwrap();
    }

    pub async fn data(&mut self) -> Client {
        timeout(LIMIT, async {
            loop {
                match self.read().await {
                    Client::Poll { can_steer, .. } => {
                        assert!(can_steer.is_empty());
                        self.send(Server::Work { job: Job::Idle {} }).await;
                    }
                    frame => return frame,
                }
            }
        })
        .await
        .unwrap()
    }

    pub async fn registration(&mut self, start: &Start, name: &str) {
        assert!(
            self.data().await
                == Client::Register {
                    repository_id: start.repository_id,
                    name: name.into(),
                    default_branch: Some("main".into())
                }
        );
        self.send(Server::Ack {}).await;
    }

    pub async fn offer(&mut self, job: Job) {
        let Client::Poll {
            can_start,
            can_steer,
        } = self.read().await
        else {
            panic!("expected poll");
        };
        assert!(can_steer.is_empty());
        assert!(can_start || !matches!(job, Job::Start(_)));
        self.send(Server::Work { job }).await;
    }

    pub async fn launch(&mut self, start: &Start) -> Secret {
        self.offer(Job::Start(Box::new(start.clone()))).await;
        let Client::StartAck {
            command_id,
            run_id,
            secret,
        } = self.data().await
        else {
            panic!("expected start receipt");
        };
        assert_eq!(command_id, start.command_id);
        assert_eq!(run_id, start.run_id);
        self.send(Server::Launch {
            run_id,
            launch: true,
        })
        .await;
        secret
    }

    pub async fn event(&mut self, id: Uuid, expected: i64) -> RuntimeEvent {
        let Client::Event { run_id, seq, event } = self.data().await else {
            panic!("expected event {expected}");
        };
        assert_eq!((run_id, seq), (id, expected));
        self.send(Server::EventAck {
            run_id,
            cursor: seq,
            turn_continues: false,
        })
        .await;
        event
    }

    pub async fn closed(&mut self) {
        assert!(matches!(
            timeout(LIMIT, self.0.next()).await.unwrap(),
            Some(Ok(Message::Close(_)) | Err(_)) | None
        ));
    }

    pub async fn revoke(&mut self) {
        assert!(matches!(self.read().await, Client::Poll { .. }));
        self.send(Server::Error {
            code: ErrorCode::Revoked,
        })
        .await;
    }
}
