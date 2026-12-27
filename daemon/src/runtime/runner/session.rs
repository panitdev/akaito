use std::{collections::HashMap, time::Duration};

use akaito_protocol::{ErrorCode, InputMode, Job, Outcome, Runtime, RuntimeEvent};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep, sleep_until},
};
use uuid::Uuid;

use super::{
    Context, NativeError, Ready, Run, finish, mcp,
    stream::{LOST, OPERATION_TIMEOUT, Stream},
};
use crate::{
    Error, Result, journal, now_ms,
    runtime::{Adapter, Capabilities},
};

#[derive(Clone, Copy, PartialEq)]
enum Turn {
    Idle,
    Starting { history_lost: bool },
    Active,
    Finished(i64),
    Waiting(i64),
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error(transparent)]
    Journal(#[from] Error),
    #[error(transparent)]
    Native(#[from] NativeError),
    #[error("journal full")]
    Overflow,
}

type Running<T> = std::result::Result<T, Failure>;

pub(super) struct Session {
    run: Run,
    adapter: Box<dyn Adapter>,
    stream: Stream,
    calls: mpsc::Receiver<mcp::ToolCall>,
    capabilities: Capabilities,
    turn: Turn,
    stopping: bool,
    // The journal admits at most PAGE_SIZE unanswered requests per run.
    requests: HashMap<String, (Uuid, i64)>,
}

impl Session {
    pub fn new(
        run: Run,
        adapter: Box<dyn Adapter>,
        receiver: mpsc::Receiver<RuntimeEvent>,
        relay: mcp::Server,
        calls: mpsc::Receiver<mcp::ToolCall>,
    ) -> Self {
        Self {
            stream: Stream::new(receiver, relay, run.control.clone()),
            run,
            calls,
            adapter,
            capabilities: Capabilities::default(),
            turn: Turn::Idle,
            stopping: false,
            requests: HashMap::new(),
        }
    }

    pub async fn execute(mut self, context: Context, native_ref: Option<String>) -> Result<()> {
        let runtime = context.start().runtime;
        let result = self.drive(context, native_ref).await;
        self.run.ready.send_replace(Ready::Busy);
        self.stream.shutdown().await;
        let closed = self.adapter.close().await;
        let event = match result {
            Ok(()) => return closed.map_err(|_| Error::Io),
            Err(Failure::Journal(error)) => return Err(error),
            Err(Failure::Overflow) => RuntimeEvent::RuntimeDisconnected {
                reason: Error::JournalFull.to_string(),
                // Only joining the in-process producer proves termination.
                // An external process may leave work behind after close.
                proven_stopped: runtime == Runtime::Fake && closed.is_ok(),
            },
            Err(Failure::Native(NativeError::Disconnected { proven_stopped })) => {
                RuntimeEvent::RuntimeDisconnected {
                    reason: LOST.to_string(),
                    proven_stopped,
                }
            }
            Err(Failure::Native(error)) if self.turn == Turn::Idle => {
                return self
                    .run
                    .idle_end(Some(finish(Outcome::Failed, "open_failed", error)))
                    .await;
            }
            Err(Failure::Native(_)) => RuntimeEvent::RuntimeDisconnected {
                reason: LOST.to_string(),
                proven_stopped: false,
            },
        };
        self.report_loss(event).await
    }

    async fn report_loss(&mut self, event: RuntimeEvent) -> Result<()> {
        loop {
            let control = *self.run.control.borrow_and_update();
            if control.revoked {
                journal::due_denial(&self.run.store, self.run.id, true).await?;
            }
            match self.run.state().await?.phase {
                journal::Phase::Launched => {
                    journal::append(&self.run.store, self.run.id, event).await?;
                    return Ok(());
                }
                // The driver might already have sampled live=true. Wait for its
                // decision so a concurrently granted continuation gets evidence.
                journal::Phase::Finishing if !control.ending() => {
                    self.run.control.changed().await.map_err(|_| Error::Io)?;
                }
                _ => return Ok(()),
            }
        }
    }

    async fn drive(&mut self, context: Context, native_ref: Option<String>) -> Running<()> {
        let codex = context.start().runtime == Runtime::Codex;
        self.capabilities = self.stream.during(self.adapter.initialize()).await?;
        if !self.capabilities.sandbox_controls
            || self.capabilities.approval_kinds.is_empty()
            || !self.capabilities.mcp_transports.contains(&"unix")
            || (codex && !self.capabilities.mcp_transports.contains(&"stdio"))
        {
            return Err(NativeError::Unavailable.into());
        }
        if self.run.control.borrow().ending() {
            return Ok(self.run.idle_end(None).await?);
        }
        let resume = native_ref.filter(|_| self.capabilities.resume && context.previously_used());
        let mut requested = resume.is_some();
        // Codex allows 35 seconds for startup including MCP discovery.
        // Leave room for cleanup without extending active operations.
        let open_timeout = if codex {
            Duration::from_secs(40)
        } else {
            OPERATION_TIMEOUT
        };
        let resumed = match self
            .stream
            .during_for(open_timeout, self.adapter.open(context.clone(), resume))
            .await
        {
            Err(NativeError::CannotResume) if requested => {
                if self.run.control.borrow().ending() {
                    return Ok(self.run.idle_end(None).await?);
                }
                requested = false;
                self.stream
                    .during_for(open_timeout, self.adapter.open(context.clone(), None))
                    .await?
            }
            result => result?,
        };
        if resumed && !requested {
            return Err(NativeError::InvalidContext.into());
        }
        let prompt = context.initial_prompt(resumed)?;
        let history_lost = context.previously_used() && !resumed;
        drop(context);
        if self.run.state().await?.stopping || self.run.control.borrow().ending() {
            return Ok(self.run.idle_end(None).await?);
        }
        self.turn = Turn::Starting { history_lost };
        self.stream
            .during(self.adapter.prompt(&prompt, &[]))
            .await?;
        drop(prompt);
        self.listen(codex).await
    }

    async fn listen(&mut self, codex: bool) -> Running<()> {
        let mut shutdown = None;
        loop {
            let control = *self.run.control.borrow_and_update();
            if matches!(self.turn, Turn::Finished(_) | Turn::Waiting(_)) && control.ending() {
                return Ok(self.run.idle_end(None).await?);
            }
            if let Turn::Finished(cursor) = self.turn
                && control.continuation == cursor
            {
                let state = self.run.state().await?;
                if state.stopping {
                    return Ok(self.run.idle_end(None).await?);
                }
                if state.acked == cursor && state.waiting_for_prompt() {
                    self.turn = Turn::Waiting(cursor);
                    self.run.ready.send_replace(Ready::Busy);
                }
            }
            self.service().await?;
            // Stop alone waits for terminal evidence. A revoked daemon must
            // also drain its owners if a peer accepts interrupt then hangs.
            if codex && control.revoked {
                shutdown.get_or_insert_with(|| Instant::now() + OPERATION_TIMEOUT);
            }
            enum Work {
                Event(Option<RuntimeEvent>),
                Call(mcp::ToolCall),
                Job(i64, Job),
            }
            let until_expiry = self.until_expiry();
            // Stop, expiry and continuation signals take priority. Otherwise
            // alternate fairly even under continuous streaming or job replay.
            let work = tokio::select! {
                biased;
                _ = sleep_until(shutdown.unwrap_or_else(Instant::now)), if shutdown.is_some() => return Err(LOST.into()),
                _ = self.run.control.changed() => continue,
                _ = sleep(until_expiry), if !self.requests.is_empty() => continue,
                work = async {
                    tokio::select! {
                        event = self.stream.next() => Work::Event(event),
                        Some(call) = self.calls.recv(), if !matches!(self.turn, Turn::Starting { .. }) => Work::Call(call),
                        Some((cursor, job)) = self.run.jobs.recv(), if !self.stopping => Work::Job(cursor, job),
                    }
                } => work,
            };
            match work {
                Work::Event(event) => {
                    if self.record(event.ok_or(LOST)?).await? {
                        return Ok(());
                    }
                }
                Work::Call(call) => self.forward(call),
                Work::Job(cursor, job) => self.deliver(cursor, job).await?,
            }
        }
    }

    // A runtime can invoke a tool before prompt/respond returns. Only this
    // owner forwards it, after the turn start and any receipt have committed.
    fn forward(&self, call: mcp::ToolCall) {
        if call.reply.is_closed() {
            return;
        }
        if self.turn != Turn::Active
            || self.stopping
            || !self.requests.is_empty()
            || self.run.control.borrow().ending()
        {
            let _ = call.reply.send(Err(ErrorCode::Unauthorized));
        } else if let Err(error) = self.run.calls.try_send(call) {
            use mpsc::error::TrySendError;
            let (call, code) = match error {
                TrySendError::Full(call) => (call, ErrorCode::Busy),
                TrySendError::Closed(call) => (call, ErrorCode::Internal),
            };
            let _ = call.reply.send(Err(code));
        }
    }

    async fn interrupt(&mut self) -> Running<()> {
        self.stopping = true;
        self.run.ready.send_replace(Ready::Busy);
        let result = self.stream.during(self.adapter.interrupt()).await;
        self.stream.close_relay().await;
        match result {
            Ok(()) | Err(NativeError::TooLate) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn until_expiry(&self) -> Duration {
        let now = now_ms();
        let ms = self
            .requests
            .values()
            .map(|(_, time)| time - now)
            .min()
            .unwrap_or(1000);
        // Recheck wall time after a clock adjustment.
        Duration::from_millis(ms.clamp(0, 1000) as u64)
    }

    async fn service(&mut self) -> Running<()> {
        let control = *self.run.control.borrow();
        if control.ending() && !self.stopping {
            self.interrupt().await?;
        }
        if self.stopping || self.until_expiry().is_zero() {
            while let Some(response) =
                journal::due_denial(&self.run.store, self.run.id, control.revoked).await?
            {
                self.answer(response).await?;
            }
        }
        Ok(())
    }

    async fn answer(&mut self, mut response: journal::Response) -> Running<()> {
        let allow = response.authorize(&self.run.store).await?;
        // A grant goes straight to the adapter. A denial may have come from
        // a Stop committed just before the driver's signal became visible.
        if !self.stopping
            && ((!allow && self.run.state().await?.stopping) || self.run.control.borrow().ending())
        {
            self.interrupt().await?;
        }
        let submitted = allow && !self.stopping;
        let result = self
            .stream
            .during(self.adapter.respond(response.native_id(), submitted))
            .await;
        self.requests.remove(response.native_id());
        match result {
            Ok(true) if !submitted => return Err(LOST.into()),
            Ok(allowed) => {
                journal::responded(&self.run.store, &response, allowed).await?;
            }
            Err(NativeError::TooLate) => {} // An interrupt can close the native request.
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    async fn deliver(&mut self, cursor: i64, job: Job) -> Running<()> {
        let control = *self.run.control.borrow();
        if control.ending() || control.continuation != cursor {
            return Ok(());
        }
        match &job {
            Job::Respond { approval_id, .. }
                if self.requests.values().any(|(id, _)| id == approval_id) =>
            {
                if let journal::ResponseState::Send(response) =
                    journal::respond(&self.run.store, &job).await?
                {
                    self.answer(response).await?;
                }
            }
            Job::Input {
                mode,
                message_id,
                body,
                notices,
                ..
            } => {
                let steer = *mode == InputMode::Steer;
                let eligible = match mode {
                    InputMode::Steer => *self.run.ready.borrow() == Ready::Steer,
                    InputMode::Prompt => self.turn == Turn::Waiting(cursor),
                };
                if !eligible {
                    return Ok(());
                }
                match journal::input(&self.run.store, &job).await {
                    Ok(journal::Input::Deliver) => {}
                    Ok(_) => return Ok(()),
                    Err(Error::JournalConflict) if self.run.state().await?.stopping => {
                        return Ok(());
                    }
                    Err(error) => return Err(error.into()),
                }
                if self.run.control.borrow().ending() {
                    return Ok(());
                }
                if steer {
                    match self.stream.during(self.adapter.steer(body)).await {
                        Err(NativeError::TooLate | NativeError::UnsupportedSteer) => {
                            self.run.ready.send_replace(Ready::Busy);
                            return Ok(());
                        }
                        result => result?,
                    }
                } else {
                    self.turn = Turn::Starting {
                        history_lost: false,
                    };
                    self.stream
                        .during(self.adapter.prompt(body, notices))
                        .await?;
                }
                journal::delivered(&self.run.store, self.run.id, *message_id).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Returns true on final terminal evidence. A successful turn is only
    /// quiescent, pending the server's committed continuation decision.
    async fn record(&mut self, mut event: RuntimeEvent) -> Running<bool> {
        if matches!(self.turn, Turn::Finished(_) | Turn::Waiting(_)) {
            return Err(match event {
                RuntimeEvent::RuntimeDisconnected { proven_stopped, .. } => {
                    NativeError::Disconnected { proven_stopped }
                }
                _ => LOST,
            }
            .into());
        }
        match &mut event {
            RuntimeEvent::TurnStarted {
                history_lost,
                can_steer,
                ..
            } => {
                let Turn::Starting {
                    history_lost: expected,
                } = self.turn
                else {
                    return Err(LOST.into());
                };
                *history_lost = expected;
                *can_steer &= self.capabilities.steer && !self.stopping;
            }
            RuntimeEvent::TurnFinished {
                outcome: Outcome::Succeeded,
                ..
            } => {
                if self.turn != Turn::Active || !self.requests.is_empty() {
                    return Err(LOST.into());
                }
                // The driver can acknowledge immediately after the commit.
                self.run.ready.send_replace(Ready::Continue);
            }
            RuntimeEvent::TurnFinished { .. } | RuntimeEvent::RuntimeDisconnected { .. } => {
                self.run.ready.send_replace(Ready::Busy);
                self.stream.close_relay().await;
            }
            _ if self.turn != Turn::Active => return Err(LOST.into()),
            _ => {}
        }
        let seq = self.persist(&event).await?;
        match event {
            RuntimeEvent::TurnStarted { can_steer, .. } => {
                self.turn = Turn::Active;
                if can_steer && !self.stopping {
                    self.run.ready.send_replace(Ready::Steer);
                }
            }
            RuntimeEvent::RequestPending {
                native_id,
                approval_id,
                expires_at,
                ..
            } => {
                self.requests.insert(native_id, (approval_id, expires_at));
            }
            RuntimeEvent::RequestWithdrawn { approval_id } => {
                self.requests.retain(|_, (id, _)| *id != approval_id);
            }
            RuntimeEvent::TurnFinished {
                outcome: Outcome::Succeeded,
                ..
            } if !self.stopping => {
                self.turn = Turn::Finished(seq);
            }
            RuntimeEvent::TurnFinished { .. } | RuntimeEvent::RuntimeDisconnected { .. } => {
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }

    async fn persist(&mut self, event: &RuntimeEvent) -> Running<i64> {
        let mut retried_unseen = false;
        loop {
            match journal::append(&self.run.store, self.run.id, event.clone()).await {
                Ok(seq) => return Ok(seq),
                Err(Error::JournalFull) => {}
                Err(error) => return Err(error.into()),
            }
            self.service().await?;
            let (buffered_expiry, unseen) = self.stream.blocked_expiry();
            let mut expiry = buffered_expiry.unwrap_or(i64::MAX);
            if let RuntimeEvent::RequestPending { expires_at, .. } = event {
                expiry = expiry.min(*expires_at);
            }
            let remaining = expiry - now_ms();
            // An unread event beyond a full lookahead may itself be an
            // approval. Give the journal one retry, then fail closed rather
            // than waiting indefinitely on a deadline we cannot inspect.
            if self.run.control.borrow().revoked || remaining <= 0 || (unseen && retried_unseen) {
                if !self.stopping {
                    self.interrupt().await?;
                }
                return Err(Failure::Overflow);
            }
            retried_unseen = unseen;
            let pause = self
                .until_expiry()
                .min(Duration::from_millis(remaining.min(50) as u64));
            tokio::select! {
                _ = sleep(pause) => {}
                _ = self.run.control.changed() => {}
            }
        }
    }
}
