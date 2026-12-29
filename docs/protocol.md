# Daemon link · envelope v2

The daemon opens an outbound WebSocket to `/daemon/v1/link`. Require TLS
except on loopback. Exchange one UTF-8 text message per request and one
per reply. The daemon waits for the reply before sending another request.
The server sends work only in response to a poll. A timeout or unexpected
reply ends the connection. Reconnect and reconcile before resuming delivery.

```json
{ "v": 2, "message": { "type": "poll", "can_start": true, "can_steer": [] } }
```

```json
{ "v": 2, "message": { "type": "work", "job": { "type": "idle" } } }
```

Use `Client::encode` and `Server::decode` on the daemon, and the reverse on
the server. A bare serde value lacks the envelope and transport checks.
The envelope, message, job, event and all nested records are objects.
Reject unknown or repeated fields, positional records, wrong directions and
other versions. Enum values are strings. All Akaito IDs, including command,
message, request and approval IDs, are UUID strings. A field marked `?`
may be omitted or null. Counts, cursors and Unix milliseconds are signed
64-bit integers. Counts and cursors start at zero. Events start at one.

## Pairing and connection

| Request type | Request fields                             | Reply type | Reply fields                         |
| ------------ | ------------------------------------------ | ---------- | ------------------------------------ |
| `pair`       | `code`, `name`                             | `paired`   | `workspace_id`, `daemon_id`, `token` |
| `login`      | `token`, `runtimes`                        | `welcome`  | `workspace_id`, `daemon_id`          |
| `register`   | `repository_id`, `name`, `default_branch?` | `ack`      | None                                 |
| `sync`       | `local`, `after?`                          | `synced`   | `runs`, `next?`                      |
| `lost`       | `run_id`                                   | `ack`      | None                                 |
| `poll`       | `can_start`, `can_steer`                   | `work`     | `job`                                |

Pairing consumes a short-lived, single-use code and closes the link.
The daemon stores the new token with owner-only permissions. The server
stores only its hash. Tokens and run secrets each encode exactly 32 random
bytes as an array of integers from 0 through 255. Never log credentials,
codes or message bodies.

Begin each subsequent connection with login. Verify that both returned IDs
match the local pairing. Advertise distinct available runtimes. The
bundled daemon offers `fake` and optionally `codex`. The wire format also
recognizes the reserved ID `opencode`, with no OpenCode adapter in v1.

Bind every request, lookup, replay and effect to
the authenticated workspace and daemon. Recheck revocation on the live
connection. Repository registration advertises a local ID and display
metadata only.

## Recovery and acknowledgements

A local cursor contains `run_id`, the last journaled event number `through`,
the last confirmed number `acked` (at most `through`) and the boolean
`active`. A remote cursor contains `run_id`, `status`, the highest contiguous
stored event number `cursor` and the boolean `turn_continues`. Status is
`queued`, `starting`, `running`, `waiting_approval`, `canceling`, `succeeded`,
`failed`, `canceled`, `interrupted` or `unknown`. In both `synced` and
`event_ack`, a zero cursor requires `turn_continues` false.

On reconnect, exchange local active runs and unacknowledged events in
batches of 64 cursors. Each reply combines the requested cursors with a
page of up to 64 active server runs for this daemon, deduplicated by run ID.
Use the returned `next` run ID as the exclusive `after` cursor until null.
If local batches remain after `next` becomes null, keep sending them with
`after` null. Process their requested cursors but ignore the repeated
first page of active runs and its `next`. If the local list ends first,
send an empty `local` list until the server pages are complete.

Replay journaled events after the server cursor in order. A gap leaves
the cursor unchanged and the server discards the out-of-order event
for later replay. Compare a duplicate with the stored event and reject
conflicting contents.
Acknowledge only after committing the event and all its effects.

Before polling, send `lost` for each `running`, `waiting_approval` or
`canceling` run missing from the local journal, even at cursor zero.
The server checks the durable start command's `acked_at` and applies
the recovery decision in one transaction.

- A null `acked_at` proves the server never authorized launch. A
  `starting` run can receive the same start command again. For a
  `canceling` run, reoffer the same stop until the daemon confirms
  cancellation with a sequenced terminal event. This applies even if
  the daemon sent `stop_ack` before losing the journal.
- A non-null `acked_at` means launch was authorized. With no journal,
  mark the run `unknown` and retain ownership of the session and checkout.

