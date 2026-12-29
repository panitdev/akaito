# Product API contract

All browser paths below start with `/api/workspaces/{workspace_id}` and use
the [session and origin rules](api.md). Every lookup checks the owner and
workspace, including cursors, filters and linked records. Departments
organize work. Agents share the daemon user's access to files and logins.

## POST /actions

Send JSON, `X-Pyratite-CSRF: 1`, `X-Akaito-Expected-Identity` from the active
session and one `Idempotency-Key` UUID per intended mutation. The server
derives the actor from the session. The request and its `settings` field must
be JSON objects. Unknown and duplicate keys are invalid. IDs are UUID strings.

| `action`            | Fields besides `action`                                        |
| ------------------- | -------------------------------------------------------------- |
| `create_department` | `settings`                                                     |
| `update_department` | `department_id`, `settings`                                    |
| `save_department`   | `department_id`, `expected_settings`, `settings`               |
| `cancel_wakeup`     | `department_id`, `request_id`                                 |
| `chat`              | `department_id`, `body`                                        |
| `create_issue`      | `department_id`, `title`, `body`, optional `origin_message_id` |
| `update_issue`      | `issue_id`, one or both of `title` and `body`                     |
| `set_priority`      | `issue_id`, `priority`                                         |
| `add_label`         | `issue_id`, `label`                                            |
| `remove_label`      | `issue_id`, `label`                                            |
| `add_relation`      | `issue_id`, `related_id`                                       |
| `remove_relation`   | `issue_id`, `related_id`                                       |
| `comment`           | `issue_id`, `body`, optional `stream`                          |
| `thread_comment`    | `issue_id`, `body`, optional `stream`                          |
| `start_issue`       | `issue_id`, optional `fresh` (defaults to `false`)             |
| `start_fresh`       | `issue_id`, `expected_worker_id`                               |
| `mark_done`         | `issue_id`, `reviewed_run_id` (nullable)                       |
| `set_status`        | `issue_id`, `status`                                           |
| `stop_run`          | `target_run_id`                                                |

```json
{
  "action": "update_department",
  "department_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  "settings": {
    "name": "개발",
    "coordinator_name": null,
    "repository_id": "5061ea76-d981-4b9d-a02a-c999493de506",
    "runtime": "fake",
    "run_limit": 2
  }
}
```

Use these actions when a decision depends on what the owner reviewed.

- `save_department` requires all five original settings in `expected_settings`.
- `start_fresh` retires only the worker named by `expected_worker_id`.
- `mark_done` requires an issue still in review and the same latest finished
  run. Send an explicit null when there has never been a run.

A mismatch returns 409 `idempotency_conflict` with no changes. The server
checks these conditions in the write transaction after checking for a
matching receipt. A retry with the original payload and key still returns
that receipt. The general `update_department`, `start_issue` and `set_status`
actions do not check a previous snapshot.

Updates replace the five original settings. The optional
[`coordinator` selection](server-coordinator.md) survives omission. Send an existing override to keep it
through a rename. A blank or null coordinator name follows the department
name. Only creation allows omitting `coordinator_name` and `run_limit`,
defaulting to null and 2. The limit is an integer from 1 through 255.
Choose an advertised runtime for the selected machine. The bundled daemon
offers `fake` and optionally `codex`. The API also accepts the reserved
`opencode` ID, but there is no OpenCode adapter.

Names are trimmed to 1–120 Unicode scalar values with no control characters.
Titles are single lines of 1–240 scalars after trimming. Bodies are at most
16,384 scalars and allow tabs, CR and LF as the only control characters.
Issue bodies may be empty. Chat and comments require nonblank text and
preserve whitespace. Issue status is `open`, `in_progress`, `in_review`,
`done` or `canceled`.

