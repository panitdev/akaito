# Browser API

Akaito serves the app and API on one origin. Use the published Pyratite
browser client with `baseUrl` set to `${location.origin}/auth`. Its routes
are under `/auth/v1/`. Registration and password sign-in establish a session
cookie. Logout revokes the session.

By default, embedded Pyratite uses `auth.db` and `AKAITO_PEPPER`. Set both
`AKAITO_PYRATITE_URL` (HTTP or HTTPS base URL without userinfo, query or
fragment) and `AKAITO_PYRATITE_TOKEN` to let an existing server manage accounts
and registration. The service token needs `introspect` for session verification
and browser session resolution, and `browser_proxy` for forwarding the visitor
IP on `/auth/v1/` requests. Cookies stay host-only. Identity IDs differ between
modes, so switching does not transfer workspaces.

Every `/api/` request requires a verified Pyratite session. Send JSON with
`Content-Type: application/json` and `X-Pyratite-CSRF: 1` on mutations.
Missing or revoked sessions and missing CSRF headers return `401`.
If Pyratite is unreachable during verification, the API returns `503`. Keep
the session and retry later. Remote requests time out after five seconds.
Cached bearer tokens can remain valid for up to five seconds after logout.
Identifiers in responses are UUID strings except for the opaque call
IDs described below.

## GET /api/session

Returns `200` with the signed-in person's identity, display name and owned
workspaces. A new account has an empty `workspaces` array. Each `actor_id`
identifies the person within that workspace.

```json
{
  "identity_id": "01943c4b-fdeb-74e6-b315-703e5601a857",
  "name": "Mina",
  "workspaces": [
    {
      "id": "2530ad24-122e-4712-a431-4b1601d2ef3e",
      "name": "Studio",
      "actor_id": "d26b47dd-1cae-4f79-a765-2e00bbe28fb4"
    }
  ]
}
```

## POST /api/workspaces

Send `X-Akaito-Expected-Identity` with the `identity_id` from the session
that opened the form. This prevents a cookie change in a different tab
from creating the workspace under the wrong account. The server checks
the header against the verified session. A missing, repeated or mismatched
header returns `412` without a write. The header grants no authority.

Send an object with only the workspace name.

```json
{ "name": "스튜디오" }
```

The server trims leading and trailing Unicode whitespace. The remaining
name must contain 1–120 Unicode scalar values and no control characters.
Unknown fields and invalid names return `422`. The server derives the owner
from the session and creates the workspace, human actor and system actor
in one transaction. A successful request returns `201` with one workspace
object.

```json
{
  "id": "c940691f-19cf-41a3-85a4-1314992bbc48",
  "name": "스튜디오",
  "actor_id": "288b0287-2e5e-4538-8187-0fb7ab375dab"
}
```

## GET /api/workspaces/{workspace_id}

Returns `200` with a single workspace object as above. Missing workspaces
and workspaces owned by another identity produce the same `404` response.
Every lookup must match both the requested workspace and the authenticated
owner. Departments organize work within a workspace and share access to
the machine's files and logins under the daemon's OS user.

## Issue fields

