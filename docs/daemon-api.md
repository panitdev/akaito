# Machines, run progress and approvals

All paths start with `/api/workspaces/{workspace_id}` and require the
owner's [browser session](api.md). Check the owner and workspace on every
lookup, including linked records, filters, cursors and retries. Daemon and
run credentials grant no access here. IDs are Akaito UUID strings. Times
are Unix milliseconds.

Every POST requires `Content-Type: application/json`, one
`X-Pyratite-CSRF: 1` and one `X-Akaito-Expected-Identity` with the
`identity_id` from the session that opened the form. Send exactly the
documented JSON object. Unknown or duplicate fields and query
parameters are invalid. The verified session identifies the human actor.

Successful responses use JSON and `Cache-Control: no-store`. They return
200 unless specified otherwise. Expose only the fields below. Keep local
paths, credentials, hashes, raw runtime payloads, native IDs and stop
reasons private. Treat names, text and summaries as untrusted plain text.
Agent output can never grant approval.

## Pages

`GET /machines`, `GET /machines/{id}/repositories` and `GET /approvals`
use [product pages](product.md#reads). Each returns `{items, next_before}`
with at most 50 items. When more rows exist, `next_before` holds the last
returned ID. Pass it as `?before=UUID` to continue. A null cursor ends the
list. Cursors are exclusive and must belong to the same list and filter.

## Machines

### GET /machines

Return paired machines including revoked ones, ordered by `paired_at`
then `id`, both descending. Each machine has these fields.

| Field                                      | Value                                                                                                |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------- |
| `id`, `name`, `paired_at`                  | Machine ID, display name and pairing time                                                            |
| `last_seen_at`, `revoked_at`               | Last contact and revocation time, each nullable                                                      |
| `status`                                   | `revoked` if revoked, `online` with a current connection seen within 30 seconds, otherwise `offline` |
| `runtimes`                                 | Last advertised array of `fake`, `codex` or `opencode`                                               |
| `repositories`, `repositories_next_before` | First repository page's items and cursor                                                             |

The bundled daemon advertises `fake` and, when enabled locally, `codex`.
The protocol reserves `opencode`. No OpenCode adapter is included.

### GET /machines/{id}/repositories

Each item has `{id, name, default_branch}`, ordered by `id` descending.
The branch is a string of at most 1,024 Unicode scalars or null if
unknown. Use the machine's `repositories_next_before` as `before` to
continue its list. Register repositories locally with the daemon CLI.
Departments organize work and share the daemon user's access to files
and logins.

### POST /pairing-codes

Send `{}` to receive 201 with `{code, expires_at}`. The server issues a
single-use code string and invalidates earlier live codes for this
workspace atomically. The code is valid for ten minutes, strictly before
`expires_at`. Only this response reveals it.

### POST /machines/{id}/revoke

Send `{}` to receive `{id, revoked_at}`. Retries preserve the original
timestamp. Revocation permanently invalidates the connection, machine
credential and its run credentials. Cancel unacknowledged starts because
the daemon cannot launch before the server commits the acknowledgement.
If an authorized run cannot be proven stopped, keep it `unknown` with its
session and worktree reserved. Never restart or reassign it automatically.

Each affected thread records a `machine_revoked` activity with the owner
as actor and initiator, a null `run_id`, the prior run status in `before`
and the affected run ID in `after`.

Work can queue while a paired machine is offline. After revocation,
creating or updating a department to use that machine's repository or
starting a run there fails with 404 `not_found`. Check the repository
bound to an issue's retained checkout even if the department now uses a
different repository. This applies to chat, Start, mentions that trigger
work and starting fresh. The entire action rolls back. The owner can
still read history and replay an accepted [human action](product.md#post-actions)
with its original key and payload to retrieve the saved receipt.

## GET /runs/{id}/events

`after` is an exclusive nonnegative integer cursor, default 0. Return
`{items, next_after}` with up to 50 `{seq, created_at, event}` records in
ascending sequence order. Sequences start at 1 per run. Read only through
the highest contiguous stored sequence. A cursor above it returns 404.
Poll with `next_after`, the last returned sequence or the input cursor
when the page is empty.

| `event.type`                    | Other fields                                                               |
| ------------------------------- | -------------------------------------------------------------------------- |
| `turn_started`                  | Booleans `history_lost` and `can_steer`                                    |
| `text_delta`                    | `text`                                                                     |
| `tool_started`                  | `name` and `summary`                                                       |
| `tool_updated`, `tool_finished` | `summary`                                                                  |
| `request_pending`               | `approval_id`, `kind`, `summary` and `expires_at`                          |
| `request_withdrawn`             | `approval_id` of the request withdrawn by the runtime                      |
| `usage`                         | `input_tokens` and `output_tokens` (see below)                            |
| `turn_finished`                 | `outcome` of `succeeded`, `failed`, `canceled`, `interrupted` or `unknown` |
| `runtime_disconnected`          | Boolean `proven_stopped`                                                   |

Token totals through 9,007,199,254,740,991 are nonnegative JSON integers.
Larger totals are decimal strings without leading zeros through
`"9223372036854775807"`. The daemon wire format still uses integers.

Names and approval kinds are nonblank single lines of at most 120 Unicode
scalar values without control characters. Text and summaries have at most
16,384 scalars and allow only tabs, CR and LF as controls. Approval
summaries must be nonblank.

A turn can end while the run continues. Read the attempt's status in the
thread for the current run state. Match `approval_id` to the approval
record's `id` for the current decision.

## GET /approvals

Return only undecided, unexpired requests still awaiting the owner,
ordered by `created_at` then `id`, both descending.
With `?run_id=UUID`, return that run's full approval history, including
expired and canceled requests. Both views accept `before`. Each item has
these fields.

| Field                                                   | Value                                                                               |
| ------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `id`, `run_id`, `issue_id`, `department_id`, `actor_id` | Request, run, issue (null for home), department and requesting actor                |
| `kind`, `summary`, `created_at`, `expires_at`           | Request kind, summary, creation time and exclusive deadline                         |
| `decision`                                              | Null while pending, otherwise `allow_once`, `deny`, `expired` or `canceled`         |
| `decided_by`, `decided_at`                              | Owner actor ID for human decisions only, and decision time. Both null while pending |
| `withdrawn_at`                                          | Null unless the runtime withdrew the request, then the time of withdrawal           |
| `responded_at`                                          | Null until the daemon acknowledges the response, then the acknowledgement time      |
| `allowed`                                               | Boolean response the daemon gave the runtime, or null if unknown                    |

Only `allow_once` can yield `allowed: true`. If the owner grants
permission while the daemon is offline and the request expires before
the daemon can act, the decision stays `allow_once` and the daemon
reports `allowed: false`. Until acknowledgement, both `responded_at`
and `allowed` are null. Older acknowledgements that recorded only the
time retain a null `allowed`.

Withdrawal removes a request from the inbox and ends delivery. An
unanswered request closes as `canceled` or, after the deadline, `expired`.
Existing decisions remain in history. When `withdrawn_at` is set, both
`responded_at` and `allowed` stay null. No response is due.

## POST /approvals/{id}/decision

Send `{"decision":"allow_once"}` or `{"decision":"deny"}` to receive
the full approval. Only the owner can decide a pending request for a run
waiting for approval. Check the deadline, run and decision atomically.
At expiry an unanswered request is denied as `expired`. A stop request,
machine revocation or transition to a terminal or `unknown` run state
closes pending requests as `canceled`. Both automatic decisions leave
`decided_by` null. Replay can never reopen a closed or expired request.

Repeating the recorded human decision returns the current record with no
new effect, even after closure. Reject conflicting decisions and new
decisions on closed requests. An offline daemon can acknowledge later.
Keep the human decision in history, but never honor `allow_once` at or
after the deadline or once the run has lost authority.

## Errors

Session and transport checks retain their HTTP statuses. These include
401 for session or CSRF failure, 403 for invalid host or origin, 412 for
missing, repeated or mismatched expected identity, 400 for malformed
JSON, 413 for an oversized body and 415 for unsupported content type.

[Product errors](product.md#errors) return a stable JSON code such as
`{"code":"not_found"}`.

| HTTP | Code                   | Condition                                                   |
| ---- | ---------------------- | ----------------------------------------------------------- |
| 404  | `not_found`            | Missing or out-of-scope workspace, target, filter or cursor |
| 409  | `idempotency_conflict` | Conflicting or closed approval                              |
| 422  | `invalid_input`        | Invalid ID, query, JSON shape, field or value               |
| 500  | `internal`             | Server failure without database or runtime details          |
