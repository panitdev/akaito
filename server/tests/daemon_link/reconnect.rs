//! Cut the outbound connection at protocol boundaries while the driver,
//! its live owner and its journal stay intact.
use super::{
    Client, Code, Instance, Job, Server,
    full::{id, items, pair_project},
    owner::Owner,
    relay::{Relay, ack},
};
use akaito_daemon::{Error, Store, driver, journal, runtime::fake::Config};
use akaito_protocol::{Outcome, RemoteCursor, RunStatus, RuntimeEvent};
use serde_json::{Value, json};
use std::{fs, time::Duration};
use tempfile::TempDir;
use tokio::{net::TcpListener, task::JoinHandle, time::timeout};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(25);

struct Worker<'a> {
    app: &'a Instance,
    owner: Owner<'a>,
    daemon: Uuid,
    department: Uuid,
    issue: Uuid,
    run: Uuid,
    listener: TcpListener,
    store: Store,
    driver: JoinHandle<akaito_daemon::Result<()>>,
    _tmp: TempDir,
}

impl<'a> Worker<'a> {
    async fn start(app: &'a Instance, script: &str) -> (Self, Relay) {
        let owner = Owner::new(app, "mina").await;
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("d")).await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let (daemon, repository) =
            pair_project(app, &owner, &store, origin, &tmp.path().join("project")).await;
        let path = tmp.path().join("script.json");
        fs::write(&path, script).unwrap();
        let driver = tokio::spawn(driver::run(
            store.clone(),
            Config::load(Some(&path)).unwrap(),
        ));
        let (relay, local, remote) = Relay::accept(&listener, app.addr).await;
        assert!(local.is_empty() && remote.is_empty());

        let action = |body| app.expect(owner.action(Uuid::new_v4(), &body), 200);
        let created = action(json!({"action":"create_department","settings":{
            "name":"개발","repository_id":repository,"runtime":"fake"
        }}))
        .await;
        let department = id(&created["department_id"]);
        let opened = action(json!({
            "action":"create_issue","department_id":department,"title":"Check","body":""
        }))
        .await;
        let issue = id(&opened["issue_id"]);
        let started = action(json!({"action":"start_issue","issue_id":issue})).await;
        let run = id(&started["run_id"]);
        (
            Self {
                app,
                owner,
                daemon,
                department,
                issue,
                run,
                listener,
                store,
                driver,
                _tmp: tmp,
            },
            relay,
        )
    }

    async fn state(&self) -> journal::State {
        journal::state(&self.store, self.run)
            .await
            .unwrap()
            .unwrap()
    }

    async fn reconnect(
        &self,
        relay: Relay,
        status: RunStatus,
        cursor: i64,
        continues: bool,
    ) -> Relay {
        let before = self.state().await;
        drop(relay);
        let (relay, local, remote) = Relay::accept(&self.listener, self.app.addr).await;
        let [sent] = &local[..] else {
            panic!("expected one local cursor")
        };
        assert!(sent.run_id == self.run && sent.active);
        assert!(sent.acked == before.acked && sent.through >= before.through);
        assert!(
            remote
                == [RemoteCursor {
                    run_id: self.run,
                    status,
                    cursor,
                    turn_continues: continues,
                }]
        );
        relay
    }

    async fn completed(self, mut relay: Relay, events: &[&str], activity: &[&str]) -> Value {
        // Wait for a poll after the driver has processed the last reply.
        let poll = relay.read().await;
        assert!(matches!(poll, Client::Poll { .. }));
        assert!(relay.forward(&poll).await == Server::Work { job: Job::Idle {} });
        let state = self.state().await;
        assert_eq!(state.phase, journal::Phase::Terminal);
        assert_eq!(state.acked, state.through);
        assert_eq!(state.acked, events.len() as i64);
        assert!(journal::page(&self.store, None).await.unwrap().is_empty());
        let page = self.owner.get(&format!("runs/{}/events", self.run)).await;
        assert!(page["next_after"] == state.acked);
        assert_eq!(items(&page).len(), events.len());
        for (i, (row, kind)) in items(&page).iter().zip(events).enumerate() {
            assert!(
                row["seq"] == i + 1 && row["event"]["type"] == *kind,
                "event {}",
                i + 1
            );
        }

        let detail = self.owner.get(&format!("issues/{}", self.issue)).await;
        let thread = &detail["thread"];
        let [attempt] = items(&thread["attempts"]) else {
            panic!("expected one attempt")
        };
        let run = json!(self.run);
        assert!(attempt["id"] == run && attempt["status"] == "succeeded");
        let actor = &detail["issue"]["worker"];
        let actions: Vec<_> = items(&thread["activity"])
            .iter()
            .filter(|row| row["run_id"] == run)
            .map(|row| {
                assert!(
                    row["actor"] == *actor && row["initiated_by"]["id"] == json!(self.owner.actor)
                );
                row["action"].as_str().unwrap()
            })
            .collect();
        assert!(actions == activity);
        let result = items(&thread["messages"]).last().unwrap();
        assert!(result["kind"] == "result" && result["body"] == "Checked");
        assert!(result["run_id"] == run && result["actor"] == *actor);
        let home = self
            .owner
            .get(&format!("departments/{}", self.department))
            .await;
        assert!(items(&home["thread"]["attempts"]).is_empty());
        let [notice] = items(&home["thread"]["messages"]) else {
            panic!("expected one notice")
        };
        assert!(notice["kind"] == "notice" && notice["actor"]["kind"] == "system");
        assert!(notice["source_run_id"] == run && notice["linked_issue_id"] == json!(self.issue));

        let path = format!("machines/{}/revoke", self.daemon);
        self.app
            .expect(self.owner.request(&path, Some(json!({}))), 200)
            .await;
        let poll = relay.read().await;
        assert!(matches!(poll, Client::Poll { .. }));
        assert!(
            relay.forward(&poll).await
                == Server::Error {
                    code: Code::Revoked
                }
        );
        assert_eq!(self.driver.await.unwrap(), Err(Error::Revoked));
        self.store.try_lock().unwrap().unlock().unwrap();
        detail
    }
}