A successful mutation returns HTTP 200 and a receipt with `department_id`
and nullable `issue_id`, `message_id`, `run_id` and `delivery`. Message delivery
is `none`, `prompt`, `queued`, `steer` or `delivered`. Only the last confirms
delivery. Retry a lost response with the same key and typed payload.
Receipts are scoped by workspace, actor, caller run (null for humans) and
request UUID. Check authority before replay. Reusing a key with a different
payload fails. Receipts contain no credentials.

### Issue edits

Only the owner can use `update_issue`. Omit a field to leave it alone, or
send an empty body to clear it. Creation limits apply. The server records
`title_changed` with both titles and `body_changed` with null before and
after. Unchanged values leave the issue and activity untouched. The retry
receipt still protects a no-op against later edits. Nothing starts or steers
a worker. The next start picks up the current text, even on resume.

Issue summaries include `priority` (`none` by default, `urgent`, `high`,
`medium`, `low`). Issue details include `labels` and, for owners only,
`known_labels` for the workspace. Only people can set priority and
change labels. Send one label per action so unrelated changes survive.
Adding an attached label or removing an absent one has no effect.
`priority_changed` stores both values. `label_added` stores the name in
`after`, `label_removed` in `before`.

Labels are trimmed, single-line names of 1–40 Unicode scalars. Uniqueness
uses NFKC, case folding and collapsed whitespace within a workspace.
The first spelling wins until the last removal deletes that label.
At most 16 labels per issue and 256 per workspace keep suggestions bounded.
Exceeding either count returns 409 `label_limit_reached`.

Only the workspace owner can link or unlink two different issues, including
across departments. The two orders refer to one pair. Duplicate adds and
absent removals leave both timelines alone. Each issue can have 50 links,
so the properties always fit in one page. If either issue is full, adding a
link returns 409 `relation_limit_reached`. `relation_added` records the other issue as
`#number title` in `after` on both issues. `relation_removed` uses `before`.
Those snapshots keep the title as it was at the time.

Owner details include `related`, an array of current issue summaries.
Agents get only `related_numbers` and number-only snapshots in activity.
Issue numbers are local to departments. Use the issue UUID for writes.

After the first priority, label or link change, each worker start includes
current priority, labels and related numbers in one JSON system entry,
even if all three have returned to their defaults. The entry takes the
oldest slot when all 16 recent messages are present. This preserves the
full issue body and current prompt on existing v2 daemons.

### Issue messages

The optional `stream` must be the string `comments` or `log`. Retry with
the same stream, including omission. Adding, removing or changing it
with the same key returns 409 `idempotency_conflict`.

| Human action | Stored in | Recipient |
| --- | --- | --- |
| `chat` | Department home | Mentioned agents, default coordinator |
| `comment` with `comments` | Issue activity | Mentioned agents, default coordinator |
| `comment` with `log` | Issue work log | Worker, even when idle and regardless of mentions |
| `comment` without `stream` | Issue work log | Active worker, or start the worker on any resolved mention |
| `thread_comment` | Selected issue stream, default `log` | Nobody, even with mentions |

For a room or activity post, resolve names at send time. The department and
coordinator names address the same coordinator. An issue can address
its own current worker. A room can address any current worker in the
department. Unresolved names, including retired workers, stay plain text.
If no names resolve, the coordinator alone receives the message. Repeated
names keep all their display ranges and produce one delivery per actor.
Retrying preserves the original recipients after renames and Start fresh.

One message stays in the source thread. Each idle recipient starts through
the usual path, including on an offline machine. Active runs get input in
order by steering or on their next turn. Stopping and unknown runs miss
their own delivery. A room mention gives a worker just that message as
input. It grants no access to room history. A coordinator receives an
issue comment with an `issue_id: <UUID>` line prepended when it fits
within 16,384 scalars. The full body always takes priority.

The receipt's `delivery` and `run_id`, and the message's `delivery` and
`delivery_run_id`, describe only the run in the source conversation.
For example, a coordinator-only issue comment returns `none` and null
even when it starts a home run. For all activity comments sent with
`comment` and room messages with resolved mentions, read the message's
`addressed_to` for each recipient's current state, in first-mention order.
Use `message_id` from the receipt to find it. A plain room post and
work-log input retain their original delivery fields.

