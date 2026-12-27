use std::collections::HashSet;

use akaito_protocol::{
    Client, LocalCursor, Outcome, PAGE_SIZE, RemoteCursor, RunStatus, RuntimeEvent, Server,
};
use uuid::Uuid;

use super::Driver;
use crate::{
    Error, Result,
    journal::{self, Ack, Phase},
    link::Link,
    runtime::runner::Handle,
};

impl Driver {
    pub(super) async fn sync(&mut self, link: &mut Link) -> Result<()> {
        let mut local = journal::page(&self.store, None).await?;
        let mut after = None;
        let mut server_done = false;
        loop {
            self.reap().await?;
            let frame = Client::Sync { local, after };
            let Server::Synced { runs, next } = self.request(link, &frame).await? else {
                return Err(Error::LinkProtocol);
            };
            let Client::Sync { local: sent, .. } = frame else {
                unreachable!()
            };
            check_page(&sent, &runs, after, next, server_done)?;
            // Fence all affected live owners before awaiting any journal
            // or Lost replies. The actual Stop can be several polls away.
            let mut waiting = HashSet::new();
            for remote in &runs {
                if remote.status == RunStatus::Canceling
                    && let Some(owner) = self.owners.get(&remote.run_id)
                {
                    // Revocation clears readiness. Preserve proof of an idle
                    // owner only for this page's lost continuation ack.
                    if remote.turn_continues && owner.can_continue() {
                        waiting.insert(remote.run_id);
                    }
                    self.canceling.insert(remote.run_id);
                    owner.revoke();
                }
            }
            let mut lost = Vec::new();
            for remote in runs {
                let was_waiting = waiting.contains(&remote.run_id);
                // Extra local batches must use after=None, but the active
                // page repeated in reply must not restart remote pagination.
                if (!server_done || sent.iter().any(|item| item.run_id == remote.run_id))
                    && let Some(id) = self.reconcile(remote, was_waiting).await?
                {
                    lost.push(id);
                }
            }
            // Persist every local cancellation on this page before a
            // lost reply can disconnect us from the server.
            for run_id in lost {
                self.request(link, &Client::Lost { run_id }).await?;
            }
            if !server_done {
                after = next;
                server_done = after.is_none();
            }
            local = if sent.len() == PAGE_SIZE {
                journal::page(&self.store, sent.last().map(|item| item.run_id)).await?
            } else {
                Vec::new()
            };
            if server_done && local.is_empty() {
                return Ok(());
            }
        }
    }

