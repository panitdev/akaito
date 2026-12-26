# Workspace data

Import the provider and hooks from `web/src/product/data.ts`. Pass the original
session's `identityId`, a verified `workspace` from its owned list and
`onSessionEnd(reason)` to `WorkspaceProvider`. The callback receives null on
401 or `"changed"` on 412. It also receives `"changed"` if the first,
unfiltered page of departments, issues, machines or approvals returns 404.
Only workspace access is required for those reads, so even a background
cookie change clears the old workspace on the next poll. A missing detail,
filter target or cursor still returns an ordinary lookup error. The index
retries failed reads after four seconds, starting from the departments
list so a failed repository lookup cannot stop access checks.

Set `paused` during a focus check. This cancels
in-flight work and preserves the mounted tree. Hide private content while
checking. Leaving the workspace, changing the actor or ending the session
discards the entire tree, including pending retries.

- `useWorkspace()` returns `workspace`, `paused`, `departments`, `issues`,
  `machines` (with repositories), pending `approvals`, `loading`, `error`,
  `warning`, `partial` and `refresh()`. Check loading and error before
  treating empty lists as a new workspace. Display the localized warning
  when present. Each partial flag names a list, including `repositories`.
  Treat partial counts as lower bounds. For Needs you check both
  `partial.issues` and `partial.approvals`.
- `useDepartment(departmentId)` and
  `useIssue(departmentId, issueId, poll = true)` return `data` (the detail
  or null), `loading`, `error`, `refresh()`, `older(stream)` and
  `loadingOlder` (stream or null). Pass null for the record ID to disable.
  Use `poll=false` for an occasional review preview or historical notice.
  Direct links load details independently of the index. Check
  `data.thread[stream].next_before` before requesting older messages,
  attempts or activity. Disable older controls during `loadingOlder`.
- `useRun(run)` takes a Run or null. Mount for live or expanded attempts.
  It returns `events`, `approvals`, `historyLost`, `canSteer` (boolean or null),
  `truncated`, `loading`, `error` and `refresh()`. Show the history warning
  even when its event has left the retained window. Use the attempt for
  status and only an approval record for decisions. Finished runs drain
  the remaining events, then stop polling.
- `useAction()` returns `busy`, `error`, `clearError()` and four async
  functions. Call `submit(action)`, `pair()`, `revoke(machineId)` or
  `decide(approval, decision)` only from an explicit owner interaction.
  Each resolves to its typed API response or null. Clear drafts or change
  views only on a receipt. Key the component by its target so late replies
  cannot affect a different screen. Keep pairing codes in the requesting
  screen only and discard on dismissal, expiry or pairing. A second click
  with the same payload after an uncertain product write reuses the
  original UUID. Call `isChatRetry(departmentId, body)` immediately before
  submitting a chat message. It checks the current workspace’s pending
  writes even after returning to chat. For a retry, let the thread show
  the message in its original position, which can be on an older page.
  An uncertain decision can only be retried with the same choice. Focus,
  refresh and navigation never retry writes.

Index reads take up to 20 pages each for departments, issues and pending
approvals, four machine pages and 20 additional repository pages shared
across machines. Lists preserve server order. The index refreshes after
1.2 seconds plus 250 ms per extra page. Each stream holds up to 300 thread
items. Refreshes include loaded pages so earlier deliveries and names
stay current. Progress retains the latest 300 events and up to 20 pages
of approvals. A full event page schedules another read in 150 ms, a live
tail in 450 ms. Polling pauses in background tabs. Slow reads never stack
up within a query. Each request has a 20-second timeout. Up to 32 pending
product writes and 32 pending decisions are remembered per mounted
workspace. At capacity a new operation of that kind reports an error
without evicting a pending retry.
