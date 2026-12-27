use std::time::Duration;

use akaito_protocol::{Client, ErrorCode, Job, Server};
use tokio::time::Instant;
use uuid::Uuid;

use super::{Driver, Waiting};
use crate::{
    Error, Result, journal,
    link::Link,
    runtime::{mcp::ToolCall, runner},
};

impl Driver {
    /// Return true for offered work, even when native acceptance is pending.
    pub(super) async fn poll(&mut self, link: &mut Link) -> Result<bool> {
        let frame = Client::Poll {
            can_start: journal::can_start(&self.store).await?,
            can_steer: self
                .owners
                .iter()
                .filter_map(|(id, owner)| owner.can_steer().then_some(*id))
                .collect(),
        };
        let Server::Work { job } = self.request(link, &frame).await? else {
            return Err(Error::LinkProtocol);
        };
        let id = match job {
            Job::Idle {} => return Ok(false),
            Job::Start(start) => {
                let id = start.run_id;
                // An earlier Stop may be the only command on record.
                // It must never acquire a session through a late Start.
                if !journal::state(&self.store, id)
                    .await?
                    .is_some_and(|s| s.stopping)
                {
                    match journal::start(&self.store, &start).await {
                        Ok(_) => {}
                        Err(Error::JournalFull) => return Ok(false),
                        Err(error) => return Err(error),
                    }
                }
                id
            }
            Job::Stop { run_id, command_id } => {
                if let Some(owner) = self.owners.get(&run_id) {
                    owner.fence_approvals();
                }
                match journal::stop(&self.store, run_id, command_id).await {
                    Ok(_) => {}
                    Err(Error::JournalFull) => return Ok(false),
                    Err(error) => return Err(error),
                }
                if let Some(owner) = self.owners.get(&run_id) {
                    self.canceling.insert(run_id);
                    owner.stop();
                }
                run_id
            }
            Job::Respond { run_id, .. } | Job::Input { run_id, .. } => {
                if !self.canceling.contains(&run_id)
                    && let Some(owner) = self.owners.get(&run_id)
                {
                    owner.try_job(job);
                }
                // Enqueuing a job never acknowledges it. Check the journal
                // for an existing receipt, even after the owner has exited.
                if journal::state(&self.store, run_id).await?.is_none() {
                    return Ok(false);
                }
                run_id
            }
        };
        // Repeated offers for a failed delivery wait for its next normal
        // scan turn, even across several batches or a wrap to lower IDs.
        if self.failed_delivery != Some(id) {
            self.replay(link, id).await?;
        }
        Ok(true)
    }

    /// Send at most one committed item for this run. The journal orders
    /// command receipts relative to their prerequisite and dependent events.
    pub(super) async fn replay(&mut self, link: &mut Link, id: Uuid) -> Result<bool> {
        let Some(frame) = journal::pending(&self.store, id).await? else {
            if self.failed_delivery == Some(id) {
                self.failed_delivery = None;
            }
            return Ok(false);
        };
        self.deliver(link, id, frame).await
    }

