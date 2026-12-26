//! A single Codex app-server and ordered event producer per run.
//! The installed CLI owns its login. See docs/codex.md.
mod approvals;
mod events;
mod setup;
mod text;
mod wire;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::Duration,
};

use akaito_protocol::{
    MAX_FRAME_BYTES, MAX_NATIVE_CHARS, MAX_TEXT_CHARS, RecentMessage, Runtime, RuntimeEvent,
};
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::timeout,
};
use uuid::Uuid;

use super::{Adapter, Capabilities, Context, EVENT_CAPACITY, Error, mcp, validate_prompt};
use approvals::Request;
use events::Turn;
use wire::{Pipe, Process};

const SETUP: Duration = Duration::from_secs(35);
const OPERATION: Duration = Duration::from_secs(4);
const LOST: Error = Error::Disconnected {
    proven_stopped: false,
};
// Never forget an old ID and accidentally let a late reply target new work.
const MAX_IDS: usize = 4096;

pub struct Codex {
    executable: PathBuf,
    live: Option<Live>,
}

struct Live {
    commands: mpsc::Sender<Command>,
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<Result<(), Error>>,
}

enum Input {
    Prompt(String, Vec<RecentMessage>),
    Steer(String),
    Interrupt,
    Respond(String, bool),
}

struct Command {
    input: Input,
    reply: oneshot::Sender<Result<bool, Error>>,
}

impl Codex {
    pub fn new(executable: PathBuf) -> Self {
        Self {
            executable,
            live: None,
        }
    }

    fn check_executable(&self) -> Result<(), Error> {
        if !self.executable.is_absolute()
            || !self
                .executable
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        {
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    async fn send(&mut self, input: Input) -> Result<bool, Error> {
        let live = self.live.as_ref().ok_or(Error::Unavailable)?;
        let (reply, answer) = oneshot::channel();
        live.commands
            .try_send(Command { input, reply })
            .map_err(|_| LOST)?;
        match timeout(OPERATION, answer).await {
            Ok(Ok(result)) => result,
            // Dropping shutdown cancels even an event send stalled behind
            // a full receiver. Never reuse a session after a lost receipt.
            _ => {
                let _ = self.close().await;
                Err(LOST)
            }
        }
    }
}

#[async_trait]
impl Adapter for Codex {
    async fn initialize(&mut self) -> Result<Capabilities, Error> {
        self.check_executable()?;
        Ok(Capabilities {
            resume: true,
            history_replay: false,
            steer: true,
            approval_kinds: &["command", "file", "mcp"],
            mcp_transports: &["stdio", "unix"],
            usage_reporting: true,
            sandbox_controls: true,
        })
    }

    async fn open(&mut self, context: Context, resume_ref: Option<String>) -> Result<bool, Error> {
        self.check_executable()?;
        if self.live.is_some()
            || context.start().runtime != Runtime::Codex
            || context.cwd().to_str().is_none()
            || context.mcp().executable.to_str().is_none()
            || context.mcp().socket.to_str().is_none()
            || resume_ref
                .as_ref()
                .is_some_and(|id| !context.previously_used() || !uuid(id))
        {
            return Err(Error::InvalidContext);
        }
        let resumed = resume_ref.is_some();
        let (mut process, pipe) = Process::spawn(&self.executable, context.cwd())?;
        let mut session = Session {
            context,
            pipe,
            sequence: 0,
            thread: None,
            turn: None,
            ready: Some(resumed),
            early: VecDeque::new(),
            turns: HashSet::new(),
            requests: HashMap::new(),
            seen: HashSet::new(),
            mcp_offered: HashSet::new(),
        };
        // No prompt can be submitted here. Only a definite resume refusal
        // permits opening another process, once, at the runner's discretion.
        let closed = session.context.clone();
        let opened = tokio::select! {
            biased;
            _ = closed.closed() => Err(Error::Unavailable),
            result = timeout(SETUP, session.open(resume_ref.as_deref())) =>
                result.unwrap_or(Err(Error::Unavailable)),
        };
        if let Err(error) = opened {
            process.reap().await?;
            return Err(error);
        }

        let (commands, inbox) = mpsc::channel(1);
        let (shutdown, stop) = oneshot::channel();
        let task = tokio::spawn(async move {
            // Dropping the adapter also drops shutdown. Keep the reaper
            // alive to join the direct child even when the runner aborts.
            let run = async {
                if session.serve(inbox).await.is_err() {
                    // A full event channel must not keep a failed runtime running.
                    process.stop();
                    let _ = closed
                        .emit(RuntimeEvent::RuntimeDisconnected {
                            reason: LOST.to_string(),
                            proven_stopped: false,
                        })
                        .await;
                }
            };
            tokio::select! {
                biased;
                _ = stop => {}
                _ = closed.closed() => {}
                _ = run => {}
            }
            process.reap().await
        });
        self.live = Some(Live {
            commands,
            shutdown,
            task,
        });
        Ok(resumed)
    }

    async fn prompt(&mut self, text: &str, notices: &[RecentMessage]) -> Result<(), Error> {
        validate_prompt(text, notices)?;
        self.send(Input::Prompt(text.into(), notices.to_vec()))
            .await
            .map(drop)
    }

    async fn steer(&mut self, text: &str) -> Result<(), Error> {
        validate_prompt(text, &[])?;
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(Error::InvalidContext);
        }
        self.send(Input::Steer(text.into())).await.map(drop)
    }

    async fn interrupt(&mut self) -> Result<(), Error> {
        self.send(Input::Interrupt).await.map(drop)
    }

    async fn respond(&mut self, native_id: &str, allow: bool) -> Result<bool, Error> {
        if native_id.len() > MAX_NATIVE_CHARS {
            return Err(Error::TooLate);
        }
        self.send(Input::Respond(native_id.into(), allow)).await
    }

    async fn close(&mut self) -> Result<(), Error> {
        if let Some(live) = self.live.take() {
            let _ = live.shutdown.send(());
            live.task.await.map_err(|_| LOST)??;
        }
        Ok(())
    }
}

fn uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|v| !v.is_nil() && v.to_string() == id)
}