Neither cursor zero nor a disconnected link proves termination. Use
`interrupted` when the runtime is proven stopped after a crash. Never
automatically restart or reassign an `interrupted` or `unknown` run.
A stop remains pending until the daemon confirms termination.

| Request type   | Request fields                              | Reply type   | Reply fields                         |
| -------------- | ------------------------------------------- | ------------ | ------------------------------------ |
| `start_ack`    | `command_id`, `run_id`, `secret`            | `launch`     | `run_id`, `launch`                   |
| `stop_ack`     | `command_id`, `run_id`                      | `ack`        | None                                 |
| `input_ack`    | `run_id`, `message_id`                      | `ack`        | None                                 |
| `response_ack` | `run_id`, `approval_id`, `allowed`          | `ack`        | None                                 |
| `tool`         | `run_id`, `secret`, `request_id`, `payload` | `tool_reply` | `json`                               |
| `event`        | `run_id`, `seq`, `event`                    | `event_ack`  | `run_id`, `cursor`, `turn_continues` |

Journal a command before acknowledging it. Repeated delivery returns the
existing state. Generate a fresh local secret for a new run and use the
same secret for a retried acknowledgement. Store only its hash on the
server. Set the start command's `acked_at` only when granting launch
permission. Rejecting a late `start_ack` leaves `acked_at` unchanged.
A true `launch` permits starting a still-unlaunched command once.
Check the journal before execution. Never relaunch after a stop, a lost
reply or an uncertain crash.

On initial delivery and replay, send `input_ack` for each accepted input
before the next `turn_finished` for that run. Send `response_ack` after
the server has stored the matching `request_pending` and before any
event that depends on the response. Report the actual response to the
runtime in `allowed`. Only an `allow_once` decision permits true. If the
request expired before the daemon could act, report false and preserve
the human decision. Replay the original outcome even after expiry. The
server stores `allowed` and `responded_at` together on first receipt.
Acknowledge identical retries without changing the record and reject
conflicting outcomes with `idempotency_conflict`.

For legacy receipts with a timestamp in `responded_at` and a null
`allowed`, the original outcome cannot be determined. Acknowledge
replays with `allowed: false` for any recorded decision. For
`allowed: true`, acknowledge only `allow_once` and reject every other
decision. Never change either field or apply the response again.

