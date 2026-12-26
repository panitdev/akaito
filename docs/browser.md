# Browser contract

[model.ts](../web/src/product/model.ts) describes the JSON for the
[account](api.md), [product](product.md) and [machine](daemon-api.md)
APIs. Keep the server's field names and explicit nulls. Check responses
before using their IDs, arrays or text. TypeScript alone cannot verify JSON.

## Navigation and ownership

Use [routes.ts](../web/src/product/routes.ts) for links and hash changes.
The grammar is `#/<workspaceId>/<kind>[/<departmentId>[/<issueId>]]`.
Every ID is a lowercase, hyphenated UUID. The [layout](../design/layout.html)
uses sample hashes and issue labels. Link by the IDs returned by the API.

| Kind                                            | IDs after kind       | Destination                                                                   |
| ----------------------------------------------- | -------------------- | ----------------------------------------------------------------------------- |
| `open`                                          | None                 | After loading, replace with the first department's home or `welcome` if empty |
| `welcome`, `issues`, `inbox`, `machines`, `new` | None                 | Setup, all issues, needs you, machines or department creation                 |
| `settings`, `home`, `board`                     | Department           | Settings, chat or department issue list                                       |
| `issue`                                         | Department and issue | Issue in its department                                                       |

Before loading a workspace, match the signed-in identity to the session
and find the workspace in its owned list. Empty, invalid or unowned hashes
return to account entry. Build API paths from verified IDs. Check details
against the requested IDs, including the issue's department. A link can
target a record outside the first page. The server checks ownership on
every request. On identity or workspace changes, abort requests, discard
stale replies and clear private state, including drafts and pending retries.

Use ordinary links so Back restores the previous screen. Close the mobile
drawer on navigation. Up to 820 px, `board` switches chat to the list.
Through 1180 px, an open issue replaces chat. Above that, keep both usable.
Preserve the department's draft and scroll position across opening and
closing an issue, even when the chat is hidden.

## Data and actions

- Append older summary pages in server order, newest first (repositories
  by descending ID). Prepend older thread pages in insertion order, keeping
  separate cursors per stream and filter. Each page has at most 50 items.
  A machine embeds its first repository page and up to three distinct
  runtimes. Arrays can be empty. A null `next_before` ends a list.
- Append progress by sequence per run using `next_after`. An empty page
  keeps the cursor. Bound retained history and deduplicate overlapping
  reads. Use the attempt's status for the run and the approval record for
  its decision. A finished turn can be followed by another in the same run.
- Keep the original session identity on mutations. Retry an uncertain
  product action only with its original UUID key and unchanged payload in
  that workspace. Send all five department settings. Retry a decision only
  with the same human choice. Never replay writes on focus or navigation.
- Use current message delivery for feedback. `none` has no delivery target,
  `queued` awaits a turn or steering, and `prompt` and `steer` await
  confirmation. Only `delivered` confirms receipt. Keep showing stopping
  while canceling. Never restart unknown work automatically.
- Keep pairing codes in memory only while needed. Keep secrets out of
  URLs, logs and browser storage. Leave session cookies to the browser.
  Only explicit owner actions can approve requests. Render all server text
  as plain text, including agent output.
- Localize labels, statuses, errors and accessible names in English and
  Korean. Preserve names and message bodies. Render up to 64 mentions using
  current names and Unicode scalar offsets, with the end excluded.
