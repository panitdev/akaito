# Local run owner

Keep the [store lock and journal](journal.md) for the daemon's lifetime.
The link performs startup recovery, polls for jobs, transmits durable
receipts and events, and applies acknowledgements. The runner owns Git
preparation, one [adapter](runtime.md) and its [local relay](mcp.md).
An ordinary transport disconnect leaves the owner running.

## Driver contract

1. Load the [local runtime configuration](driver.md) once at startup. For
   each fresh `Some(launch)` from `journal::launch`, retain one handle by
   run ID. Call `runner::spawn(store.clone(), launch, config.clone(), calls.clone())`
   with a bounded `mpsc::Sender<mcp::ToolCall>`. A repeated grant yields
   no launch. Never reconstruct a launch from saved commands.
2. Include a run in the poll's steering list only while
   `handle.can_steer()` is true. Send matching Input and Respond jobs
   through `handle.try_job(job)`. A true result means queued. A false
   result means invalid, mismatched, full or closed. Leave the server
   job available for replay until the corresponding receipt from
   `journal::pending` is confirmed. Leave a declined steer unacknowledged.
3. For Stop, fence native grants with `handle.fence_approvals()` before
   committing `journal::stop`, then immediately call `handle.stop()`.
   On revoked authority call `handle.revoke()` for every live run.
   These signals bypass the queue. A command receipt alone leaves Stop
   pending. Use terminal evidence to confirm the result.
4. For both EventAck and sync, call
   `journal::acknowledge(&store, id, cursor, turn_continues, live)` where
   `live` is `handle.can_continue()` or false without a handle. The
   runner publishes readiness before committing a successful finish.
   On a canceling sync page, sample readiness before revocation. Only
   the matching successful finish can use that proof to cancel a
   continuation. A lost owner still leaves native ownership unknown.
   Only `Ack::Continue` calls `handle.continued(cursor)`. Do so before
   dispatching the next prompt. The runner matches that exact finish
   sequence and checks the durable decision. One cursor grants one
   prompt. A repeat cursor returning `Ack::Stored` grants nothing.
5. On `Ack::Closed`, call `handle.close()` and await `handle.join()`.
   Reap earlier exits with `is_finished()` and `join()`, including after
   failed setup, cancellation or disconnection. A later Closed needs
   no handle. Surface join errors. A storage error can leave a reserved
   run for startup recovery. Keep the lock until all tasks have joined.
   Dropping a live handle aborts its task and has crash semantics.

## Ordering and failure

The runner accepts `fake::Config` for the in-process fake alone. With
`runtime::Config`, a [Codex](codex.md) job can also use a locally configured
executable. Disabled or unsupported jobs fail with `runtime_unavailable`
before Git runs. Git verifies the local registration and reservation
before adapter startup. A Stop during checkout creation lets Git reach a
safe boundary so a later manual Continue can verify the retained checkout.
No session starts when preparation fails or the run is already stopping.

A pinned base and a claim to run `git worktree add` are separate durable
steps. On explicit Continue, an unclaimed pin can use the original base
after verifying the registration. The worktree and its Git metadata
must be absent. Its private receipt must be absent or empty. Once
claimed, require the original creation proof. Never repeat the add,
even if no files remain. Treat pins from older versions as claimed.

A successful turn keeps its adapter for a possible continuation. Each
submitted turn must start once before it can succeed. A lost producer,
invalid turn order or ambiguous native submission without proof of
termination reports unknown. There is no automatic retry. Only a definite
`CannotResume` permits a fresh open after a rejected local resume reference.
Fresh opens after prior use report history loss.

Forward the [frozen home notices](protocol.md#jobs) with the human or agent
prompt only after the journal grants its delivery claim. The same
message ID and body survive a declined steer. Reject notices on worker
jobs or steers before queueing. Duplicate jobs cannot grant a second
prompt. After acceptance, one durable input receipt precedes replay of
the new turn's events.

Stop interrupts before attempting any outstanding denials. An unanswered
request is denied at its local deadline even offline. The task serializes
final authorization and native submission. It records the runtime's actual
answer, including a downgrade or a reply arriving after Stop. A rejected
late response never becomes a receipt. Unsolicited native withdrawals
close only the corresponding request through a journaled event.

The owner forwards tool calls only after a durable turn start and any
preceding input or approval receipt. Before network dispatch, deliver
pending receipts in order, skip closed reply channels and recheck
`journal::tool_secret`. Only the driver handles run credentials. Stop,
revocation and final shutdown close the relay and all pending waiters.

## Bounds

- Eight validated jobs per run. One watch value holds the latest
  continuation cursor and shutdown signals. Stop and deadlines take
  priority over fair selection among progress, jobs and tool calls.
- Four local tool waiters per run. A full driver queue returns `busy`.
- The adapter's 16 event slots plus 16 held events while awaiting a
  native operation, and one event being journaled. Held events cannot
  pass an uncommitted receipt. At capacity, backpressure reaches the
  producer. The runner allows 40 seconds for each Codex open, including
  MCP discovery and cleanup. Fake opens, initialization and active calls
  including interrupt submission have a five-second limit. A timeout
  cannot prove cancellation. Stop waits for a terminal event. On revoked
  authority, after interrupt and pending denials, the runner waits up to
  five more seconds for Codex evidence before reporting unknown.
- On `JournalFull`, retry the same event at most 50 ms between attempts
  while servicing Stop and local deadlines. Check buffered approvals
  behind the blocked event. If all 16 held slots fill and unread events
  could hide a deadline, give the journal one retry. If those events
  remain hidden, an approval expires before it can be recorded, or
  revocation prevents delivery, interrupt and close the adapter. Use the
  reserved terminal slot to report lost progress without fabricating a
  response receipt. Only the joined in-process producer proves
  termination on this path. Codex retains its reservation as unknown.
