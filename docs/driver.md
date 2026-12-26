# Foreground daemon

Call `akaito_daemon::driver::run(store, config).await` with the private
store and a saved pairing. The driver never pairs or replaces a rejected
credential. A [fake configuration](fake.md) alone advertises only `fake`.
The [CLI](daemon.md#run-in-the-foreground) can opt in locally with
`runtime::Config::from(fake).with_codex(path)?`. Each login advertises
`fake` first and adds `codex` if the configured file is still executable.
The [runner](runner.md) records an unavailable runtime as a failed run.

## Ownership

The driver takes the exclusive store lock, calls [journal recovery](journal.md)
once and keeps the lock until every local owner has joined. Dropping the
caller requests shutdown. Keep the Tokio runtime running while the owners
drain. A process exit requires startup recovery.

One [outbound link](protocol.md) carries one request at a time. A transport
disconnect or timeout keeps owners running, including local approval expiry.
A server `busy` or `internal` reply may follow a commit. Reconnect and
reconcile before sending more work. The retry delay starts at 100–199 ms,
doubles up to a 2.5–5 s range and resets after a 30 s session.

On a rejected login, mismatched workspace or machine ID, revoked connection,
invalid reply or local journal conflict, stop dispatching requests. Signal
every owner before waiting for any of them. The caller receives a bilingual
error without the failed message or credentials. An unauthorized Start
receipt leaves its reservation in place. An unauthorized tool call fails
just that invocation.

## Reconciliation

1. Verify both Welcome IDs on every connection. Begin with Sync and no
   server cursor. Exchange up to 64 local cursors per request. Require a
   reply for every requested run. Follow each advancing server boundary
   until it returns null, sending empty local pages if necessary. For
   additional local pages, send a null boundary. Ignore repeated
   unsolicited entries and the new server boundary for pagination.
2. Check status against local evidence before advancing the journal.
   A confirmed terminal event must match the reported outcome. A
   waiting run needs an outstanding approval within its server cursor.
   If its response receipt is unconfirmed, either running or waiting
   may be correct. A Stop received before Start cannot be running.
   Local shutdown can also set the stopping flag, so check the actual
   launch and Stop records. A continuation requires the original
   quiescent owner and a new committed continuation decision.
3. Send Lost for each missing running, waiting-for-approval or canceling
   run before polling, including at cursor zero. The server checks whether
   it previously authorized launch. A journaled Start missing a launch
   reply retains its original command and secret. Only a fresh journal
   grant produces an owner.
4. On each Sync page, signal all live owners reported as canceling
   before processing other runs. Block queued and new tool calls,
   inputs and grants immediately. The runner interrupts and handles
   outstanding decisions. Retain evidence of any earlier acceptance.
   Only a real Stop command produces a Stop receipt.
5. Advertise repository IDs, names and default branches on each login.
   Read the append-only registration table in insertion order, up to 64
   rows at a time. Check for additions every second when caught up.
   Paths and native session references stay local.

## Scheduling and limits

- Poll every 250 ms when idle and after 25 ms when work was offered.
  Ordinary requests maintain presence. A scheduling pass sends at most
  one registration, a poll with one immediate journal delivery, one tool
  or prerequisite and one journal frame apiece for up to four runs.
  Resume the journal scan after the last attempted ID, including across
  reconnects. Repeated offers for a failed delivery wait for that scan.
  The server and local Sync scans always restart independently on login.
  An empty replay pass waits 25 ms with live owners or 250 ms otherwise.
  Slow replies delay the next pass. Each exchange has a 15 second limit.
- Admission follows the journal's 64 Start and 128 reservation limits.
  Leave a full queue unacknowledged. Stop commits before signaling its
  owner, bypassing the job queue. Native acceptance produces durable
  receipts. Replay includes terminal runs with missing receipts.
- A denial arriving before server expiry stays ahead of dependent events.
  Delay that receipt by 500 ms after `invalid_input`. Keep the latest 128
  such delays. Eviction can only allow an earlier retry. Other runs and
  Stop remain eligible.
- The [tool relay](mcp.md) has a 16-call driver inbox and up to 16
  additional calls awaiting dispatch. A full inbox returns `busy`.
  Each call waits for earlier receipts and the event sequence already
  journaled when dequeued. New unrelated progress cannot push that
  boundary forward. Check the reply channel and resolve the run secret
  at dispatch. Rotate a failed call behind its peers and let the journal
  make progress on reconnect. A peer that became ready during the failed
  exchange gets a dispatch attempt before that retry, including its earlier
  receipts. Retry with the same request ID and exact payload only while
  the original waiter remains live, at most 30 seconds.
  A canceled waiter cannot undo an already committed tool effect.