    async fn reconcile(&mut self, remote: RemoteCursor, was_waiting: bool) -> Result<Option<Uuid>> {
        use RunStatus::*;
        let id = remote.run_id;
        let Some(state) = journal::state(&self.store, id).await? else {
            match remote.status {
                Running | WaitingApproval | Canceling => {
                    // Only the server can distinguish a lost launch from
                    // an unlaunched cancellation, even at cursor zero.
                    return Ok(Some(id));
                }
                Queued | Starting if remote.cursor == 0 => {}
                Unknown => {}
                _ => return Err(Error::JournalConflict),
            }
            return Ok(None);
        };
        if remote.status == Canceling && matches!(state.phase, Phase::Journaled | Phase::Finishing)
        {
            // Persist loss of authority without inventing a Stop command.
            // Only a launched owner can have a claimable native denial.
            self.canceling.insert(id);
            journal::due_denial(&self.store, id, true).await?;
        }
        if self.canceling.contains(&id)
            && matches!(remote.status, Starting | Running | WaitingApproval)
        {
            return Err(Error::JournalConflict);
        }
        let consistent = match state.phase {
            Phase::Journaled => {
                remote.status == Canceling
                    || (!state.stopping && matches!(remote.status, Starting | Running))
            }
            Phase::Terminal => matches!(remote.status, Succeeded | Failed | Canceled | Interrupted),
            Phase::Unknown => remote.status == Unknown,
            Phase::Finishing if remote.cursor == state.through && !remote.turn_continues => {
                // Check the terminal outcome BEFORE acknowledge releases
                // the reservation and prunes its only local evidence.
                let payload: String = sqlx::query_scalar(
                    "SELECT payload FROM run_event
                     WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id=? AND seq=?",
                )
                .bind(id.to_string())
                .bind(remote.cursor)
                .fetch_one(self.store.pool())
                .await?;
                let event: RuntimeEvent = serde_json::from_str(&payload)?;
                event.validate().map_err(|_| Error::InvalidData)?;
                let expected = match event {
                    RuntimeEvent::TurnFinished { outcome, .. } => match outcome {
                        Outcome::Succeeded => Succeeded,
                        Outcome::Failed => Failed,
                        Outcome::Canceled => Canceled,
                        Outcome::Interrupted => Interrupted,
                        Outcome::Unknown => Unknown,
                    },
                    RuntimeEvent::RuntimeDisconnected {
                        proven_stopped: true,
                        ..
                    } => Interrupted,
                    RuntimeEvent::RuntimeDisconnected {
                        proven_stopped: false,
                        ..
                    } => Unknown,
                    _ => return Err(Error::JournalConflict),
                };
                remote.status == expected
            }
            Phase::Launched | Phase::Finishing => match remote.status {
                Canceling => true,
                Running | WaitingApproval => {
                    // Only requests already within the server cursor count.
                    // A locally answered but unconfirmed request can mean
                    // either status if the ResponseAck reply was lost.
                    // A Stop tombstone or a denied Start never launched.
                    // Local shutdown alone can set stopping without a
                    // server Stop, so check the actual durable commands.
                    let (authorized, unanswered): (bool, Option<bool>) = sqlx::query_as(
                        "SELECT EXISTS (SELECT 1 FROM command
                             WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id=?1
                               AND kind='start' AND launch=1)
                           AND NOT EXISTS (SELECT 1 FROM command
                             WHERE workspace_id=(SELECT workspace_id FROM machine) AND run_id=?1
                               AND kind='stop'),
                           max(a.responded=0) FROM approval a
                         LEFT JOIN command c USING (workspace_id,run_id,id)
                         WHERE a.workspace_id=(SELECT workspace_id FROM machine)
                           AND a.run_id=?1 AND coalesce(c.acked,0)=0
                           AND (a.withdrawn_seq IS NULL OR a.withdrawn_seq>?2)
                           AND a.id NOT IN (
                             SELECT coalesce(json_extract(payload,'$.approval_id'),'')
                             FROM run_event WHERE workspace_id=(SELECT workspace_id FROM machine)
                               AND run_id=?1 AND seq>?2
                               AND json_extract(payload,'$.type')='request_pending')",
                    )
                    .bind(id.to_string())
                    .bind(remote.cursor)
                    .fetch_one(self.store.pool())
                    .await?;
                    authorized
                        && match remote.status {
                            Running => unanswered != Some(true),
                            _ => unanswered.is_some() && !remote.turn_continues,
                        }
                }
                _ => false,
            },
        };
        if !consistent {
            return Err(Error::JournalConflict);
        }
        let live = was_waiting || self.owners.get(&id).is_some_and(Handle::can_continue);
        self.acknowledge(id, remote.cursor, remote.turn_continues, live)
            .await?;
        Ok(None)
    }

    pub(super) async fn acknowledge(
        &mut self,
        id: Uuid,
        cursor: i64,
        continues: bool,
        live: bool,
    ) -> Result<()> {
        match journal::acknowledge(&self.store, id, cursor, continues, live).await? {
            Ack::Missing => return Err(Error::JournalConflict),
            Ack::Stored => {}
            Ack::Continue => {
                self.owners
                    .get(&id)
                    .ok_or(Error::JournalConflict)?
                    .continued(cursor);
            }
            Ack::Closed => {
                self.canceling.remove(&id);
                if let Some(owner) = self.owners.remove(&id) {
                    owner.close();
                    owner.join().await?;
                }
            }
        }
        Ok(())
    }
}

fn check_page(
    sent: &[LocalCursor],
    runs: &[RemoteCursor],
    after: Option<Uuid>,
    next: Option<Uuid>,
    server_done: bool,
) -> Result<()> {
    if sent.iter().any(|item| {
        !runs
            .iter()
            .any(|r| item.run_id == r.run_id && (item.acked..=item.through).contains(&r.cursor))
    }) {
        return Err(Error::JournalConflict);
    }
    if server_done {
        return Ok(());
    }
    // The codec enforces distinct IDs. Every unsolicited cursor must
    // belong to this active page and the exclusive boundary must advance.
    let active = |status| {
        matches!(
            status,
            RunStatus::Queued
                | RunStatus::Starting
                | RunStatus::Running
                | RunStatus::WaitingApproval
                | RunStatus::Canceling
                | RunStatus::Unknown
        )
    };
    if runs.len() > sent.len() + PAGE_SIZE
        || next.is_some_and(|end| {
            Some(end) <= after || !runs.iter().any(|r| r.run_id == end && active(r.status))
        })
        || runs.iter().any(|r| {
            !sent.iter().any(|item| r.run_id == item.run_id)
                && (!active(r.status)
                    || Some(r.run_id) <= after
                    || next.is_some_and(|end| r.run_id > end))
        })
    {
        return Err(Error::LinkProtocol);
    }
    Ok(())
}
