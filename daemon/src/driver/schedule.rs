use std::{collections::VecDeque, time::Duration};

use akaito_protocol::{Client, PAGE_SIZE};
use tokio::time::{Instant, sleep_until};

use super::{CALLS, Driver};
use crate::{Result, journal, link::Link};

const IDLE: Duration = Duration::from_millis(250);
const ACTIVE: Duration = Duration::from_millis(25);
const BATCH: usize = 4;

#[derive(sqlx::FromRow)]
struct Registration {
    rowid: i64,
    id: String,
    name: String,
    default_branch: Option<String>,
}

impl Driver {
    pub(super) async fn schedule(&mut self, link: &mut Link) -> Result<()> {
        let mut register_at = Instant::now();
        let mut poll_at = register_at;
        let mut replay_at = register_at;
        let mut registrations = VecDeque::new();
        let mut registered = 0_i64;
        let mut advanced = false;
        loop {
            self.reap().await?;

            // Registrations are immutable and append-only. Row order catches
            // new UUIDs even when they sort before the previous page.
            if registrations.is_empty() && Instant::now() >= register_at {
                registrations = sqlx::query_as::<_, Registration>(
                    "SELECT rowid,id,name,default_branch FROM repository
                     WHERE workspace_id=(SELECT workspace_id FROM machine) AND rowid>?
                     ORDER BY rowid LIMIT ?",
                )
                .bind(registered)
                .bind(PAGE_SIZE as i64)
                .fetch_all(self.store.pool())
                .await?
                .into();
                if registrations.len() < PAGE_SIZE {
                    register_at = Instant::now() + Duration::from_secs(1);
                }
            }
            if let Some(row) = registrations.pop_front() {
                let frame = Client::Register {
                    repository_id: row.id.parse()?,
                    name: row.name,
                    default_branch: row.default_branch,
                };
                self.request(link, &frame).await?;
                registered = row.rowid;
            }

            if Instant::now() >= poll_at {
                let busy = self.poll(link).await?;
                poll_at = Instant::now() + if busy { ACTIVE } else { IDLE };
                if busy {
                    replay_at = Instant::now();
                }
            }

            // One turn through the loop sends at most one registration, a
            // poll and its receipt, one tool or prerequisite, and four replay
            // frames. Never let a hot run monopolize an entire catch-up pass.
            if self.waiting.len() < CALLS
                && let Ok(call) = self.inbox.try_recv()
            {
                self.enqueue(call).await?;
            }
            // After a failed call let the journal go first once. The
            // waiter remains live and will wake the next pass immediately.
            if self.defer_tool {
                self.defer_tool = false;
            } else if let Err(error) = self.tool(link).await {
                self.defer_tool = true;
                return Err(error);
            }
            if Instant::now() >= replay_at {
                let mut page = journal::page(&self.store, self.replay_after).await?;
                if page.is_empty() && self.replay_after.take().is_some() {
                    page = journal::page(&self.store, None).await?;
                }
                for item in page.iter().take(BATCH) {
                    self.replay_after = Some(item.run_id);
                    advanced |= self.replay(link, item.run_id).await?;
                }
                if page.len() <= BATCH {
                    self.replay_after = None;
                    if !advanced {
                        replay_at =
                            Instant::now() + if self.owners.is_empty() { IDLE } else { ACTIVE };
                    }
                    advanced = false;
                }
            }

            if !registrations.is_empty() {
                continue;
            }
            let mut wake = register_at.min(poll_at).min(replay_at);
            if let Some(ready) = self
                .waiting
                .iter()
                .filter(|w| !self.canceling.contains(&w.call.run_id))
                .map(|w| w.ready)
                .min()
            {
                wake = wake.min(ready);
            }
            if wake > Instant::now() {
                tokio::select! {
                    _ = &mut self.cancel => return Ok(()),
                    Some(call) = self.inbox.recv(), if self.waiting.len() < CALLS => self.enqueue(call).await?,
                    _ = sleep_until(wake) => {}
                }
            }
        }
    }
}
