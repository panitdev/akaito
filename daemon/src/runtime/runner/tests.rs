//! Exercise adapter behaviors the scriptable fake deliberately lacks.
use akaito_protocol::{ActorKind, Client, InputMode, RecentMessage, Runtime};
use async_trait::async_trait;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{sync::oneshot, task::yield_now, time::timeout};

use super::*;
use crate as daemon;
use crate::runtime::{Capabilities, EVENT_CAPACITY};

mod attribution;

#[path = "../../../tests/runner/fixture.rs"]
mod fixture;
use fixture::Fixture;

#[derive(Clone, Copy, PartialEq)]
enum Behavior {
    Commit,
    Seed,
    Resume,
    CannotResume,
    LostResume,
    StartTwice,
    MissingStart,
    Loss,
    Overflow,
    SilentInterrupt,
    Flood,
    Late,
    Burst,
    StallSteer,
    StallResponse,
    AcceptedBeforeStop,
    Downgrade,
}

enum Checkpoint {
    Submitted(oneshot::Sender<()>),
    Interrupted(Context),
}

struct Probe {
    behavior: Behavior,
    context: Option<Context>,
    flood: Option<JoinHandle<()>>,
    steered: Arc<AtomicBool>,
    fallback: bool,
    checkpoints: mpsc::Sender<Checkpoint>,
}

impl Probe {
    async fn hold_reply(&self) {
        let (release, wait) = oneshot::channel();
        self.checkpoints
            .send(Checkpoint::Submitted(release))
            .await
            .unwrap();
        wait.await.unwrap();
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if let Some(task) = &self.flood {
            task.abort();
        }
    }
}

type Reply<T> = std::result::Result<T, NativeError>;

fn done() -> RuntimeEvent {
    finish(Outcome::Succeeded, "completed", "complete")
}

fn completions() -> Vec<RecentMessage> {
    [
        "Sorrel finished issue 1",
        "Juniper가 2번 이슈를 완료했습니다.",
    ]
    .map(|text| RecentMessage {
        role: ActorKind::System,
        name: "Akaito".into(),
        text: text.into(),
    })
    .into()
}

#[async_trait]
impl Adapter for Probe {
    async fn initialize(&mut self) -> Reply<Capabilities> {
        Ok(Capabilities {
            resume: true,
            steer: true,
            sandbox_controls: true,
            approval_kinds: &["test"],
            mcp_transports: &["unix", "stdio"],
            ..Capabilities::default()
        })
    }

    async fn open(&mut self, context: Context, resume_ref: Option<String>) -> Reply<bool> {
        assert!(self.context.is_none());
        assert_eq!(context.mcp().executable, std::env::current_exe().unwrap());
        if context.previously_used() && !self.fallback {
            assert_eq!(resume_ref.as_deref(), Some("local-test"));
            match self.behavior {
                Behavior::CannotResume => {
                    self.fallback = true;
                    return Err(NativeError::CannotResume);
                }
                Behavior::LostResume => return Err(stream::LOST),
                Behavior::Resume => {}
                _ => panic!("unexpected resume"),
            }
        } else {
            assert!(resume_ref.is_none());
        }
        self.context = Some(context);
        Ok(resume_ref.is_some())
    }