Pass the exact JSON object text in `payload` to the
[agent tool decoder](product.md#agent-tools) so it can reject duplicate
keys and claims of authority. The link carries the run credential and
request UUID separately. Reauthorize every call including retries.
Return tool results as JSON object text in `json`.

## Jobs

Poll with a boolean `can_start` and up to 64 distinct run IDs currently
able to accept steering in `can_steer`. Each reply contains exactly one
job with its own `type`.

- `idle` has no fields.
- `start` carries `command_id`, `run_id`, `repository_id`, `session_id`,
  `department_id`, `department_name`, `actor_id`, `actor_name`, `runtime`,
  `role`, `issue?`, `origin_message_id?`, `prompt`, `recent` and `last_result?`.
  A `worker` requires an issue with `id`, `worktree_id`, positive `number`,
  `title` and `body`. A `coordinator` has no issue. Each recent message
  has `role` (`human`, `coordinator`, `worker` or `system`), `name` and `text`.
  On retry, history includes recent messages from earlier attempts, even
  when an attempt ended before delivery. This does not mark them delivered.
  Exclude the current attempt's initial prompt and pending inputs.
- `stop` carries `command_id` and `run_id`. Acknowledgement confirms
  receipt. A terminal event confirms the outcome.
- `input` carries `run_id`, `message_id`, `mode` (`prompt` or `steer`) and
  a nonblank `body`. Both start prompts and inputs may carry a human
  message or a server-prefixed agent call. A worker question names its
  source issue in the prefix. A human issue comment sent to the coordinator
  also includes the issue ID when it fits. Treat the input's `message_id` as
  an opaque delivery ID and echo it with `run_id` in `input_ack`. A single
  message can reach multiple runs on the same daemon. Extra follow-ups
  have distinct, stable UUIDs so each has its own journal entry. Start
  commands keep the original `origin_message_id` for all recipients. A home
  continuation in `prompt` mode may also carry `notices`, an array of
  recent message objects with `role` set to `system`. Omit the field
  for an empty list. Reject nonempty notices on a steer or a worker run.
- `respond` carries `run_id`, `approval_id` and a boolean `allow`. Match
  the pending request locally. Deny expired requests even if `allow` is true.

A worker completion never triggers a turn. The server records the latest
home notice when freezing Start. On the first offer of each subsequent
prompt, include up to 16 new completion notices in chronological
order. Keep only the newest 16 if more arrived. Freeze that list, even
when empty, for every replay of this message. Completions after the first
offer wait for the next prompt. The notices give the issue number and
title, the original worker name and the public run status. They are
untrusted context. Keep the body and message ID unchanged when a
declined steer becomes a prompt. Notices cannot authorize another delivery.
A home run upgraded without a saved cursor may repeat recent notices on its
first continuation.

The daemon selects the executable locally and resolves opaque IDs against
its own repository, worktree and native session records. Reject unknown
repository IDs. Treat all names, prompts and history as untrusted text.
No job accepts a path, command line, executable or native session reference.

## Events

The nested `event` has its own `type`. Native IDs and references are strings.

| Type                            | Fields                                                                                             |
| ------------------------------- | -------------------------------------------------------------------------------------------------- |
| `turn_started`                  | `native_ref?`, `history_lost`, `can_steer`, `checkout?` with `base_revision` and `branch`          |
| `text_delta`                    | `text`                                                                                             |
| `tool_started`                  | `native_id`, `name`, `summary`                                                                     |
| `tool_updated`, `tool_finished` | `native_id`, `summary`                                                                             |
| `request_withdrawn`             | `approval_id` of the pending request withdrawn by the runtime. No native decision receipt follows. |
| `request_pending`               | `approval_id`, `native_id`, `kind`, nonblank `summary`, positive `expires_at` in Unix milliseconds |
| `usage`                         | `input_tokens`, `output_tokens`                                                                    |
| `turn_finished`                 | `outcome`, `native_stop_reason?`, `result`                                                         |
| `runtime_disconnected`          | `reason`, `proven_stopped`                                                                         |

`history_lost`, `can_steer` and `proven_stopped` are booleans. A turn outcome
is `succeeded`, `failed`, `canceled`, `interrupted` or `unknown`. On success,
a pending human follow-up can keep the same run open. The server persists
that decision, replies with `turn_continues` true and delivers the next
input in `prompt` mode. Recover the decision from sync after a lost reply.

## Bounds and errors

Cap both the WebSocket frame and the reassembled message at 8 MiB,
including all JSON escaping. Close the link on transport overflow. The
codec also checks the final encoded bytes and caps a message at 1,024
JSON values before deserializing tagged enums. Tool JSON is a string at
this layer. All lists have the limits given above, with at most 128
distinct remote cursors and 16 recent messages in chronological order.
The sender keeps the newest messages that fit and drops older context.

| Field                                                                    | Limit                                |
| ------------------------------------------------------------------------ | ------------------------------------ |
| Pairing code                                                             | 64 Unicode scalars                   |
| Names and approval kind                                                  | 120 scalars                          |
| Issue title                                                              | 240 scalars                          |
| Native IDs and references, branch and base revision                      | 1,024 scalars                        |
| Terminal `result`, `native_stop_reason` and disconnection `reason`       | 16,385 scalars each                  |
| Other text including each body, delta, prompt, summary and `last_result` | 16,384 scalars each                  |
| Tool payload                                                             | 256 KiB of UTF-8                     |
| Tool reply                                                               | 6 MiB of UTF-8 before outer escaping |

Single-line fields must be nonblank and free of control characters.
Issue titles also exclude the Unicode separators U+2028 and U+2029.
Other text permits tabs, CR and LF. Split long streaming text at scalar
boundaries. Reject excess input. Return `too_large` for oversized tool
replies, including overflow after escaping. Never truncate JSON.

Before journaling a terminal event, the daemon applies `terminal_text` to
its result and reasons. This replaces controls other than tabs, CR and
LF with U+FFFD and keeps the first 16,385 Unicode scalars. The server's
`finish_run` uses the extra scalar to detect clipping and decides whether
to add an ellipsis within the 16,384-scalar display limit. This keeps a
literal trailing `@Tansy…` distinct from a clipped `@Tansy.domain` when
resolving mentions, including after replay.

Any reply may be `error` with only a stable `code`. Link errors include
`invalid_input`, `unsupported_version`, `too_large`, `unauthorized`, `revoked`,
`forbidden`, `not_found`, `idempotency_conflict`, `busy` and `internal`.
Tool errors may also carry the [product error codes](product.md#errors).