Use `thread_comment` for a note that should stay on the timeline, including
drafts written while stopping. It records mentions and returns delivery
`none` even if a new run starts before the post arrives. A later run may
see messages from either stream in its recent history.

## Agent tools

The trusted transport supplies a run credential and request UUID separately.
Each call requires a valid live run. Its workspace, role, department, actor,
initiating human and parentage come from the server. The strict JSON object
uses `tool` in place of `action`. Tools cannot claim a name, actor, caller
run, role or approval. A target ID must be in the caller's authorized scope.

- All coordinator tools are limited to their own department. Coordinators
  can `list_issues`, `read_issue` and `create_issue`. Creation takes just title
  and body, with at most five issues per run. The server determines the
  origin. The `start_issue`, `set_status` and `stop_run` tools use
  the same target fields as human actions. Only humans may request `fresh`.
- Server coordinators also have [`notify_when_online`](server-coordinator.md).
- Workers can only `read_issue`, `comment`, `ask_coordinator` and `request_review` on their own
  issue. The last takes only `issue_id` and requests `in_review`. A worker
  leaves a short comment before requesting review.
- For both roles, `comment` accepts only `issue_id` and `body`. It writes
  to `comments` with delivery `none`. Agent mentions are for display and
  never trigger work. Run results stay in `log`.

### Calls from the coordinator

A coordinator on the server or machine can send a worker a task using
`{"tool":"message_worker","issue_id":"<issue UUID>","body":"Run the tests"}`.
The server selects the worker in the coordinator's own department. It
stores the original nonblank body in the issue's `log`. Only the input
sent to the worker includes a prefix such as `Backend (coordinator)` and
a newline. The prefix and body together must fit 16,384 Unicode scalars.
The prefix stays fixed on retry, even across a rename.

| Tool receipt `delivery` | What happened |
| --- | --- |
| `prompt` | The call started a worker run. It retains the original human initiator and links to the coordinator run as parent. |
| `queued` | An existing run will receive the message in order with human input. It can steer an open turn or prompt the next turn after success. |
| `missed` | The server saved the message without sending input. The target was stopping or unknown, or a limit was reached. The receipt has a null `run_id`. |

An idle start by a server coordinator follows the
[machine availability rules](server-coordinator.md).

### Questions from a worker

A worker calls `{"tool":"ask_coordinator","body":"Which branch?"}` and
ends its turn without waiting for a reply. Only `body` is accepted. The
server derives the issue, worker and coordinator from the live run.
The question stays in the issue's `log`. The coordinator receives the
worker's name and role, a line with `issue_id: <UUID>` and the original
body, all within the same 16,384-scalar limit. No home message is copied
into the issue. A worker cannot address another worker or read the room.

The receipt uses the same delivery values as above. For `prompt` the
server creates one home run with the original human initiator and the
question as `origin_message_id`. Home runs have a null `parent_run_id`.
The call links the worker run to the home run. An offline machine keeps
the start queued. For `queued`, the question joins the existing home
run's inputs in message order. A machine can steer or continue after
success. A builtin takes the next prompt on a successful turn boundary.
Stopping or unknown coordinators miss new calls. The server never scans
old questions to launch another run.

The coordinator can pass a question to another issue with `message_worker`.
To answer, use `message_worker` on the asking worker's issue before the
receiving coordinator run ends. The first such call accepted after the
question reaches the coordinator counts as the answer. A `prompt` or
`queued` receipt closes it immediately, even if delivery later fails.
Earlier instructions, refused calls, agent comments and results do not
count. The server cannot judge the text of the answer.

A question opens at admission and can outlive the asking worker's run.
A missed question closes unanswered. A human message closes the question
when the same worker receives it, including on a new run. Saving a
thread comment or queuing input alone leaves it open. Start fresh retires
the worker and closes its question. Setting the issue to `done` or
`canceled` also closes it.

