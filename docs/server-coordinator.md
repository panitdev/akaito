# Server coordinator API

The default coordinator and all issue workers run on the registered machine.
The optional server coordinator can answer and manage issues while the machine
is offline. It has no repository, shell, file or web access. It can ask a
worker to inspect code. Departments organize work within a workspace and
provide no OS isolation.

## Instance setup

Back up the SQLite database before upgrading. Migration 0012 rebuilds
`run` and `runtime_session`, checks foreign keys in the migration transaction
and keeps commands machine-only. Leave room for the copies and WAL. Keep the
existing daemon and protocol.

To enable provider calls, set `AKAITO_SECRET_KEY` on the server to 32 random
bytes encoded as **64 hex digits**, separate from the sign-in pepper. A
malformed value stops startup. Keep the same secret across restarts and back
it up separately. Without it, the server cannot use saved keys. Losing or
changing it requires entering provider keys again. The server encrypts each
key with AES-256-GCM, a fresh random 96-bit nonce and authenticated workspace
and provider identifiers.

**Data and cost.** The workspace owner pays the selected provider. Home
messages, notices, wake-up notes and issue information returned by tools can
leave the instance. Inform users before enabling this setting. A server turn
uses the provider and model selected when the run was queued. A new turn
loads the current key. Deleting a key does not recall a request already sent.
Stop active runs explicitly before changing providers or removing keys.

## Owner endpoints

Prefix paths with `/api/workspaces/{workspace_id}`. The [session and origin
rules](api.md) apply. Send exactly one `X-Pyratite-CSRF: 1` and the current
`X-Akaito-Expected-Identity` on all writes. Use `Content-Type: application/json`
for request bodies. Only `POST /actions` also requires an `Idempotency-Key`
UUID. Never put a provider key in a URL, action or message.

| Method and path | Request and response |
| --- | --- |
| `GET /providers` | Returns instance availability and workspace key presence as shown below. |
| `PUT /providers/{provider}` | Send `{"key":"<private API key>"}`. The server lists models using that key before storing or replacing it. Returns `{"configured":true}`. A failed check leaves the prior key intact. |
| `DELETE /providers/{provider}` | No body required. Returns `{"configured":false}` even if already absent. Department selections stay in place. |
| `GET /providers/{provider}/models` | Uses the saved key. Returns `{"models":["<provider model ID>"]}`. A listing can include models that do not support chat, streaming or tools. |

```json
{
  "available": true,
  "openai": { "configured": true },
  "anthropic": { "configured": false }
}
```

Only `openai` and `anthropic` are supported. Requests go to
`https://api.openai.com/v1` or `https://api.anthropic.com/v1` with redirects
disabled. No key fragments are returned. Listing with a missing key returns
404. Provider failures return 502 with a fixed code such as
`{"code":"key_rejected"}`. Other codes include `limit_reached`,
`model_unavailable` and `provider_unreachable`. Configuration and key
uploads are disabled when `available` is false. Deletion and switching back
to the machine remain possible.

## Department settings and chat

In the web app, open department settings and choose **Coordinator → Run on
server**. Select a provider and use **Check and save** if it needs a key.
This saves the workspace key immediately, even if you later cancel department
edits. **Manage API keys** lists the departments using each provider and lets
you replace or delete a key. Deleting a key leaves model selections intact.

Search the provider list or enter a model ID directly, then save the department.
A provider can return non-chat models or omit a previously saved ID. The
web app keeps the saved ID when the list changes or fails to load.

Use the existing [product actions](product.md) for department changes.
The original runtime and repository still apply to workers.

```json
{
  "action": "update_department",
  "department_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  "settings": {
    "name": "Backend",
    "coordinator_name": null,
    "repository_id": "5061ea76-d981-4b9d-a02a-c999493de506",
    "runtime": "codex",
    "run_limit": 2,
    "coordinator": { "provider": "openai", "model": "<provider model ID>" }
  }
}
```

Set `coordinator` to null for machine execution. Omission selects the machine
on creation and preserves the selection on update. In `save_department`,
include the reviewed selection in `expected_settings.coordinator` to check it
for conflicts. Omission skips that comparison.

