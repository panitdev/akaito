# Working on Akaito

Read `SPEC.md` first. It defines the scope, the order of work and the gates. Read `design/DESIGN.md` before any UI work.

## Blockers

When you hit a blocker, stop work on it and ask the owner. Never work around it. Blockers include:
- a missing API, or a dependency that cannot do what is needed
- a fix that belongs in another repository, service or system
- missing credentials, paid access or external authorization
- anything that needs a weaker sandbox, exposed host paths or automatic approval of an agent's tool requests
- a required change to the stack or to a decision in `SPEC.md` not marked **[default]**
- a crash case where it is unclear who still owns a run

Write what is missing, why, and the options in `QUESTIONS.md`. Continue only with work that does not depend on the answer. If there is none, end the run. Do not pass a gate that depends on an open blocker.

## Limits

- Change files only in this repository. Sibling repositories in `..` (`herald`, `pyratite`, `charlotte`, `auth`, `faber`) are read-only references. Copy patterns, not secrets or data.
- This will be open source. Do not copy substantial code from sibling repositories that have no license; write it here instead.
- Do not push, publish, deploy, create remote resources or contact outside services beyond downloading dependencies and the runtime checks in M5.
- Do not read or copy credentials, including `~/.codex`, `~/.claude` and OpenCode's auth files.
- Test real agents only in disposable repositories that you create.
- Do not extend the scope. When all gates pass, continue with the stretch goals in `SPEC.md`, in order.

## Practice

- Commit in small steps to the current branch, using Conventional Commits.
- Keep `PROGRESS.md` current: the milestone, each gate's result with the command that proves it, and decisions with reasons.
- Report results honestly. A skipped or unavailable test is not a pass.
- Before each commit, run formatting, linting and the affected tests. At each gate, run everything.
- Prefer simple code. Do not add an abstraction with only one use, except the runtime adapter.
- User-facing text supports English and Korean.
- The project uses Apache-2.0, chosen by the owner on 2026-12-27.