If the coordinator run succeeds, fails, is canceled or is interrupted
with a question still open, the server closes it and moves the issue to
`in_review` (Needs you) once. The delivery record stays `delivered` if
the coordinator received the question. A turn boundary, a stop request
or an `unknown` outcome alone does not end the run. After closure,
a late `message_worker` is an ordinary call.

### Call limits and retries

Each coordinator run can send 10 calls. Each worker run can ask 3
questions, with only one open per worker across runs. Both directions
share a limit of 4 consecutive calls per department. Only a human message
in the room or any of its issues resets that streak. Human deliveries
never count toward these limits or open questions. Admitted agent calls count
even if later missed. Past any limit, the server saves the message and a
missed call, puts the issue in `in_review` (Needs you) and sends no input.
A call never decides an approval.

Retry a lost reply with the same request UUID and payload. The receipt
describes the original action. The message's human delivery fields stay
`none` and null. The separate call record changes from `pending` to
`delivered` at the initial turn start, a machine follow-up acknowledgement
or the builtin turn start that consumes the prompt.
Stopping or losing the target run, or ending it before delivery, marks
the remaining calls `missed`. A late acknowledgement cannot reopen them.

## Reads

- `GET /issues/{id}/candidates?q=...&before=...` is owner-only. It returns
  a workspace page of issue summaries, newest first, excluding that issue
  and existing links. Send an exact number (optional leading `#`) or a
  literal title substring (ASCII case insensitive), up to 240 scalars.
  Empty `q` matches all candidates. Keep the same query and pass
  `next_before` as `before` for the next page.
- `GET /departments` and `GET /issues` return summary pages, newest first
  by creation time then ID descending. Both accept `before`. Issues also
  accept `department_id`. The coordinator's `list_issues` accepts only
  `before` and applies the department filter itself.
- `GET /departments/{id}` returns the department and home thread.
  `GET /issues/{id}` and `read_issue` (required `issue_id`) return the issue,
  body, repository, nullable worktree branch and issue thread. A thread
  has independent `messages`, `attempts` and `activity` pages. Supply
  `messages_before`, `attempts_before` or `activity_before` to go back in
  each stream. Each page shows the newest matching rows in ascending
  insertion order within that stream.
