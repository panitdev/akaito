use std::{collections::VecDeque, time::Duration};

use akaito_protocol::RuntimeEvent;
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};

use super::{Control, NativeError, ending, mcp};
use crate::runtime::EVENT_CAPACITY;

pub(super) const LOST: NativeError = NativeError::Disconnected {
    proven_stopped: false,
};
pub(super) const OPERATION_TIMEOUT: Duration = Duration::from_secs(5);

/// A single reader, including while the adapter owns a mutable operation.
/// Until the receipt commits, no event drained here can reach the journal.
pub(super) struct Stream {
    receiver: mpsc::Receiver<RuntimeEvent>,
    held: VecDeque<RuntimeEvent>,
    relay: Option<mcp::Server>,
    control: watch::Receiver<Control>,
}

impl Stream {
    pub fn new(
        receiver: mpsc::Receiver<RuntimeEvent>,
        relay: mcp::Server,
        control: watch::Receiver<Control>,
    ) -> Self {
        Self {
            receiver,
            held: VecDeque::new(),
            relay: Some(relay),
            control,
        }
    }

    pub async fn close_relay(&mut self) {
        if let Some(relay) = self.relay.take() {
            relay.close().await;
        }
    }

    /// An approval can follow a blocked progress event. Look ahead only
    /// within the existing bounded queue, without committing out of order.
    /// Report the earliest visible deadline and whether there are events
    /// beyond the lookahead whose deadlines cannot be inspected.
    pub fn blocked_expiry(&mut self) -> (Option<i64>, bool) {
        while self.held.len() < EVENT_CAPACITY {
            let Ok(event) = self.receiver.try_recv() else {
                break;
            };
            self.held.push_back(event);
        }
        let expiry = self
            .held
            .iter()
            .filter_map(|event| match event {
                RuntimeEvent::RequestPending { expires_at, .. } => Some(*expires_at),
                _ => None,
            })
            .min();
        let unseen = self.held.len() == EVENT_CAPACITY && !self.receiver.is_empty();
        (expiry, unseen)
    }

    pub async fn next(&mut self) -> Option<RuntimeEvent> {
        match self.held.pop_front() {
            Some(event) => Some(event),
            None => self.receiver.recv().await,
        }
    }

    pub async fn during<T>(
        &mut self,
        operation: impl Future<Output = Result<T, NativeError>>,
    ) -> Result<T, NativeError> {
        self.during_for(OPERATION_TIMEOUT, operation).await
    }

    pub async fn during_for<T>(
        &mut self,
        limit: Duration,
        operation: impl Future<Output = Result<T, NativeError>>,
    ) -> Result<T, NativeError> {
        tokio::pin!(operation);
        let mut closed = false;
        let drain = async {
            loop {
                tokio::select! {
                    biased;
                    // In particular, submit an interrupt before cutting a pending tool call.
                    result = &mut operation => return result,
                    _ = ending(&mut self.control), if self.relay.is_some() => {
                        self.close_relay().await;
                    }
                    event = self.receiver.recv(), if !closed && self.held.len() < EVENT_CAPACITY => {
                        match event {
                            Some(event) => self.held.push_back(event),
                            None => closed = true,
                        }
                    }
                }
            }
        };
        // Backpressure both queues at capacity. A stuck operation has no
        // receipt. Never infer rejection, retry, or release its dependent events.
        timeout(limit, drain).await.unwrap_or(Err(LOST))
    }

    pub async fn shutdown(&mut self) {
        self.receiver.close();
        self.close_relay().await;
    }
}
