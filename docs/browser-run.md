# Run progress and approvals

Use [RunProgress and ApprovalCard](../web/src/product/run.tsx) inside the
[workspace provider](browser-data.md). The surrounding thread or inbox row
shows the actor mark, name, role and link to the relevant conversation.

- Pass `run` and `progress={useRun(run)}` to `RunProgress`. For a worker,
  also pass the issue's `issueId`. Home requests use the default of
  `null`. A request must match the run, actor, department and issue before
  its text or controls can appear. Use `onApprovalChange` to keep the
  issue header in sync with the decision shown in the attempt.
- Active runs start expanded. Finished runs start collapsed. Completing a run keeps
  the current disclosure state and keyboard focus. The optional
  `onOpenChange(open)` reports manual toggles. To load an older run lazily,
  enable its query on first expansion and keep the loaded data while it is
  mounted. History and truncation warnings remain visible when collapsed.
- For each inbox request from `useWorkspace().approvals`, pass `approval`
  and the matching `actor` to `ApprovalCard`. A run already renders its own
  requests, including coordinator requests. Only an explicit click or
  keyboard activation submits a decision.
- Both components default to outlined controls. Pass `primary` to one
  component when its Allow once button is the view's primary action.
  A run promotes only its first pending, unexpired request.

The event counter includes all steps through the latest sequence. Consecutive
text deltas share a row. Tool updates do not include IDs, so a row folds
earlier summaries only when the turn has one unambiguous tool and its events
are adjacent. A finished tool carries no success flag. The attempt supplies
the run status even when several turns share it.

Approval summaries stay together as plain text. The API provides a single
summary, with no separate trusted command, sandbox or explanation fields.
The card uses Charlotte buttons because the Labs approval always has a
solid action and lacks space beside both controls for a countdown.
The owner decision and the machine's response are separate. Expand a
finished run to check again for a delayed response after polling stops.
