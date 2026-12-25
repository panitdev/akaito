//! One deterministic local producer per run. See docs/fake.md.

mod script;
mod steps;

use std::time::Duration;

use akaito_protocol::{MAX_NATIVE_CHARS, MAX_TEXT_CHARS, Outcome, RecentMessage, Role, Runtime};
use async_trait::async_trait;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::sleep,
};

use super::{Adapter, Capabilities, Context, Error, validate_prompt};
use crate::now_ms;
pub use script::Config;
use steps::Next;

pub struct Fake {
    config: Config,
    live: Option<Live>,
}

struct Live {
    commands: mpsc::Sender<Command>,
    task: JoinHandle<()>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.task.abort();
    }
}

enum Input {
    Prompt { text: String, has_notices: bool },
    Interrupt,
    Respond(String, bool),
}

struct Command {
    input: Input,
    reply: oneshot::Sender<Result<bool, Error>>,
}

const LOST: Error = Error::Disconnected {
    proven_stopped: false,
};

impl Fake {
    pub fn new(config: Config) -> Self {
        Self { config, live: None }
    }

    async fn send(&self, input: Input) -> Result<bool, Error> {
        let live = self.live.as_ref().ok_or(Error::Unavailable)?;
        let (reply, answer) = oneshot::channel();
        live.commands
            .send(Command { input, reply })
            .await
            .map_err(|_| LOST)?;
        answer.await.map_err(|_| LOST)?
    }
}

#[async_trait]
impl Adapter for Fake {
    async fn initialize(&mut self) -> Result<Capabilities, Error> {
        Ok(Capabilities {
            approval_kinds: &["simulation"],
            mcp_transports: &["unix"],
            usage_reporting: true,
            // No subprocesses, checkout writes, or arbitrary programs.
            sandbox_controls: true,
            ..Capabilities::default()
        })
    }

    async fn open(&mut self, context: Context, resume_ref: Option<String>) -> Result<bool, Error> {
        if self.live.is_some() || context.start().runtime != Runtime::Fake {
            return Err(Error::InvalidContext);
        }
        if resume_ref.is_some() {
            return Err(Error::CannotResume);
        }
        let config = self.config.clone();
        let (commands, mut receiver) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = context.closed() => {}
                _ = produce(&context, &config, &mut receiver) => {}
            }
        });
        self.live = Some(Live { commands, task });
        Ok(false)
    }

    async fn prompt(&mut self, text: &str, notices: &[RecentMessage]) -> Result<(), Error> {
        validate_prompt(text, notices)?;
        // The script has no use for notice contents. Keep them out of echo.
        self.send(Input::Prompt {
            text: text.to_owned(),
            has_notices: !notices.is_empty(),
        })
        .await
        .map(drop)
    }

    async fn steer(&mut self, _: &str) -> Result<(), Error> {
        Err(Error::UnsupportedSteer)
    }

    async fn interrupt(&mut self) -> Result<(), Error> {
        self.send(Input::Interrupt).await.map(drop)
    }

    async fn respond(&mut self, native_id: &str, allow: bool) -> Result<bool, Error> {
        if native_id.chars().take(MAX_NATIVE_CHARS + 1).count() > MAX_NATIVE_CHARS {
            return Err(Error::TooLate);
        }
        self.send(Input::Respond(native_id.to_owned(), allow)).await
    }

    async fn close(&mut self) -> Result<(), Error> {
        if let Some(mut live) = self.live.take() {
            live.task.abort();
            let _ = (&mut live.task).await;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Phase<'a> {
    Ready { continuation: bool, role: Role },
    Busy,
    Approval { id: &'a str, expires_at: i64 },
    Stopping,
    Finished,
}

type Commands = mpsc::Receiver<Command>;

// A positive reply means this producer actually accepted the operation.
// Approval expiry also runs in the journal owner while the link is offline.
// Wait here for its response so it can persist what the runtime accepted.
async fn receive(commands: &mut Commands, phase: Phase<'_>) -> Option<Input> {
    while let Some(Command { mut input, reply }) = commands.recv().await {
        let accepted = match (&mut input, phase) {
            (Input::Prompt { text, has_notices }, Phase::Ready { continuation, role }) => {
                if (*has_notices && (!continuation || role != Role::Coordinator))
                    || (continuation && text.chars().count() > MAX_TEXT_CHARS)
                {
                    let _ = reply.send(Err(Error::InvalidContext));
                    continue;
                }
                false
            }
            (Input::Interrupt, Phase::Busy | Phase::Approval { .. }) => false,
            (Input::Interrupt, Phase::Stopping) => {
                let _ = reply.send(Ok(false));
                continue;
            }
            (Input::Respond(native_id, allow), Phase::Approval { id, expires_at })
                if native_id == id =>
            {
                *allow &= now_ms() < expires_at;
                *allow
            }
            _ => {
                let _ = reply.send(Err(Error::TooLate));
                continue;
            }
        };
        let _ = reply.send(Ok(accepted));
        return Some(input);
    }
    None
}

async fn produce(context: &Context, config: &Config, commands: &mut Commands) -> Result<(), Error> {
    let mut turns = config.turns(context).iter();
    let role = context.start().role;
    let demo = script::demo(role);
    let mut continuation = false;
    while let Some(Input::Prompt { text, .. }) =
        receive(commands, Phase::Ready { continuation, role }).await
    {
        context
            .emit(context.turn_started(continuation, None, false))
            .await?;
        // Echo only the human task. The initial envelope contains private
        // instructions and context unrelated to that message.
        let task = if continuation {
            &text
        } else {
            &context.start().prompt
        };
        let turn = turns.next().unwrap_or(&demo);
        match play(context, commands, turn, task).await? {
            Outcome::Succeeded => continuation = true,
            Outcome::Canceled => {
                let stop = async {
                    sleep(Duration::from_millis(config.cancel_delay_ms())).await;
                    context
                        .emit(steps::finish(
                            Outcome::Canceled,
                            "interrupted",
                            "Stopped. 중지했습니다.",
                        ))
                        .await
                };
                tokio::select! {
                    _ = receive(commands, Phase::Stopping) => return Ok(()),
                    result = stop => result?,
                }
                break;
            }
            _ => break,
        }
    }
    receive(commands, Phase::Finished).await;
    Ok(())
}

async fn play(
    context: &Context,
    commands: &mut Commands,
    turn: &[script::Step],
    task: &str,
) -> Result<Outcome, Error> {
    let mut issue = context.start().issue.as_ref().map(|issue| issue.id);
    for step in turn {
        // No detached writers or calls. A stop drops even a blocked MCP
        // request, a delay or a send waiting for event capacity.
        let next = tokio::select! {
            biased;
            _ = receive(commands, Phase::Busy) => return Ok(Outcome::Canceled),
            next = steps::run(context, step, task, &mut issue) => next?,
        };
        match next {
            Next::Continue => {}
            Next::Finished(outcome) => return Ok(outcome),
            Next::Approval { id, expires_at } => {
                let phase = Phase::Approval {
                    id: &id,
                    expires_at,
                };
                let Some(Input::Respond(_, allowed)) = receive(commands, phase).await else {
                    return Ok(Outcome::Canceled);
                };
                tokio::select! {
                    biased;
                    _ = receive(commands, Phase::Busy) => return Ok(Outcome::Canceled),
                    result = steps::decision(context, id, allowed) => result?,
                }
                if !allowed {
                    return Ok(Outcome::Failed);
                }
            }
        }
    }
    // Config requires a terminal step.
    Err(Error::InvalidContext)
}