Department summaries retain the existing `coordinator` actor. Read the
selection from `coordinator_config` (object or null). The response to
`GET /departments/{id}` also includes nullable `pending_wakeup` and
`last_wakeup` alongside `department` and `thread`. Example excerpt with
millisecond timestamps:

```json
{
  "pending_wakeup": {
    "request_id": "11111111-1111-4111-8111-111111111111",
    "daemon_id": "22222222-2222-4222-8222-222222222222",
    "source_run_id": "33333333-3333-4333-8333-333333333333",
    "note": "Recheck issue 12 before starting it.",
    "expires_at": 1799366400000,
    "outcome": null,
    "ended_at": null,
    "run_id": null
  },
  "last_wakeup": null
}
```

The last ended request has the same fields, an end time and one of
`fired`, `replaced`, `expired`, `canceled`, `revoked` or `switched`.
Only `fired` has the new run ID. Cancel via `POST /actions` with a fresh
idempotency key and the displayed request ID. A stale cancel leaves a
replacement intact. To stop an already fired run, use `stop_run`. The
`wakeup_fired` system activity also records the new run ID in `after`, so a
client can identify earlier wake-ups in loaded history.

```json
{
  "action": "cancel_wakeup",
  "department_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  "request_id": "11111111-1111-4111-8111-111111111111"
}
```

## Execution

- The server claims up to eight runs, one at a time per workspace. It
  records progress through the [existing events API](daemon-api.md).
  Follow-ups wait for a successful turn boundary and share the run budget.
  Stop revokes tool authority immediately and interrupts the local stream.
  Startup interrupts previously claimed runs. Queued work remains queued
  until claimed.
- A [human issue comment](product.md#issue-messages) addressed to the
  coordinator starts a home run or joins the active run's queue. The
  message stays in the issue. A room message addressed only to workers
  cannot start or steer the coordinator.
- A [worker question](product.md#questions-from-a-worker) can queue one
  home run or supply the next input. The builtin consumes it in the same
  transaction as the turn start. It needs no machine wake-up request.
  Answer using `message_worker` with the source issue ID before the run
  ends. A home reply alone never reaches the worker. Questions still open
  at run end, including interruption on restart, go to Needs you once.
- OpenAI calls use `/v1/responses` with `store: false` and
  `include: ["reasoning.encrypted_content"]`. Within the turn, the agent
  sends encrypted reasoning items back alongside the function calls and
  their results. It does not need a stored response ID.
- Each run allows 16 model attempts and 256,000 combined input and output
  tokens. Each call can use up to 16,384 output tokens, including reasoning,
  capped by the remaining budget after reserving input. The first call of a
  turn reserves one token per serialized input byte plus framing. Once the
  provider reports input usage, the next reservation uses that count plus
  one token per byte added since the report. Reported usage replaces the
  estimates for that call. Missing counts are charged at the reserved amount.
- Recent history uses up to 128 entries within 48,000 bytes. Tool replies
  are clipped at 32 KiB. A transient failure can retry once before the
  first stream item. A completed tool call keeps the same request UUID on
  replay.
- Each text event combines up to about 8 KiB of streamed text or 100 ms
  from the first buffered character, whichever comes first. The timer
  continues during provider pauses. Pending text is recorded before usage,
  tool execution, failure, cancellation or the end of the turn.
- A server coordinator uses the [coordinator tools](product.md#agent-tools)
  and `notify_when_online`. Both `start_issue` and a `message_worker` call
  that starts idle work check the worktree machine or department default.
  Follow-ups to an active run stay queued across a disconnect.
  Offline returns `{"code":"machine_offline","last_seen_at":null}`
  (or a timestamp) without creating a worker run. The first ten seconds
  after startup or disconnect allow a reconnect. Human Start still queues.
- `notify_when_online` takes a nonblank `note` and optional `issue_id`
  for a pinned worktree. It returns `{"status":"online"}` or
  `{"status":"pending"}`. One pending request per department survives
  restart. A new request replaces it. After ten continuous seconds online
  and once the home conversation is free, a single transaction consumes it
  and queues a run for the original initiating human. It expires after
  seven days. Cancellation, machine revocation and switching to machine
  execution also end the request. Ordinary worker notices never wake a model.