#[tokio::test]
async fn repeated_start_lost_launch_progress_gap_and_duplicate_finish_execute_once() {
    const SCRIPT: &str = r#"{"worker":[[
        {"type":"progress","summary":"Reading","update":"Checking","result":"Done"},
        {"type":"finish","outcome":"succeeded","result":"Checked"}
    ]]}"#;
    timeout(LIMIT, async {
        let app = Instance::start().await;
        let (worker, mut wire) = Worker::start(&app, SCRIPT).await;
        let run_id = worker.run;

        // The daemon already journaled Start. Lose its first receipt
        // upstream so the server must send the very same job again.
        let (job, receipt) = wire.start(run_id).await;
        assert!(
            journal::pending(&worker.store, run_id)
                .await
                .unwrap()
                .as_ref()
                == Some(&receipt)
        );
        wire = worker.reconnect(wire, RunStatus::Starting, 0, false).await;
        let (again, retry) = wire.start(run_id).await;
        assert!(again == job && retry == receipt);

        // This time the server granted launch, but the reply never made it.
        let grant = wire.ask(&retry).await;
        assert!(
            grant
                == Server::Launch {
                    run_id,
                    launch: true
                }
        );
        wire = worker.reconnect(wire, RunStatus::Running, 0, false).await;
        let retry = wire.next().await;
        assert!(retry == receipt);
        let saved = worker.state().await;
        assert_eq!((saved.phase, saved.through), (journal::Phase::Journaled, 0));
        let mut invalid = retry.clone();
        let Client::StartAck { secret, .. } = &mut invalid else {
            unreachable!()
        };
        secret.0[0] ^= 1;
        wire.reject(&invalid, Code::Unauthorized).await;
        assert!(wire.forward(&retry).await == grant);

        // Lose progress before the server sees it. Out-of-order progress
        // cannot fill the gap or advance the server's contiguous cursor.
        let lost = wire.event(3).await;
        let gap = Client::Event {
            run_id,
            seq: 4,
            event: RuntimeEvent::TextDelta { text: "gap".into() },
        };
        assert!(wire.ask(&gap).await == ack(run_id, 2, false));
        wire = worker.reconnect(wire, RunStatus::Running, 2, false).await;
        let replay = wire.next().await;
        assert!(replay == lost);
        assert!(wire.forward(&replay).await == ack(run_id, 3, false));

        let finish = wire.event(5).await;
        for _ in 0..2 {
            assert!(wire.ask(&finish).await == ack(run_id, 5, false));
        }
        let conflict = Client::Event {
            run_id,
            seq: 5,
            event: RuntimeEvent::TurnFinished {
                outcome: Outcome::Failed,
                native_stop_reason: None,
                result: String::new(),
            },
        };
        wire.reject(&conflict, Code::IdempotencyConflict).await;
        // Neither success reached the daemon. Sync must retire the local
        // terminal event without another send, new owner or side effect.
        let pending = worker.state().await;
        assert_eq!(
            (pending.phase, pending.acked, pending.through),
            (journal::Phase::Finishing, 4, 5)
        );
        wire = worker.reconnect(wire, RunStatus::Succeeded, 5, false).await;
        let detail = worker
            .completed(
                wire,
                &[
                    "turn_started",
                    "tool_started",
                    "tool_updated",
                    "tool_finished",
                    "turn_finished",
                ],
                &["run_started", "run_finished"],
            )
            .await;
        assert_eq!(items(&detail["thread"]["messages"]).len(), 1);
    })
    .await
    .expect("start and event reconnect deadline");
}

