# Browser API

Akaito serves the app and API on one origin. Use the published Pyratite
browser client with `baseUrl` set to `${location.origin}/auth`. Its routes
are under `/auth/v1/`. Registration and password sign-in establish a session
cookie. Logout revokes the session.

Every `/api/` request requires a verified Pyratite session. Send JSON with
`Content-Type: application/json` and `X-Pyratite-CSRF: 1` on mutations.
Missing or revoked sessions and missing CSRF headers return `401`.
Identifiers in responses are UUID strings.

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
