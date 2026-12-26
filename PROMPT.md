Build Akaito v1. Read SPEC.md, AGENTS.md and design/DESIGN.md in full, and open design/layout.html, before doing anything else, and follow them throughout.

## Goal

A person can sign in, pair a daemon, talk to a department's coordinator, and have issues started and worked on by named agents on their machine. They can watch, answer approvals, stop, and continue the work, and always see who did what.

## Order

Work through the milestones in SPEC.md in order. There is no M6; M7 follows M5. Do not start one until the previous gate passes. Record each gate's result and the command that proves it in PROGRESS.md.

## How to work

You are the coordinator. You are authorized to spawn subagents, and expected to: they do the implementation, testing and investigation. You plan, delegate, integrate and decide. Write code yourself only for small integration fixes.

- **Plan each milestone first.** Settle the shared contracts (schema, API types, daemon protocol, adapter interface) and commit them before anyone builds on them in parallel.
- **Give each subagent one bounded task:** the goal, the SPEC.md sections that apply, the files it owns, the contracts it must not change, and the command that proves it works. Tell it to read AGENTS.md, not to spawn agents of its own, and to report blockers to you instead of working around them.
- **Run at most three subagents at once,** and only on work that is independent. Do sequential work sequentially.
- **Never let two agents edit the same files.** Subagents share your working directory, so give parallel writers separate Git worktrees under `.worktrees/`, each on its own branch. You merge them into the current branch and remove the worktree after its work is merged. If worktrees are not possible in your sandbox, run one writer at a time.
- **One shot per task.** The subagent that builds a change also writes its tests, checks its own diff, fixes what it finds and commits, all in one run. Do not spawn reviewers or run separate review, fix and re-review rounds. For authentication, workspace isolation, run credentials, the daemon protocol and worktree deletion, tell the author to test the failure cases in that same run.
- **Verify once, at the gate.** Merge a subagent's work when its proving command passed; do not rerun it or repeat its checks. Run the full gate yourself once per milestone on the merged build. If it fails, fix the cause and rerun it. Never skip or weaken a gate.
- **Keep UI checks short.** The owner reviews the UI by hand and requests fixes afterwards. The author builds from design/layout.html, runs the affected existing tests and looks at one desktop and one phone screenshot of each changed screen, once. Fix only what is broken or unusable. List visual doubts in one line each under "For the owner to check" in PROGRESS.md and move on. Do not add screenshot comparisons, viewport, theme or language matrices, or throwaway browser probes.
- Only you edit PROGRESS.md and QUESTIONS.md. Keep PROGRESS.md good enough for you to resume from it after your context is compacted: current milestone, who is doing what, open findings and the next step.

The UI is already designed. Build design/layout.html as it is; do not redesign it.

After M7, continue with the stretch goals in order. Done when those are finished, or when the only remaining work depends on questions in QUESTIONS.md. Do not work around blockers, and do not add features outside SPEC.md.

## First

Start by checking that the dependencies, the installed Codex app-server and your sandbox allow what M0 to M5 need: subagents, Git worktrees, network for dependencies, local ports, browser tests, git commits, and launching a real agent. Report anything that is not possible in the first 15 minutes, while the owner is still here.