- [`GET /departments/{id}/calls`](#department-calls) returns a separate
  page of calls for the room. It accepts `before`.
- Every item in `thread.messages.items` has a `stream` of `comments` or
  `log`, independent of its `kind`. All pre-upgrade messages, home messages
  and results are in `log`. Omit `stream` to read the combined history.
  Pass `stream=comments` or `stream=log` on a thread GET, or the same
  `stream` string to `read_issue`, to page messages separately. Keep one
  `messages_before` cursor per stream. A cursor outside the selected
  stream, conversation or workspace returns 404 `not_found`. The filter
  leaves `attempts` and `activity` unchanged.

A page contains `items` (at most 50) and `next_before`, the oldest returned
ID when earlier rows exist, otherwise null. Cursors are exclusive and
resolved within the same list or thread and filter. Times are Unix
milliseconds. Actor names are current. Activity keeps historical before
and after values. Repository and machine IDs and names are public to the
owner. Filesystem paths, native session references and credentials are
excluded.

Mention ranges count Unicode scalar values from zero, include the `@` and
exclude the end. In `🦉 @개발`, the range is `[2, 5)`. Render the mention's
current `name` over this range even after a rename. Department mentions
target the coordinator's actor ID and display the department name.
Use a whole word such as `@한별` or quote a name such as `@"Juniper 2"`.
Escape quotes and backslashes inside the quoted name with a backslash.
Comments and chats can contain up to 64 resolved mentions. In a runtime
result, further mentions remain ordinary text. The server limits a result
to 16,384 scalars, marking truncation with an ellipsis.

### Department calls

`GET /departments/{id}/calls` is an owner read. Agents have no access to
this list. Each item describes one delivery from an issue, newest first.
This includes human activity comments sent with `comment`. Room messages
show their recipients in the home thread and have no source issue, so
they do not appear here. The body and mention ranges match the stored
message. Here is a complete page for a department with one call.

```json
{
  "items": [
    {
      "id": "47a52cb6-fa40-42ac-8690-f374a304c487.f815dc33-f663-4a30-a38d-3dfac81bd671",
      "message_id": "47a52cb6-fa40-42ac-8690-f374a304c487",
      "exchange_id": "01b7d1ea-6f1d-4bfc-9588-e008825f2d70",
      "sender": {
        "id": "89e80e2c-4ac6-416b-b0d0-e70254a2a65d",
        "name": "Backend",
        "kind": "coordinator"
      },
      "target": {
        "id": "f815dc33-f663-4a30-a38d-3dfac81bd671",
        "name": "Juniper",
        "kind": "worker"
      },
      "issue": {
        "id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
        "number": 12,
        "title": "Check reconnects"
      },
      "body": "Run the tests",
      "mentions": [],
      "state": "pending",
      "created_at": 1798588800000
    }
  ],
  "next_before": null
}
```

Treat the call `id` as an opaque string. It identifies a message and its
target, so two deliveries of one message can fall on different pages.
Supply the last page's `next_before` as `before` for the same department.
A cursor from another department or workspace returns 404. An empty
department returns `{"items":[],"next_before":null}`.

Fold rows with the same `exchange_id` across pages and issues. Questions
use the target coordinator run ID. Calls from that run, including forwards,
use the same ID. A later run's calls use that run's own ID, even for a
late reply. Human deliveries and calls without a coordinator run use the
message ID. Several questions and unrelated tasks in one run can share a
fold. The tools have no forwarding reference, so the server cannot tell
which question a forward concerns or link a later run's forward by text.
Place the fold at the newest call's `created_at` in the home conversation.
Expand in insertion order with each line's issue number. The fold adds
no message to the home thread.

Each [message with calls](api.md#department-calls) includes one
`{actor, state}` entry per delivery in `addressed_to`. The actor matches
the call's `target`. Both are null if a limit blocked delivery before a
worker was assigned. State is `pending`, `delivered` or `missed`. A
message without calls omits `addressed_to`, even if it has mentions.
On refresh, the message and call views both read the latest state.
Replaying the tool returns the original receipt without adding a row
or changing the call's time.

## Starting work

New issues are open. Starting a new attempt moves an issue to
`in_progress`. A repeated Start for an active attempt returns its ID
without changing its status. Only a human can start fresh. This retires
the old worker and keeps the checkout. An unknown run retains ownership.
An interrupted run requires a new human action.

The issue slot limit applies across machines even after a repository
change. A home conversation has a separate session. A run's `started_at`
is its admission time, before the daemon acknowledgement. A pending
stop keeps the issue locked, but a stop before admission takes no slot.
An unknown run still holds its slot. The department's `active_runs`
counts admitted issue attempts that are starting, running, waiting for
approval or stopping. It excludes attempts of unknown state.

## Errors

Product errors use stable codes such as `{"code":"actor_name_taken"}` for
the English and Korean clients. Transport and session checks retain their
existing HTTP statuses, including 412 for failed expected identity.

| HTTP | Product code                                                                                                            |
| ---- | ----------------------------------------------------------------------------------------------------------------------- |
| 401  | `unauthorized` for invalid or ended run credentials                                                                     |
| 403  | `forbidden` for a tool outside the role                                                                                 |
| 404  | `not_found` for missing or out-of-scope records                                                                         |
| 409  | `department_name_taken`, `actor_name_taken`, `idempotency_conflict`, `run_active`, `run_unknown`, `issue_limit_reached`, `label_limit_reached`, `relation_limit_reached` |
| 422  | `invalid_input` for invalid fields or keys                                                                              |
| 500  | `internal` with no database or runtime details                                                                          |