struct Session {
    context: Context,
    pipe: Pipe,
    sequence: i64,
    thread: Option<String>,
    turn: Option<Turn>,
    // Some(resumed) only when a prompt can be submitted.
    ready: Option<bool>,
    early: VecDeque<Value>,
    turns: HashSet<String>,
    requests: HashMap<String, Request>,
    seen: HashSet<String>,
    // At most one per seen request. A new request ID cannot authorize
    // the same native tool item twice, even after native resolution.
    mcp_offered: HashSet<String>,
}

impl Session {
    async fn serve(&mut self, mut inbox: mpsc::Receiver<Command>) -> Result<(), Error> {
        loop {
            tokio::select! {
                biased;
                // Consume already buffered revocations and completions before
                // answering. Even a stalled command has a hard outer deadline.
                frame = self.pipe.read() => {
                    self.receive(&frame?.0).await?;
                }
                command = inbox.recv() => {
                    let Some(Command { input, mut reply }) = command else { return Ok(()) };
                    let answer = tokio::select! {
                        biased;
                        _ = reply.closed() => return Err(LOST),
                        result = self.command(input) => result,
                    };
                    reply.send(answer).map_err(|_| LOST)?;
                    if answer == Err(LOST) {
                        return Err(LOST);
                    }
                }
            }
        }
    }

