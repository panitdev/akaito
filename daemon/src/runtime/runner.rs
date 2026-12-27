//! One owner per durable launch. The link owns acknowledgements. See docs/runner.md.

mod session;
mod stream;

use akaito_protocol::{Job, Outcome, Role, RuntimeEvent, Server};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
use uuid::Uuid;

use super::{Adapter, Config, Context, Error as NativeError, mcp};
use crate::{
    Error, Result, Store, git,
    journal::{self, Launch, Phase},
};
use session::Session;

const JOB_CAPACITY: usize = 8;

#[derive(Clone, Copy, Default, PartialEq)]
struct Control {
    continuation: i64,
    stop: bool,
    revoked: bool,
    closed: bool,
}

impl Control {
    fn ending(&self) -> bool {
        self.stop || self.revoked || self.closed
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ready {
    Busy,
    Steer,
    Continue,
}

/// Keep this handle across reconnects and join the task before releasing the store lock.
#[must_use]
pub struct Handle {
    id: Uuid,
    role: Role,
    fenced: std::sync::Arc<std::sync::Mutex<bool>>,
    control: watch::Sender<Control>,
    ready: watch::Receiver<Ready>,
    jobs: mpsc::Sender<(i64, Job)>,
    task: JoinHandle<Result<()>>,
}

impl Handle {
    fn ready(&self, expected: Ready) -> bool {
        !self.is_finished() && !self.control.borrow().ending() && *self.ready.borrow() == expected
    }

    pub fn can_steer(&self) -> bool {
        self.ready(Ready::Steer)
    }

    /// Pass this snapshot to journal::acknowledge for both sync and EventAck.
    pub fn can_continue(&self) -> bool {
        self.ready(Ready::Continue)
    }

    /// Admission to the queue never acknowledges delivery.
    pub fn try_job(&self, job: Job) -> bool {
        if self.role == Role::Worker
            && matches!(&job, Job::Input { notices, .. } if !notices.is_empty())
        {
            return false;
        }
        let (Job::Input { run_id, .. } | Job::Respond { run_id, .. }) = &job else {
            return false;
        };
        let control = *self.control.borrow();
        if *run_id != self.id || control.ending() {
            return false;
        }
        let frame = Server::Work { job };
        if frame.validate().is_err() {
            return false;
        }
        let Server::Work { job } = frame else {
            unreachable!()
        };
        self.jobs.try_send((control.continuation, job)).is_ok()
    }

    /// Fence native writes before even awaiting the durable Stop.
    pub(crate) fn fence_approvals(&self) {
        *self.fenced.lock().unwrap() = true;
    }

    /// Only after journal::stop commits. This bypasses the job queue.
    pub fn stop(&self) {
        self.fence_approvals();
        self.control.send_modify(|c| c.stop = true);
    }

    /// For lost authority, never for an ordinary link disconnect.
    pub fn revoke(&self) {
        self.fence_approvals();
        self.control.send_modify(|c| c.revoked = true);
    }

    /// Only on Ack::Continue. Duplicates cannot grant another prompt.
    pub fn continued(&self, cursor: i64) {
        self.control.send_if_modified(|c| {
            if c.ending() || cursor <= c.continuation {
                return false;
            }
            c.continuation = cursor;
            true
        });
    }

    /// Only on Ack::Closed. An unsuccessful terminal may already have exited.
    pub fn close(&self) {
        self.fence_approvals();
        self.control.send_modify(|c| c.closed = true);
    }

    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub async fn join(mut self) -> Result<()> {
        (&mut self.task).await.map_err(|_| Error::Io)?
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Last resort. A dropped owner is a crash, never proof of success.
        self.fence_approvals();
        self.task.abort();
    }
}

struct Run {
    store: Store,
    id: Uuid,
    fenced: std::sync::Arc<std::sync::Mutex<bool>>,
    control: watch::Receiver<Control>,
    ready: watch::Sender<Ready>,
    jobs: mpsc::Receiver<(i64, Job)>,
    calls: mpsc::Sender<mcp::ToolCall>,
}

/// Consume the unique value returned by journal::launch after a committed grant.
pub fn spawn(
    store: Store,
    launch: Launch,
    config: impl Into<Config>,
    calls: mpsc::Sender<mcp::ToolCall>,
) -> Handle {
    let adapter = config.into().adapter(launch.start.runtime);
    spawn_with(store, launch, adapter, calls)
}

fn spawn_with(
    store: Store,
    launch: Launch,
    adapter: Option<Box<dyn Adapter>>,
    calls: mpsc::Sender<mcp::ToolCall>,
) -> Handle {
    let id = launch.start.run_id;
    let (control, signals) = watch::channel(Control::default());
    let (ready, status) = watch::channel(Ready::Busy);
    let (jobs, inbox) = mpsc::channel(JOB_CAPACITY);
    let fenced = std::sync::Arc::default();
    let run = Run {
        fenced: std::sync::Arc::clone(&fenced),
        store,
        id,
        control: signals,
        ready,
        jobs: inbox,
        calls,
    };
    Handle {
        fenced,
        id,
        role: launch.start.role,
        control,
        ready: status,
        jobs,
        task: tokio::spawn(run.start(launch, adapter)),
    }
}

fn finish(outcome: Outcome, reason: &'static str, result: impl ToString) -> RuntimeEvent {
    RuntimeEvent::TurnFinished {
        outcome,
        native_stop_reason: Some(reason.into()),
        result: result.to_string(),
    }
}

async fn ending(control: &mut watch::Receiver<Control>) {
    let _ = control.wait_for(Control::ending).await;
}

impl Run {
    async fn state(&self) -> Result<journal::State> {
        journal::state(&self.store, self.id)
            .await?
            .ok_or(Error::JournalConflict)
    }

    /// Before submission or between turns, this task can prove no turn is running.
    async fn idle_end(&self, failure: Option<RuntimeEvent>) -> Result<()> {
        if self.control.borrow().revoked {
            journal::due_denial(&self.store, self.id, true).await?;
        }
        let state = self.state().await?;
        if state.phase == Phase::Launched {
            let event = match failure {
                Some(event) if !state.stopping && !self.control.borrow().ending() => event,
                _ => finish(Outcome::Canceled, "stopped", "Stopped. 중지했습니다."),
            };
            journal::append(&self.store, self.id, event).await?;
        }
        Ok(())
    }

    async fn start(self, launch: Launch, adapter: Option<Box<dyn Adapter>>) -> Result<()> {
        let Some(adapter) = adapter else {
            return self
                .idle_end(Some(finish(
                    Outcome::Failed,
                    "runtime_unavailable",
                    NativeError::Unavailable,
                )))
                .await;
        };

        // Git verifies the registration and the launch claim on both sides of
        // filesystem work. Never select an executable or path from the job.
        if self.control.borrow().ending() || self.state().await?.stopping {
            return self.idle_end(None).await;
        }
        // Never drop an in-progress worktree add after the base has been
        // pinned. Leave a verifiable checkout for an explicit later Continue.
        let (cwd, checkout) = match git::prepare(&self.store, &launch.start).await {
            Ok(prepared) => prepared,
            Err(Error::Storage) => return Err(Error::Storage),
            Err(_) => {
                return self
                    .idle_end(Some(finish(
                        Outcome::Failed,
                        "checkout_failed",
                        Error::Checkout,
                    )))
                    .await;
            }
        };
        if self.state().await?.stopping || self.control.borrow().ending() {
            return self.idle_end(None).await;
        }
        let settings = || -> Result<_> {
            let (mut context, receiver) = Context::new(
                launch.start,
                cwd,
                checkout,
                launch.used,
                std::env::current_exe()?,
                mcp::socket_path(self.store.dir())?,
            )
            .map_err(|_| Error::InvalidData)?;
            context.fenced = self.fenced.clone();
            // At most one waiter per connection, up to four in the local relay.
            let (tools, calls) = mpsc::channel(4);
            let relay = mcp::Server::start(&context, tools)?;
            Ok((context, receiver, relay, calls))
        };
        let Ok((context, receiver, relay, calls)) = settings() else {
            return self
                .idle_end(Some(finish(
                    Outcome::Failed,
                    "session_unavailable",
                    NativeError::Unavailable,
                )))
                .await;
        };
        Session::new(self, adapter, receiver, relay, calls)
            .execute(context, launch.native_ref)
            .await
    }
}

#[cfg(test)]
mod tests;
