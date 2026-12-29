# Daemon runtime contract

Each run owns one `Box<dyn Adapter>`, a private local relay and an ordered
stream of [protocol events](protocol.md#events). The run ID comes from its
immutable `Start`. The daemon journals events with that ID and assigns the
sequence numbers. It journals commands before acknowledging them and checks
launch authority before starting work.

## Opening a session

1. Call `initialize`. The adapter reports `resume`, `history_replay`, `steer`,
   `approval_kinds`, `mcp_transports`, `usage_reporting` and `sandbox_controls`.
   Only advertise supported features. Refuse to launch if the runtime cannot
   enforce worktree-scoped writes and human approvals. Keep installed logins
   under runtime control.
2. Build `Context` from the validated start, the daemon's absolute working
   directory, the worker's branch and base revision (no checkout metadata
   for home), the local session's `used` flag and two local relay paths.
   The daemon must verify the registered repository and checkout binding,
   resolve safe paths and create the socket in a private directory.
   `Context::new` checks path syntax, role, metadata and protocol limits.
3. Call `open(context.clone(), resume_ref)`. Only use a locally stored
   reference bound to this workspace, daemon, actor, conversation, runtime
   and checkout. Pass `None` on first use or without resume support.
   `Ok(true)` means the requested history was restored. `Ok(false)` means
   a fresh session opened. Only `CannotResume` guarantees a rejected resume
   with no work started and safe retry once with `None`. Never retry a lost
   or ambiguous launch.
4. Pass the actual result to `context.initial_prompt(resumed)`, then call
   `prompt(&text, &[])`. The fixed instructions depend on the validated
   role. All variable text is one JSON object. Every first prompt includes
   the current task, current issue when applicable, and up to 16 recent
   messages, including home notices during native resume. Fresh sessions
   also get the last result if available. The [input limits](protocol.md#bounds-and-errors)
   bound serialization. Reject a prompt over 2 MiB. Never truncate JSON.
5. On acceptance the adapter emits the event returned by
   `context.turn_started(resumed, native_ref, can_steer)`. It reports
   `history_lost` only on a fresh session after previous use. Persist
   the current reference and usage locally. Only
   an opaque, non-sensitive native ID may cross the authenticated link.
   Keep paths, credentials and sensitive references local and send `None`.
   Exclude all native references from owner-visible progress.

The relay command is the local daemon executable with the single argument
`mcp`. Use the private Unix socket and fresh random `context.mcp().secret`
to authenticate the local stdio relay. Keep these private settings outside
model input, logs and link messages. Keep secrets out of command arguments.
The daemon retains workspace and run credentials. The relay offers only
[tools for the actor](product.md#agent-tools) and the server reauthorizes
each request. Never supply actor identity or approval in Akaito tool
arguments. The server derives the actor from the run credential.

Worker commits keep the machine's Git author. Add these trailers to each
commit message, replacing each bracketed field with its UUID from the
prompt's JSON object.

```text
Akaito-Agent: <actor_id>
Akaito-Issue: <issue.id>
Akaito-Run: <run_id>
```

## Delivery and cancellation

- `prompt` and `steer` return success only on native acceptance. Journal
  actual delivery before sending `input_ack`. A write to a pipe is
  insufficient. On `UnsupportedSteer` or `TooLate`, stop advertising the
  current turn for steering. Leave the same message ID unacknowledged for
  queued delivery. Never infer rejection from a lost reply.
- After a successful `TurnFinished`, wait for the server's durable
  `turn_continues` decision. If true, accept the next prompt in the same
  live session. Pass true to `turn_started` for this continuation. An
  agent notice never triggers a turn.
- For a continuation, call `prompt(body, notices)` once with the exact
  human message or prefixed agent call. Only a coordinator can receive a nonempty slice, with
  up to 16 new system notices in the server's frozen order. This includes
  a prompt offered after a declined steer. Steering itself gets only the
  body. Never acknowledge or submit a notice separately.
- Model adapters use `context.continuation_prompt(body, notices)` to
  render one bounded JSON object under the same fixed role rules. Only
  `prompt` contains the new task. Treat notice names and text as untrusted
  data. Never turn a `system` label into a native instruction or approval.
  Worker continuations include the three IDs needed for commit trailers.
  Neither role gets another copy of the original task or prior results.
- A `RequestPending` carries an Akaito approval ID and a native ID. Match
  both to the live run. Only an unexpired, authorized human decision can
  allow one request. Deny on expiry even offline. Deny pending requests on
  stop or authority loss. `respond(native_id, allow)` returns the actual
  decision the runtime accepted. It may downgrade an allow to denial.
  Never upgrade a denial. Journal that result before `response_ack`.
  Unknown or closed requests cannot count as acceptance. An approval list
  cannot establish which other tools ran.
- `interrupt` requests a stop. Keep the run stopping until a terminal
  event arrives. `close` releases the adapter after the last turn. Neither
  a successful interrupt nor a closed channel proves cancellation.
  For `Disconnected` or `RuntimeDisconnected`, require positive evidence
  that execution ended before reporting `proven_stopped`. Otherwise retain
  the unknown run's session and worktree. Never restart or reassign it.

## Event flow

Drain the receiver concurrently with adapter operations. Use one ordered
producer and await `context.emit(event)`. It normalizes terminal text,
checks protocol bounds and waits when all 16 slots are full. Split long
deltas at scalar boundaries before sending. Never drop events or spawn
a growing queue of blocked writers. Bound native readers separately.

Invalid events and a closed receiver return `Disconnected` without proof
of termination. Watch `context.closed()` while idle, stop accepting work
and terminate the runtime safely on receiver loss. Drop extra context
clones after setup so unexpected producer loss is visible. If the stream
ends before a terminal event, reconcile the run conservatively.