Use `POST /api/workspaces/{workspace_id}/actions` with the expected identity
header and a fresh `Idempotency-Key` UUID. Retry the same request with the
same key. These [issue edits](product.md#issue-edits) are owner-only.

```json
{ "action": "update_issue", "issue_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a", "title": "Check reconnects" }
```

Send `title`, `body` or both. Refresh `GET /issues/{id}` under the workspace
after saving to read the updated issue and activity.

Use `set_priority` with `issue_id` and `priority`, or `add_label` and
`remove_label` with `issue_id` and one `label` string. The detail response
includes `issue.priority`, `labels` on this issue and `known_labels` across
the workspace. Reuse their spelling in menus.

Search for a link with `GET /issues/{id}/candidates?q=%2312` (number 12)
or a title substring under the workspace. Use `before` with the returned
`next_before` to continue. Send `add_relation` or `remove_relation` with
`issue_id` and `related_id` UUIDs. Both issue details include updated
`related` summaries and activity.

## Issue messages

Use the [product API](product.md#issue-messages) under
`/api/workspaces/{workspace_id}`. Send `POST /actions` with the expected
identity header and an `Idempotency-Key` UUID. To send a work-log message
to the worker and start the issue if idle, send

```json
{
  "action": "comment",
  "issue_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  "body": "테스트를 실행해 주세요.",
  "stream": "log"
}
```

For the activity timeline, send a `comment` with `"stream": "comments"`.
It goes to the agents it mentions or, if none resolve, to the coordinator.
For example, with Juniper already running, send

```json
{
  "action": "comment",
  "issue_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  "stream": "comments",
  "body": "@Backend @Juniper 확인해 주세요."
}
```

The HTTP 200 receipt identifies the single message and the worker's
delivery in this issue.

```json
{
  "department_id": "ac182ad6-ad66-4996-bca4-669b31550722",
  "issue_id": "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  "message_id": "47a52cb6-fa40-42ac-8690-f374a304c487",
  "run_id": "bd50fdbb-9662-4073-af55-c93de0f4946b",
  "delivery": "queued"
}
```

Find that message by ID in the comments read below. Its `addressed_to`
array can change independently for each recipient.

```json
[
  {
    "actor": {"id": "89e80e2c-4ac6-416b-b0d0-e70254a2a65d", "kind": "coordinator", "name": "Backend"},
    "state": "delivered"
  },
  {
    "actor": {"id": "f815dc33-f663-4a30-a38d-3dfac81bd671", "kind": "worker", "name": "Juniper"},
    "state": "pending"
  }
]
```

In the room, use `{"action":"chat","department_id":"ac182ad6-ad66-4996-bca4-669b31550722","body":"@Juniper 확인해 주세요."}`.
Read `GET /departments/{id}` for the home thread. The [recipient rules](product.md#issue-messages)
explain which names resolve. The receipt has `delivery: "none"` and
`run_id: null` when only another conversation receives input.

Use `thread_comment` to save a note without delivery in either issue stream.
Omitting `stream` preserves legacy behavior. Both actions store the
message in `log` when omitted, and only a `comment` with a resolved
mention starts idle work in that case. Keep the original action and
stream on retry. The receipt is unchanged.

Read `GET /issues/{id}?stream=comments` and `GET /issues/{id}?stream=log`
separately. Each message in `thread.messages.items` includes `stream`.
To page back, pass that page's non-null `thread.messages.next_before`
as `messages_before` with the same filter. Omitting the filter returns
both streams in one page. Attempts and activity keep their own cursors.

Coordinators can also write to `log` with the
[`message_worker` agent tool](product.md#calls-from-the-coordinator).
Workers use [`ask_coordinator`](product.md#questions-from-a-worker) to
ask a question in their issue's log. Neither tool is available through
`POST /actions`. Messages identify the sender and caller run. Their
`delivery` and `delivery_run_id` fields
remain `none` and null because the server tracks calls separately.
An agent's mention in a comment never sends input.

## Department calls

Messages with calls include an `addressed_to` array. For example, a
work-log message can include these fields.

```json
{
  "id": "47a52cb6-fa40-42ac-8690-f374a304c487",
  "body": "Run the tests",
  "delivery": "none",
  "delivery_run_id": null,
  "addressed_to": [
    {
      "actor": {
        "id": "f815dc33-f663-4a30-a38d-3dfac81bd671",
        "name": "Juniper",
        "kind": "worker"
      },
      "state": "pending"
    }
  ]
}
```

The room reads `GET /api/workspaces/{workspace_id}/departments/{id}/calls`
with the same session as the department detail. The response is a
[page of calls](product.md#department-calls). Pass a non-null
`next_before` unchanged as `before` to read older calls.

Poll this endpoint alongside the open room. As with issue messages,
refresh the first page and any older pages on screen. Each GET returns
the current state with `Cache-Control: no-store`. Match rows by call
`id` across refreshes. A state change updates the same row in place.