#[tokio::test]
async fn approval_comment_continuation_and_input_survive_lost_replies() {
    const SCRIPT: &str = r#"{"worker":[[
        {"type":"approval","summary":"Post findings?","timeout_ms":60000},
        {"type":"comment","body":"Looks good"},
        {"type":"finish","outcome":"succeeded","result":"First turn"}
    ],[
        {"type":"echo"},
        {"type":"finish","outcome":"succeeded","result":"Checked"}
    ]]}"#;
    timeout(LIMIT, async {
        let app = Instance::start().await;
        let (worker, mut wire) = Worker::start(&app, SCRIPT).await;
        let run_id = worker.run;
        let (_, start) = wire.start(run_id).await;
        assert!(
            wire.forward(&start).await
                == Server::Launch {
                    run_id,
                    launch: true
                }
        );
        let request = wire.event(3).await;
        assert!(wire.forward(&request).await == ack(run_id, 3, false));
        let owner = &worker.owner;
        let approval_id = id(&items(&owner.get("approvals").await)[0]["id"]);
        let comment = json!({"action":"comment","issue_id":worker.issue,"body":"한 번 더"});
        let queued = app
            .expect(owner.action(Uuid::new_v4(), &comment), 200)
            .await;
        assert!(queued["delivery"] == "queued");
        let message_id = id(&queued["message_id"]);
        let decision = format!("approvals/{approval_id}/decision");
        app.expect(
            owner.request(&decision, Some(json!({"decision":"allow_once"}))),
            200,
        )
        .await;

        // The fake has accepted the grant. Lose the server's receipt and
        // require the same decision before any dependent event or tool.
        let answer = wire.next().await;
        assert!(
            answer
                == Client::ResponseAck {
                    run_id,
                    approval_id,
                    allowed: true
                }
        );
        assert!(wire.ask(&answer).await == Server::Ack {});
        let history = format!("approvals?run_id={run_id}");
        let accepted = owner.get(&history).await;
        let [response] = items(&accepted) else {
            panic!("expected one response")
        };
        assert!(response["allowed"] == true && response["responded_at"].is_i64());
        wire = worker.reconnect(wire, RunStatus::Running, 3, false).await;
        let retry = wire.next().await;
        assert!(retry == answer);
        assert!(wire.forward(&retry).await == Server::Ack {});
        let changed = Client::ResponseAck {
            run_id,
            approval_id,
            allowed: false,
        };
        wire.reject(&changed, Code::IdempotencyConflict).await;
        assert!(owner.get(&history).await == accepted);

        // Keep the MCP waiter alive across the outage. Check the comment
        // exists before reconnect, then compare its ID after replay.
        let call = wire.tool().await;
        let posted = wire.ask(&call).await;
        assert!(matches!(posted, Server::ToolReply { .. }));
        let path = format!("issues/{}", worker.issue);
        let before = owner.get(&path).await;
        let [_, comment] = items(&before["thread"]["messages"]) else {
            panic!("missing tool effect")
        };
        assert!(comment["body"] == "Looks good" && comment["run_id"] == json!(run_id));
        let cursor = worker.state().await.acked;
        wire = worker
            .reconnect(wire, RunStatus::Running, cursor, false)
            .await;
        let retry = wire.tool().await;
        // Equality includes the request UUID, run credential and exact payload.
        assert!(retry == call);
        let mut changed = retry.clone();
        let Client::Tool { payload, .. } = &mut changed else {
            unreachable!()
        };
        *payload = json!({"tool":"comment","issue_id":worker.issue,"body":"Other"}).to_string();
        wire.reject(&changed, Code::IdempotencyConflict).await;
        assert!(wire.forward(&retry).await == posted);

        // Only Sync tells the live owner to continue. Losing the input
        // receipt on the next link must not deliver a second prompt.
        let finish = wire.event(7).await;
        assert!(wire.ask(&finish).await == ack(run_id, 7, true));
        wire = worker.reconnect(wire, RunStatus::Running, 7, true).await;
        let input = wire.next().await;
        assert!(input == Client::InputAck { run_id, message_id });
        assert!(wire.ask(&input).await == Server::Ack {});
        let received = owner.get(&path).await;
        let delivered = &items(&received["thread"]["messages"])[0];
        assert!(delivered["id"] == json!(message_id) && delivered["delivery"] == "delivered");
        wire = worker.reconnect(wire, RunStatus::Running, 7, true).await;
        let retry = wire.next().await;
        assert!(retry == input);
        assert!(wire.forward(&retry).await == Server::Ack {});
        let finish = wire.event(10).await;
        assert!(wire.forward(&finish).await == ack(run_id, 10, false));
        let events = owner.get(&format!("runs/{run_id}/events")).await;
        assert!(items(&events)[8]["event"]["text"] == "한 번 더");
        let detail = worker
            .completed(
                wire,
                &[
                    "turn_started",
                    "tool_started",
                    "request_pending",
                    "tool_finished",
                    "tool_started",
                    "tool_finished",
                    "turn_finished",
                    "turn_started",
                    "text_delta",
                    "turn_finished",
                ],
                &["run_started", "message_posted", "run_finished"],
            )
            .await;
        let [human, once, _] = items(&detail["thread"]["messages"]) else {
            panic!("expected one follow-up, one worker comment and one result");
        };
        assert!(human == delivered && once == comment);
    })
    .await
    .expect("tool and receipt reconnect deadline");
}