    async fn command(&mut self, input: Input) -> Result<bool, Error> {
        match input {
            Input::Prompt(text, notices) => {
                let resumed = self.ready.ok_or(Error::TooLate)?;
                let text = if self.turns.is_empty() {
                    if !notices.is_empty() {
                        return Err(Error::InvalidContext);
                    }
                    text
                } else {
                    self.context.continuation_prompt(&text, &notices)?
                };
                self.ready = None;
                let params = json!({
                    "threadId": self.thread,
                    "input": [{"type":"text", "text":text}],
                    "cwd": self.context.cwd(),
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandboxPolicy": setup::policy(),
                });
                let result = self.call("turn/start", params).await?;
                let turn = Turn::start(&result["turn"])?;
                // A reply and an early lifecycle notification must refer
                // to the same work before we acknowledge or expose either.
                for frame in &self.early {
                    let params = &frame["params"];
                    if params
                        .get("threadId")
                        .is_some_and(|id| !id.is_null() && id.as_str() != self.thread.as_deref())
                        || params.get("turnId").is_some_and(|id| *id != turn.id)
                        || (matches!(
                            frame["method"].as_str(),
                            Some("turn/started" | "turn/completed")
                        ) && (params["turn"]["id"] != turn.id
                            || params["threadId"].as_str() != self.thread.as_deref()))
                    {
                        return Err(LOST);
                    }
                }
                if self.turns.len() >= MAX_IDS || !self.turns.insert(turn.id.clone()) {
                    return Err(LOST);
                }
                self.turn = Some(turn);
                self.context
                    .emit(
                        self.context
                            .turn_started(resumed, self.thread.clone(), true),
                    )
                    .await?;
                while let Some(frame) = self.early.pop_front() {
                    self.receive(&frame).await?;
                }
            }
            Input::Steer(text) => {
                let turn = self
                    .turn
                    .as_ref()
                    .filter(|t| !t.stopping)
                    .ok_or(Error::TooLate)?;
                let expected = turn.id.clone();
                let result = self
                    .call(
                        "turn/steer",
                        json!({
                            "threadId": self.thread,
                            "expectedTurnId": expected,
                            "input": [{"type":"text", "text":text}],
                        }),
                    )
                    .await?;
                if result["turnId"] != expected {
                    return Err(LOST);
                }
            }
            Input::Interrupt => {
                let turn = self.turn.as_mut().ok_or(Error::TooLate)?;
                if turn.stopping {
                    return Ok(false);
                }
                turn.stopping = true;
                let params = json!({"threadId": self.thread, "turnId": turn.id});
                let accepted = self.call("turn/interrupt", params).await?;
                if accepted != json!({}) {
                    return Err(LOST);
                }
            }
            Input::Respond(id, allow) => return self.respond(&id, allow).await,
        }
        Ok(false)
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        self.sequence += 1;
        self.pipe
            .write(json!({"id":self.sequence, "method":method, "params":params}))
            .await?;
        let mut bytes = 0;
        loop {
            let (mut frame, size) = self.pipe.read().await?;
            if frame.get("method").is_some() {
                if method == "turn/start" {
                    // A started notification can arrive before the response.
                    // Never expose work until the returned turn ID is known.
                    bytes += size;
                    if self.early.len() >= EVENT_CAPACITY || bytes > MAX_FRAME_BYTES {
                        return Err(LOST);
                    }
                    self.early.push_back(frame);
                } else {
                    self.receive(&frame).await?;
                }
                continue;
            }
            if frame["id"].as_i64() != Some(self.sequence) {
                return Err(LOST);
            }
            if frame["result"].is_object() {
                return Ok(frame["result"].take());
            }
            let error = &frame["error"];
            if error["message"].is_string() {
                match (method, error["code"].as_i64()) {
                    ("thread/resume", Some(-32600))
                        if self.thread.is_none()
                            && params["threadId"].as_str().is_some_and(|id| {
                                error["message"] == format!("no rollout found for thread id {id}")
                            }) =>
                    {
                        return Err(Error::CannotResume);
                    }
                    ("turn/steer", Some(-32601)) => return Err(Error::UnsupportedSteer),
                    ("turn/steer", Some(-32600 | -32602)) => return Err(Error::TooLate),
                    ("turn/interrupt", Some(-32600 | -32602)) if self.turn.is_none() => {
                        return Err(Error::TooLate);
                    }
                    _ => {}
                }
            }
            return Err(LOST);
        }
    }
}