    async fn prompt(&mut self, text: &str, notices: &[RecentMessage]) -> Reply<()> {
        let ctx = self.context.as_ref().unwrap();
        let continuation =
            self.behavior == Behavior::Late && self.steered.swap(false, Ordering::SeqCst);
        if continuation {
            assert_eq!(ctx.start().role, Role::Coordinator);
            assert_eq!(text, "next");
            assert!(notices == completions());
        } else {
            assert!(notices.is_empty());
        }
        let resumed = self.behavior == Behavior::Resume;
        if self.behavior == Behavior::MissingStart {
            return ctx.emit(done()).await;
        }
        let started = ctx.turn_started(resumed, Some("local-test".into()), true);
        ctx.emit(started.clone()).await?;
        match self.behavior {
            Behavior::Commit => {
                attribution::commit(ctx.cwd(), text);
                ctx.emit(done()).await?;
            }
            Behavior::StartTwice => ctx.emit(started).await?,
            Behavior::Loss => {
                self.context = None;
            }
            Behavior::Overflow => {
                let ctx = ctx.clone();
                self.flood = Some(tokio::spawn(async move {
                    let text = "𐍈".repeat(akaito_protocol::MAX_TEXT_CHARS);
                    for _ in 0..64 {
                        if ctx
                            .emit(RuntimeEvent::TextDelta { text: text.clone() })
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
            }
            Behavior::Flood => {
                let ctx = ctx.clone();
                let accepted = self.steered.clone();
                self.flood = Some(tokio::spawn(async move {
                    for i in 0..128 {
                        ctx.emit(RuntimeEvent::TextDelta {
                            text: i.to_string(),
                        })
                        .await
                        .unwrap();
                    }
                    assert!(accepted.load(Ordering::SeqCst));
                    ctx.emit(done()).await.unwrap();
                }));
            }
            Behavior::Late if continuation => {
                ctx.emit(done()).await?;
                self.hold_reply().await;
            }
            Behavior::Late | Behavior::Burst | Behavior::StallSteer | Behavior::SilentInterrupt => {
            }
            Behavior::StallResponse | Behavior::AcceptedBeforeStop | Behavior::Downgrade => {
                ctx.emit(RuntimeEvent::RequestPending {
                    approval_id: Uuid::new_v4(),
                    native_id: "native-last".into(),
                    kind: "test".into(),
                    summary: "Continue?".into(),
                    expires_at: crate::now_ms() + 60_000,
                })
                .await?;
            }
            _ => {
                assert_eq!(text, ctx.initial_prompt(resumed).unwrap());
                let data: serde_json::Value =
                    serde_json::from_str(text.lines().last().unwrap()).unwrap();
                assert_eq!(
                    data["last_result"].as_str(),
                    (self.behavior == Behavior::CannotResume).then_some("past result")
                );
                ctx.emit(done()).await?;
            }
        }
        Ok(())
    }

    async fn steer(&mut self, text: &str) -> Reply<()> {
        assert_eq!(text, "next");
        assert!(!self.steered.swap(true, Ordering::SeqCst));
        let ctx = self.context.as_ref().unwrap();
        match self.behavior {
            Behavior::Flood => Ok(()),
            Behavior::Late => {
                ctx.emit(done()).await?;
                Err(NativeError::TooLate)
            }
            Behavior::StallSteer => {
                ctx.emit(done()).await?;
                self.hold_reply().await;
                panic!("a stalled steer must not return")
            }
            Behavior::Burst => {
                for i in 0..(EVENT_CAPACITY + 3) {
                    ctx.emit(RuntimeEvent::TextDelta {
                        text: i.to_string(),
                    })
                    .await?;
                }
                ctx.emit(done()).await
            }
            _ => panic!("unexpected steer"),
        }
    }

    async fn respond(&mut self, native_id: &str, allow: bool) -> Reply<bool> {
        assert_eq!(native_id, "native-last");
        assert!(allow);
        let ctx = self.context.as_ref().unwrap();
        ctx.emit(RuntimeEvent::ToolFinished {
            native_id: native_id.into(),
            summary: "decision made".into(),
        })
        .await?;
        match self.behavior {
            Behavior::StallResponse => ctx.emit(done()).await?,
            Behavior::Downgrade => {
                ctx.emit(finish(Outcome::Failed, "denied", "Denied"))
                    .await?
            }
            Behavior::AcceptedBeforeStop => {}
            _ => panic!("unexpected approval"),
        }
        assert!(!*ctx.fenced.lock().unwrap());
        self.hold_reply().await;
        assert_eq!(
            *ctx.fenced.lock().unwrap(),
            self.behavior == Behavior::AcceptedBeforeStop
        );
        Ok(self.behavior == Behavior::AcceptedBeforeStop)
    }

    async fn interrupt(&mut self) -> Reply<()> {
        if matches!(
            self.behavior,
            Behavior::Overflow | Behavior::SilentInterrupt
        ) {
            return Ok(());
        }
        assert!(self.behavior == Behavior::AcceptedBeforeStop);
        let ctx = self.context.as_ref().unwrap().clone();
        self.checkpoints
            .send(Checkpoint::Interrupted(ctx))
            .await
            .unwrap();
        Ok(())
    }

    async fn close(&mut self) -> Reply<()> {
        self.context = None;
        if let Some(task) = self.flood.take() {
            task.await.unwrap();
        }
        Ok(())
    }
}

impl Fixture {
    async fn probe(&self, behavior: Behavior) -> Handle {
        self.controlled(behavior).await.0
    }

    async fn controlled(&self, behavior: Behavior) -> (Handle, mpsc::Receiver<Checkpoint>) {
        let (checkpoints, rx) = mpsc::channel(1);
        let adapter = Probe {
            checkpoints,
            behavior,
            context: None,
            flood: None,
            steered: Arc::new(AtomicBool::new(false)),
            fallback: false,
        };
        let (sender, _receiver) = mpsc::channel(1);
        let handle = spawn_with(
            self.store.clone(),
            self.launch().await,
            Some(Box::new(adapter)),
            sender,
        );
        (handle, rx)
    }

    async fn finish(&self, handle: Handle) {
        let cursor = self.wait(|s| s.phase == Phase::Finishing).await.through;
        let events = self.events().await;
        assert!(matches!(
            events.last(),
            Some(RuntimeEvent::TurnFinished {
                outcome: Outcome::Succeeded,
                ..
            })
        ));
        assert_eq!(
            journal::acknowledge(
                &self.store,
                self.start.run_id,
                cursor,
                false,
                handle.can_continue()
            )
            .await
            .unwrap(),
            journal::Ack::Closed
        );
        handle.close();
        handle.join().await.unwrap();
    }
}

#[tokio::test]
async fn resume_uses_local_history_and_only_a_definite_refusal_retries_fresh() {
    for behavior in [
        Behavior::Resume,
        Behavior::CannotResume,
        Behavior::LostResume,
    ] {
        let mut f = Fixture::new(Role::Worker).await;
        f.finish(f.probe(Behavior::Seed).await).await;
        f.retry();
        f.start.last_result = Some("past result".into());
        let handle = f.probe(behavior).await;
        f.wait(|s| s.phase == Phase::Finishing).await;
        let events = f.events().await;
        if behavior == Behavior::LostResume {
            assert!(matches!(
                events.as_slice(),
                [RuntimeEvent::RuntimeDisconnected {
                    proven_stopped: false,
                    ..
                }]
            ));
            handle.join().await.unwrap();
        } else {
            assert!(
                matches!(events[0], RuntimeEvent::TurnStarted { history_lost, .. }
                if history_lost==(behavior==Behavior::CannotResume))
            );
            f.finish(handle).await;
        }
    }
}

#[tokio::test]
async fn loss_or_invalid_start_order_cannot_report_success_or_release_ownership() {
    for behavior in [Behavior::Loss, Behavior::MissingStart, Behavior::StartTwice] {
        let f = Fixture::new(Role::Worker).await;
        let handle = f.probe(behavior).await;
        timeout(Duration::from_secs(5), handle.join())
            .await
            .unwrap()
            .unwrap();
        let events = f.events().await;
        assert_eq!(
            events.len(),
            if behavior == Behavior::MissingStart {
                1
            } else {
                2
            }
        );
        assert!(matches!(
            events.last(),
            Some(RuntimeEvent::RuntimeDisconnected {
                proven_stopped: false,
                ..
            })
        ));
        let cursor = events.len() as i64;
        journal::acknowledge(&f.store, f.start.run_id, cursor, false, false)
            .await
            .unwrap();
        assert_eq!(
            journal::state(&f.store, f.start.run_id)
                .await
                .unwrap()
                .unwrap()
                .phase,
            Phase::Unknown
        );
    }
}

#[tokio::test]
async fn closing_a_lost_external_producer_never_releases_its_checkout() {
    for behavior in [
        Behavior::Overflow,
        Behavior::Loss,
        Behavior::SilentInterrupt,
    ] {
        let mut f = Fixture::new(Role::Worker).await;
        f.start.runtime = Runtime::Codex;
        let handle = f.probe(behavior).await;
        if behavior == Behavior::SilentInterrupt {
            f.wait(|s| s.through == 1).await;
            handle.revoke();
        }
        timeout(Duration::from_secs(10), handle.join())
            .await
            .unwrap()
            .unwrap();
        let events = f.events().await;
        let Some(RuntimeEvent::RuntimeDisconnected {
            proven_stopped: false,
            reason,
        }) = events.last()
        else {
            panic!("missing evidence of uncertain ownership");
        };
        if behavior == Behavior::Overflow {
            assert_eq!(reason, &Error::JournalFull.to_string());
        }
        let id = f.start.run_id;
        journal::acknowledge(&f.store, id, events.len() as i64, false, false)
            .await
            .unwrap();
        assert_eq!(
            journal::state(&f.store, id).await.unwrap().unwrap().phase,
            Phase::Unknown
        );
        f.retry();
        assert_eq!(
            journal::start(&f.store, &f.start).await,
            Err(Error::JournalConflict)
        );
    }
}

#[tokio::test]
async fn steering_is_fair_under_flood_and_fences_a_burst_larger_than_the_adapter_queue() {
    for behavior in [Behavior::Flood, Behavior::Burst, Behavior::Late] {
        let f = Fixture::new(Role::Coordinator).await;
        if behavior == Behavior::Burst {
            sqlx::query(
                "CREATE TRIGGER receipt_first BEFORE INSERT ON run_event
                WHEN NEW.seq>1 AND NOT EXISTS (
                    SELECT 1 FROM command WHERE kind='input' AND delivered=1
                ) BEGIN SELECT RAISE(ABORT,'premature event'); END",
            )
            .execute(f.store.pool())
            .await
            .unwrap();
        }
        let (handle, mut checkpoints) = f.controlled(behavior).await;
        timeout(Duration::from_secs(5), async {
            while !handle.can_steer() {
                yield_now().await;
            }
        })
        .await
        .unwrap();
        let run_id = f.start.run_id;
        let message_id = Uuid::new_v4();
        let job = |mode, notices| Job::Input {
            run_id,
            message_id,
            mode,
            body: "next".into(),
            notices,
        };
        assert!(!handle.try_job(job(InputMode::Steer, completions())));
        assert!(handle.try_job(job(InputMode::Steer, vec![])));
        let cursor = f.wait(|s| s.phase == Phase::Finishing).await.through;
        if behavior == Behavior::Late {
            assert!(!handle.can_steer());
            assert!(matches!(
                journal::pending(&f.store, run_id).await.unwrap(),
                Some(Client::Event { .. })
            ));
            assert_eq!(
                journal::acknowledge(&f.store, run_id, cursor, true, handle.can_continue())
                    .await
                    .unwrap(),
                journal::Ack::Continue
            );
            handle.continued(cursor);
            let prompt = job(InputMode::Prompt, completions());
            assert!(handle.try_job(prompt.clone()));
            let release = submitted(&mut checkpoints).await;
            assert!(handle.try_job(prompt));
            // Both native events are already queued. Until the adapter
            // accepts, neither a receipt nor those events may be replayed.
            assert!(journal::pending(&f.store, run_id).await.unwrap().is_none());
            assert!(f.events().await.is_empty());
            release.send(()).unwrap();
            let state = f.wait(|s| s.phase == Phase::Finishing).await;
            assert_eq!(state.through, cursor + 2);
            assert!(checkpoints.try_recv().is_err());
        } else {
            let deltas = if behavior == Behavior::Flood {
                128
            } else {
                EVENT_CAPACITY + 3
            };
            assert_eq!(cursor, deltas as i64 + 2);
        }
        assert!(
            journal::pending(&f.store, run_id).await.unwrap()
                == Some(Client::InputAck { run_id, message_id })
        );
        f.finish(handle).await;
    }
}

async fn submitted(rx: &mut mpsc::Receiver<Checkpoint>) -> oneshot::Sender<()> {
    let checkpoint = timeout(Duration::from_secs(5), rx.recv()).await.unwrap();
    let Some(Checkpoint::Submitted(release)) = checkpoint else {
        panic!("expected pending native operation");
    };
    release
}

impl Fixture {
    async fn grant(&self) -> Job {
        self.wait(|s| s.through == 2).await;
        let RuntimeEvent::RequestPending { approval_id, .. } = self.events().await[1] else {
            panic!("missing request");
        };
        Job::Respond {
            run_id: self.start.run_id,
            approval_id,
            allow: true,
        }
    }
}

async fn stalled(behavior: Behavior, runtime: Runtime) {
    let mut f = Fixture::new(Role::Coordinator).await;
    f.start.runtime = runtime;
    let (handle, mut checkpoints) = f.controlled(behavior).await;
    let run_id = f.start.run_id;
    let job = if behavior == Behavior::StallSteer {
        timeout(Duration::from_secs(5), async {
            while !handle.can_steer() {
                yield_now().await;
            }
        })
        .await
        .unwrap();
        Job::Input {
            run_id,
            mode: InputMode::Steer,
            message_id: Uuid::new_v4(),
            body: "next".into(),
            notices: vec![],
        }
    } else {
        f.grant().await
    };
    let before = f.events().await;
    assert!(handle.try_job(job.clone()));
    let release = submitted(&mut checkpoints).await;
    assert!(handle.try_job(job));
    assert!(f.events().await == before);
    timeout(Duration::from_secs(10), handle.join())
        .await
        .unwrap()
        .unwrap();
    assert!(release.is_closed());
    assert!(checkpoints.try_recv().is_err());
    let events = f.events().await;
    assert_eq!(events.len(), before.len() + 1);
    assert!(events.starts_with(&before));
    assert!(matches!(
        events.last(),
        Some(RuntimeEvent::RuntimeDisconnected {
            proven_stopped: false,
            ..
        })
    ));
    let claims: Vec<(bool, bool)> =
        sqlx::query_as("SELECT completed,acked FROM command WHERE kind IN ('input','respond')")
            .fetch_all(f.store.pool())
            .await
            .unwrap();
    assert_eq!(claims, [(false, false)]);
    assert_eq!(
        journal::acknowledge(&f.store, run_id, events.len() as i64, false, false)
            .await
            .unwrap(),
        journal::Ack::Closed
    );
    assert_eq!(
        journal::state(&f.store, run_id)
            .await
            .unwrap()
            .unwrap()
            .phase,
        Phase::Unknown
    );
    assert!(journal::pending(&f.store, run_id).await.unwrap().is_none());
    f.retry();
    assert_eq!(
        journal::start(&f.store, &f.start).await,
        Err(Error::JournalConflict)
    );
}

#[tokio::test]
async fn ambiguous_stalls_discard_dependent_success_and_keep_the_claim_and_checkout() {
    tokio::join!(
        stalled(Behavior::StallSteer, Runtime::Fake),
        stalled(Behavior::StallResponse, Runtime::Fake),
        stalled(Behavior::StallSteer, Runtime::Codex),
        stalled(Behavior::StallResponse, Runtime::Codex)
    );
}

#[tokio::test]
async fn actual_downgrade_or_late_reply_is_durable_before_any_dependent_events() {
    for (behavior, revoke) in [
        (Behavior::Downgrade, false),
        (Behavior::AcceptedBeforeStop, false),
        (Behavior::AcceptedBeforeStop, true),
    ] {
        let f = Fixture::new(Role::Coordinator).await;
        sqlx::query(
            "CREATE TRIGGER response_first BEFORE INSERT ON run_event
            WHEN NEW.seq>2 AND NOT EXISTS (
                SELECT 1 FROM command WHERE run_id=NEW.run_id AND kind='respond'
                    AND completed=1 AND allowed IS NOT NULL
            ) BEGIN SELECT RAISE(ABORT,'premature event'); END",
        )
        .execute(f.store.pool())
        .await
        .unwrap();
        let (handle, mut checkpoints) = f.controlled(behavior).await;
        let grant = f.grant().await;
        let Job::Respond {
            run_id,
            approval_id,
            ..
        } = grant
        else {
            unreachable!()
        };
        assert!(handle.try_job(grant));
        let release = submitted(&mut checkpoints).await;
        assert_eq!(f.events().await.len(), 2);
        let accepted = behavior == Behavior::AcceptedBeforeStop;
        if revoke {
            handle.revoke();
            journal::due_denial(&f.store, run_id, true).await.unwrap();
        } else if accepted {
            journal::stop(&f.store, run_id, Uuid::new_v4())
                .await
                .unwrap();
            handle.stop();
        }
        release.send(()).unwrap();
        if accepted {
            let checkpoint = timeout(Duration::from_secs(5), checkpoints.recv())
                .await
                .unwrap();
            let Some(Checkpoint::Interrupted(ctx)) = checkpoint else {
                panic!("expected interrupt");
            };
            // The native interrupt has returned, but no terminal evidence
            // can arrive until the test releases it here.
            let state = f.wait(|s| s.through >= 3).await;
            assert!(state.stopping && state.phase == Phase::Launched && state.through == 3);
            assert!(!handle.is_finished());
            assert!(!ctx.mcp().socket.exists());
            ctx.emit(finish(Outcome::Canceled, "interrupted", "Stopped"))
                .await
                .unwrap();
        }
        timeout(Duration::from_secs(5), handle.join())
            .await
            .unwrap()
            .unwrap();
        let events = f.events().await;
        let expected = if accepted {
            Outcome::Canceled
        } else {
            Outcome::Failed
        };
        assert!(matches!(events[2..],[RuntimeEvent::ToolFinished { .. },
            RuntimeEvent::TurnFinished { outcome, .. }] if outcome==expected));
        if accepted && !revoke {
            let ack = journal::pending(&f.store, run_id).await.unwrap().unwrap();
            assert!(matches!(ack, Client::StopAck { .. }));
            journal::confirmed(&f.store, &ack).await.unwrap();
        }
        journal::acknowledge(&f.store, run_id, 2, false, false)
            .await
            .unwrap();
        assert!(
            journal::pending(&f.store, run_id).await.unwrap()
                == Some(Client::ResponseAck {
                    run_id,
                    approval_id,
                    allowed: accepted
                })
        );
    }
}
