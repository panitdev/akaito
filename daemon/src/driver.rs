//! One foreground owner of the journal, run tasks and outbound connection.
//! See docs/driver.md for ordering, reconciliation and failure behavior.

mod delivery;
mod schedule;
mod sync;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Duration,
};

use akaito_protocol::{Client, ErrorCode, Server};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep},
};
use uuid::Uuid;

use crate::{
    Error, Pairing, Result, Store, journal,
    link::Link,
    runtime::{Config, mcp::ToolCall, runner},
};

const CALLS: usize = 16;

/// Run until authority is lost or an unrecoverable error occurs. Dropping
/// the caller requests shutdown. The owner keeps the lock through all joins.
pub async fn run(store: Store, config: impl Into<Config>) -> Result<()> {
    let config = config.into();
    let (guard, cancel) = oneshot::channel();
    let task = tokio::spawn(async move {
        let lock = store.try_lock()?;
        let pairing = store.pairing().await?.ok_or(Error::NotPaired)?;
        journal::recover(&store).await?;
        let (calls, inbox) = mpsc::channel(CALLS);
        let mut driver = Driver {
            store,
            config,
            owners: HashMap::new(),
            canceling: HashSet::new(),
            replay_after: None,
            failed_delivery: None,
            failed_call: None,
            defer_tool: false,
            delayed: VecDeque::new(),
            calls,
            inbox,
            waiting: VecDeque::new(),
            cancel,
        };
        let result = driver.serve(pairing).await;
        // Signal everyone first. One delayed interrupt must never hold
        // another run's authority open. Don't dispatch any more credentials.
        driver.inbox.close();
        for owner in driver.owners.values() {
            owner.revoke();
        }
        let mut joined = Ok(());
        for owner in driver.owners.into_values() {
            joined = joined.and(owner.join().await);
        }
        // A concurrent fork can briefly inherit the descriptor until
        // exec. Release our lock explicitly before reporting completion.
        lock.unlock()?;
        joined.and(result)
    });
    let result = task.await.map_err(|_| Error::Io)?;
    drop(guard);
    result
}

struct Waiting {
    call: ToolCall,
    through: i64,
    ready: Instant,
}

struct Driver {
    store: Store,
    config: Config,
    owners: HashMap<Uuid, runner::Handle>,
    canceling: HashSet<Uuid>,
    replay_after: Option<Uuid>,
    failed_delivery: Option<Uuid>,
    failed_call: Option<Uuid>,
    defer_tool: bool,
    delayed: VecDeque<(Instant, Uuid)>,
    calls: mpsc::Sender<ToolCall>,
    inbox: mpsc::Receiver<ToolCall>,
    waiting: VecDeque<Waiting>,
    cancel: oneshot::Receiver<()>,
}

impl Driver {
    async fn reap(&mut self) -> Result<()> {
        while let Some(id) = self
            .owners
            .iter()
            .find_map(|(id, owner)| owner.is_finished().then_some(*id))
        {
            if let Some(owner) = self.owners.remove(&id) {
                owner.join().await?;
            }
        }
        Ok(())
    }

    async fn serve(&mut self, pairing: Pairing) -> Result<()> {
        let mut backoff = 200;
        loop {
            self.reap().await?;
            let since = Instant::now();
            match self.session(&pairing).await {
                Err(Error::LinkClosed | Error::LinkTimeout) => {}
                other => return other,
            }
            if since.elapsed() >= Duration::from_secs(30) {
                backoff = 200;
            }
            // Repeatedly accepting a Login and then disconnecting still
            // backs off. Spread simultaneous reconnects across the interval.
            let delay = backoff / 2 + getrandom::u64().map_err(|_| Error::Io)? % (backoff / 2);
            tokio::select! {
                _ = &mut self.cancel => return Ok(()),
                _ = sleep(Duration::from_millis(delay)) => {}
            }
            backoff = (backoff * 2).min(5000);
        }
    }

    async fn session(&mut self, pairing: &Pairing) -> Result<()> {
        let mut link = tokio::select! {
            _ = &mut self.cancel => return Ok(()),
            link = Link::connect(&pairing.origin) => link?,
        };
        let login = Client::Login {
            token: pairing.token.clone(),
            runtimes: self.config.advertised(),
        };
        let Server::Welcome {
            workspace_id,
            daemon_id,
        } = self.request(&mut link, &login).await?
        else {
            return Err(Error::LinkProtocol);
        };
        if workspace_id != pairing.workspace_id || daemon_id != pairing.daemon_id {
            return Err(Error::PairingMismatch);
        }
        self.sync(&mut link).await?;
        self.schedule(&mut link).await
    }

    /// Link checks the frame and reply variant, including the echoed run ID.
    /// Busy and Internal can follow a durable effect. Abandon this connection
    /// and reconcile instead of inferring that the request did nothing.
    async fn request(&mut self, link: &mut Link, frame: &Client) -> Result<Server> {
        let reply = tokio::select! {
            biased;
            _ = &mut self.cancel => return Err(Error::Io),
            reply = link.request(frame) => reply?,
        };
        let Server::Error { code } = reply else {
            return Ok(reply);
        };
        match code {
            ErrorCode::Busy | ErrorCode::Internal => Err(Error::LinkClosed),
            ErrorCode::Revoked => Err(Error::Revoked),
            _ if matches!(frame, Client::Tool { .. }) => Ok(reply),
            ErrorCode::Unauthorized if matches!(frame, Client::Login { .. }) => {
                Err(Error::CredentialRejected)
            }
            ErrorCode::Unauthorized if matches!(frame, Client::StartAck { .. }) => {
                Err(Error::JournalConflict)
            }
            ErrorCode::Unauthorized => Err(Error::Revoked),
            ErrorCode::InvalidInput
                if matches!(frame, Client::ResponseAck { allowed: false, .. }) =>
            {
                Ok(reply)
            }
            ErrorCode::NotFound | ErrorCode::IdempotencyConflict => Err(Error::JournalConflict),
            _ => Err(Error::LinkProtocol),
        }
    }
}
