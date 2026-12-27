# Local run journal

The foreground daemon holds `Store::try_lock()` until all run tasks stop.
Use one authenticated [link](protocol.md) and one serial owner per
[adapter](runtime.md). All journal functions take `&Store` first. Every
mutation checks the single local pairing under `BEGIN IMMEDIATE`. Call Git,
the adapter and the network only outside journal calls. Never log command
bodies, frame contents, secrets or native references.

## Startup and reconnect

1. After taking the lock and before creating any run tasks, call `recover`
   once. A launched in-process fake died with its owner, so queue
   `interrupted`. For an external process without proof of termination,
   queue `unknown`. Keep the original command for a launch that never
   received confirmation. Leave a queued terminal event intact for replay.
   Keep run tasks alive across ordinary reconnects.
2. Verify the workspace and daemon IDs on login. Start with `page(None)`.
   Pass the last returned local run ID to the next call. Each page holds
   up to 64 ordered active or unacknowledged runs. Follow the independent
   server cursor as described in [recovery](protocol.md#recovery-and-acknowledgements).
3. Apply each remote cursor with
   `acknowledge(run_id, cursor, turn_continues, live)`. Set `live` only for
   the same surviving, quiescent adapter ready to accept a continuation.
   On `Ack::Missing`, report `Lost` before polling for any remote
   `running`, `waiting_approval` or `canceling` run. A cursor outside
   `acked..=through` or a changed decision at the same cursor conflicts
   with local evidence. Stop delivery for that link and preserve the data.
4. Drain `pending(run_id)` one frame and reply at a time, including
   unconfirmed Start acknowledgements for runs the server already shows
   as running. Continue serving other runs and polling between batches.
   A read changes no durable state. A timeout leaves the frame for replay.

## Commands

- Poll with `can_start()` and only the IDs of live runs currently accepting
  steering. On Start, call `start(&start)`. This validates the command,
  reserves a registered checkout and binds the session. A worker uses
  `issue.worktree_id`, a coordinator uses `session_id`. The transaction
  saves the immutable payload and a random 32-byte run secret. Identical
  retries use the same secret. A Stop received first permanently bars a
  late Start.
- For a matching Launch reply to StartAck call
  `launch(run_id, command_id, grant)`. Only `Some(Launch)` authorizes a
  new task. The grant and execution claim are durable before Git or
  adapter setup. Use the returned Start, prior `used` and `native_ref`.
  A denial queues cancellation when no terminal evidence exists.
- On Stop, fence native grants before calling `stop(run_id, command_id)`.
  A never-launched run can queue its sequenced cancellation right away.
  For a live run, interrupt, deny outstanding requests and wait for
  terminal evidence. If the task can prove it was waiting for a
  continuation prompt and never submitted it, append a canceled finish.
  StopAck confirms receipt only.
- A run task serializes each entire input or response operation through
  native acceptance and its durable result. Continue draining the bounded
  adapter channel concurrently. Hold outbound delivery of dependent events
  for that run until the operation resolves. Never dispatch a second
  prompt while the first is in flight. Never retry ambiguous acceptance.
- Call `input(&job)` before native delivery. Only `Input::Deliver` calls
  the adapter. On success call `delivered(run_id, message_id)` before
  processing another command for that run. A declined steer stays pending.
  Stop advertising steering and leave it unacknowledged. A continued turn
  can receive the same message ID and body as a prompt. Each confirmed
  continuation cursor grants one prompt. The durable `prompt_after`
  claim consumes that cursor before native submission. Until TurnStarted,
  `State::prompt_claimed` distinguishes a claimed prompt from an unused
  continuation. In-flight duplicates return `Input::Pending`. Another
  message cannot take the same cursor even after acceptance. Duplicate
  delivered inputs return `Input::Delivered`.
- Call `respond(&job)` for a server decision. Only `ResponseState::Send`
  yields a new claim. Also call `due_denial(run_id, authority_lost)` until
  empty on expiry or stop, even offline. Set `authority_lost` on revocation
  for every active run. This durably sets stopping even when an existing
  claim already owns the only request.
- For each mutable claim call `response.authorize(&store).await?` once,
  then immediately submit `response.native_id()` and the returned boolean
  to the adapter. Serialize this final check and submission with Stop,
  revocation and terminal events in the same run task. The SQL transaction
  ends before adapter I/O. A closed run rejects submission. Expiry, Stop
  and revocation downgrade an outstanding grant to denial. On native
  acceptance commit `responded(&response, actual_allowed)`. A denial can
  replace an allow. Preserve the accepted response across a later Stop or
  deadline, including when a reply arrives late. A replay after expiry
  returns the original result even if the server now offers a denial.
  An incomplete native operation cannot prove acceptance.
- For a local tool call, get `tool_secret(run_id)` at dispatch time. Keep
  it private to the outbound client. The server reauthorizes each call.

## Events and receipts

Call `append(run_id, event)` before sending. The journal normalizes terminal
text, validates fields and commits each sequence with its effects. A
TurnStarted checks the prepared checkout and saves session usage and the
current opaque reference. A RequestPending reserves the approval ID and
its native binding. RequestWithdrawn records the sequence that closes
that binding. Reconcile against the server cursor so a server behind
that sequence still sees the pending request until replay. A withdrawal
never creates a ResponseAck, even if a response had been claimed.
A terminal event moves the run to `finishing`, which still holds both
the session and the checkout.

`pending` prioritizes StopAck, StartAck and accepted InputAck. ResponseAck
waits for its matching RequestPending to be acknowledged. The next Event
always has sequence `acked + 1`. On a matching plain Ack, call
`confirmed(&sent)`. If an early local denial gets `invalid_input` before
server expiry, leave it unconfirmed. Retry with backoff while other runs
continue. Do not send dependent events ahead of that denial.

For EventAck use the same `acknowledge` call as sync. This commits the
cursor, continuation decision and phase together and prunes only confirmed
events. `Ack::Stored` grants no new work. Only a fresh `Ack::Continue`
permits waiting for a prompt on the same adapter. If a confirmed
continuation has lost its adapter, queue a separate interrupted or unknown
terminal event. A proven stopped continuation can be canceled. On
`Ack::Closed`, close any surviving adapter. Only `terminal` releases the
checkout. `unknown` retains ownership indefinitely.

## Bounds

Admit starts below 64 active reservations, including uncertain owners.
Allow up to 128 active reservations including pre-admission stops. Each
run holds up to 64 unanswered approvals and 512 unconfirmed events totaling
at most 2 MiB of encoded event payloads. Reserve the last slot and 192 KiB
for terminal evidence. Retain immutable commands and outcomes for replay.

On `JournalFull`, leave the rejected item unacknowledged. Pause admission
or apply backpressure to the producer and retry the same event after
space frees up. If the producer must stop, close its receiver, interrupt
safely and use the reserved slot for interrupted or unknown evidence
according to proof of termination. Never report success after losing
progress. A storage failure leaves ownership reserved until recovery.