    async fn deliver(&mut self, link: &mut Link, id: Uuid, frame: Client) -> Result<bool> {
        if let Client::ResponseAck {
            approval_id,
            allowed: false,
            ..
        } = &frame
        {
            let now = Instant::now();
            while self.delayed.front().is_some_and(|(at, _)| *at <= now) {
                self.delayed.pop_front();
            }
            if self.delayed.iter().any(|(_, id)| id == approval_id) {
                return Ok(false);
            }
        }
        // Preserve an ongoing scan even if a poll's immediate receipt
        // or a tool prerequisite fails. Before the first scan, start
        // immediately after the failed run.
        let reply = self.request(link, &frame).await.inspect_err(|_| {
            self.failed_delivery = Some(id);
            self.replay_after.get_or_insert(id);
        })?;
        if self.failed_delivery == Some(id) {
            self.failed_delivery = None;
        }
        match (&frame, reply) {
            (Client::StartAck { command_id, .. }, Server::Launch { run_id, launch }) => {
                if self.canceling.contains(&run_id) && launch {
                    return Err(Error::JournalConflict);
                }
                if let Some(claim) =
                    journal::launch(&self.store, run_id, *command_id, launch).await?
                {
                    if self.owners.contains_key(&run_id) {
                        return Err(Error::JournalConflict);
                    }
                    let owner = runner::spawn(
                        self.store.clone(),
                        claim,
                        self.config.clone(),
                        self.calls.clone(),
                    );
                    self.owners.insert(run_id, owner);
                }
            }
            (
                Client::Event { seq, .. },
                Server::EventAck {
                    run_id,
                    cursor,
                    turn_continues,
                },
            ) => {
                if cursor != *seq {
                    return Err(Error::JournalConflict);
                }
                let live = self
                    .owners
                    .get(&run_id)
                    .is_some_and(runner::Handle::can_continue);
                self.acknowledge(run_id, cursor, turn_continues, live)
                    .await?;
            }
            (
                Client::ResponseAck {
                    approval_id,
                    allowed: false,
                    ..
                },
                Server::Error {
                    code: ErrorCode::InvalidInput,
                },
            ) => {
                // Local expiry may have beaten the server clock. Delay only
                // this denial. StopAck remains ahead of it in pending().
                if self.delayed.len() == journal::MAX_ACTIVE as usize {
                    self.delayed.pop_front();
                }
                self.delayed
                    .push_back((Instant::now() + Duration::from_millis(500), *approval_id));
                return Ok(false);
            }
            (_, Server::Ack {}) => journal::confirmed(&self.store, &frame).await?,
            _ => return Err(Error::LinkProtocol),
        }
        Ok(true)
    }

    pub(super) async fn enqueue(&mut self, call: ToolCall) -> Result<()> {
        if !call.reply.is_closed() {
            // A fixed watermark includes the durable turn start and any
            // approval preceding this call. Later progress cannot starve it.
            let state = journal::state(&self.store, call.run_id)
                .await?
                .ok_or(Error::JournalConflict)?;
            self.waiting.push_back(Waiting {
                call,
                through: state.through,
                ready: Instant::now(),
            });
        }
        Ok(())
    }

    pub(super) async fn tool(&mut self, link: &mut Link) -> Result<()> {
        self.waiting.retain(|w| !w.call.reply.is_closed());
        // A new waiter may have arrived while the only existing call was
        // in flight. Give a peer a real dispatch attempt before retrying,
        // including all its prerequisites, even if the old queue had length one.
        let now = Instant::now();
        let Some((index, _)) = self
            .waiting
            .iter()
            .enumerate()
            .filter(|(_, w)| !self.canceling.contains(&w.call.run_id) && w.ready <= now)
            .min_by_key(|(_, w)| Some(w.call.request_id) == self.failed_call)
        else {
            return Ok(());
        };
        // Retain the original waiter and move past it even when this
        // dispatch loses its reply and the connection must be replaced.
        self.waiting.rotate_left(index + 1);
        let last = self.waiting.len() - 1;
        let waiting = &self.waiting[last];
        let id = waiting.call.run_id;
        if let Some(frame) = journal::pending(&self.store, id).await?
            && !matches!(frame, Client::Event { seq, .. } if seq > waiting.through)
        {
            if self.failed_delivery == Some(id) || !self.deliver(link, id, frame).await? {
                self.waiting[last].ready = Instant::now() + Duration::from_millis(50);
            }
            return Ok(());
        }
        let result = match journal::tool_secret(&self.store, id).await {
            Err(Error::JournalConflict) => Err(ErrorCode::Unauthorized),
            Err(error) => return Err(error),
            Ok(secret) => {
                let call = &waiting.call;
                if call.reply.is_closed() {
                    self.waiting.pop_back();
                    return Ok(());
                }
                let frame = Client::Tool {
                    run_id: id,
                    secret,
                    request_id: call.request_id,
                    payload: call.payload.clone(),
                };
                // Leave the call in place on transport loss. Only this live
                // waiter may retry it, with its original request ID.
                self.failed_call = Some(call.request_id);
                let reply = self.request(link, &frame).await?;
                self.failed_call = None;
                match reply {
                    Server::ToolReply { json } => Ok(json),
                    Server::Error { code } => Err(code),
                    _ => return Err(Error::LinkProtocol),
                }
            }
        };
        if let Some(done) = self.waiting.pop_back() {
            let _ = done.call.reply.send(result);
        }
        Ok(())
    }
}
