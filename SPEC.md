# Akaito v1 specification

Akaito lets a person work with departments of coding agents that run on their own machines. Each department has a lead you talk to. Work happens in issues, which run in the background and report back.

Items marked **[default]** were chosen by the design discussion, not stated by the owner. Follow them, and list any you find wrong in `QUESTIONS.md`.

## 1. Product decisions

- **Open source, hosted and self-hostable.** The owner runs a hosted instance; anyone can run their own. Both use the same server binary. No feature may depend on the hosted instance.
- **Many accounts per instance.** Each workspace has one owner in v1 **[default]**. Invitations and teams come later.
- **Workspaces are a security boundary.** No request, event or daemon may reach another workspace's data.
- **Departments are not a security boundary in v1.** They organize work. The UI and docs must say so. Agents run as the OS user that runs the daemon.
- **v1 work is coding in Git repositories registered on a daemon [default].**
- **Agents are first-class actors.** They open issues, comment and change status themselves. Every change answers "who did this?"

## 2. Stack

- Server: Rust, Axum 0.8, SQLite. One process per instance.
- Auth: the published `pyratite` crate, with default features off and `sqlite`, `embedded`, `router` on. Use embedded SQLite by default or an existing Pyratite server via `RemoteProvider` when both `AKAITO_PYRATITE_URL` and `AKAITO_PYRATITE_TOKEN` are set. `test-provider` is for tests only.
- Web: Vite, React 19, Tailwind v4, Charlotte UI (`@charlotte-ui/*` from npm), `@pyratite/client`, `@pyratite/auth-react`. Use Bun.
- Web design: build `design/layout.html` as described in `design/DESIGN.md`.
- Daemon: a standalone Rust binary, with no dependency on any desktop UI.
- Out of scope before M7 passes: GPUI and Compose apps (see stretch goals). Planned after v1 (owner, 2026-12-28): a builtin agent, starting with a coordinator that runs on the server. Sign in with ChatGPT for it is undecided. Out of scope entirely: memory layers, budgets, routines, MCP connectors, sandboxing beyond what each runtime provides, automatic push or merge.

## 3. Actors and identity

An **actor** is anyone who can cause a change. Kinds: `human`, `coordinator`, `worker`, `system`.

| Field | Notes |
|---|---|
| `id`, `workspace_id`, `kind` | Never change |
| `department_id` | Required for coordinators and workers |
| `name`, `name_key` | Display name, and its normalized form for uniqueness |
| `name_overridden` | Coordinators only |
| `retired_at` | Actors are retired, never deleted |

### Names

- A department has exactly one coordinator. Its name is the department's name unless the user overrides it.
- Renaming a department renames its coordinator only when there is no override. Clearing the override restores the department's name.
- Every worker gets a generated, human-friendly name when it is created. Models never choose it.
- `name_key` is unique within a department across all actors, **including retired ones**, enforced by a database unique index. Reusing an old worker's name would make history ambiguous **[default]**.
- `name_key` is NFKC-normalized, case-folded and whitespace-collapsed. Names may be in any script, including Korean.
- On collision, generation retries with another name, then falls back to adding a number. It must never fail because the word list ran out.
- An override or department rename that collides with an existing name is rejected with a clear error.
- Department names are unique within a workspace, by the same normalization.
- Renames apply everywhere, because history refers to `actor_id`. The activity log records the old and new names.

### Worker lifetime [default]

A worker belongs to one issue. Continuing or retrying keeps the same worker and name. "Start fresh" retires it and creates a new one. An issue has at most one active worker in v1.

### Attribution

- Every message, issue change, status change and run stores `actor_id`. When an agent acted, it also stores the `run_id`.
- Every run stores `initiated_by`, the human whose action began the chain. An issue run started by a coordinator stores its `parent_run_id`. A home run has no parent. When a question starts it, `origin_message_id` identifies the question and `agent_call.caller_run_id` identifies the worker run.
- The server derives the actor from the credential. Agents never send their own name or id, and any such field is rejected.
- An agent's authority comes from its run. When the run ends, its credential stops working.
- Text from an agent never counts as human approval, whatever it says.
- The UI distinguishes humans, coordinators, workers and system events by more than color, for example "Backend · coordinator" and "Juniper · worker in Backend". Activity reads as a sentence: "Backend changed status to In review".
- Commits made by a worker keep the machine's Git identity as author and add `Akaito-Agent`, `Akaito-Issue` and `Akaito-Run` trailers **[default]**.

## 4. Data model

Every business table has `workspace_id`. Use composite foreign keys so that rows cannot reference another workspace.

| Table | Purpose |
|---|---|
| `workspace`, `department`, `actor` | Scope and identity |
| `conversation` | `home` (one per department) or `issue` (one per issue) |
| `message` | A contribution by an actor in the `comments` or `log` stream. Existing messages default to `log` |
| `agent_call` | One delivery per message and recipient, with optional caller run, target actor and run, state and timestamps |
| `issue` | Number, title, body, status, priority, department, `opened_by` actor, `conversation_id`, optional `origin_message_id` |
| `label`, `issue_label` | Workspace names and their issue memberships |
| `issue_relation` | One ordered pair for each symmetric link in a workspace |
| `activity` | Append-only log: actor, run, action, before, after, time |
| `daemon`, `repository` | Paired machines, and repositories registered on them |
| `worktree` | One per issue, with base revision and branch |
| `runtime_session` | Links conversation, actor, daemon and runtime to the native session reference |
| `run` | One execution attempt, with status, initiator, parent and native stop reason |
| `run_event` | Ordered events, unique on `(run_id, seq)` |
| `approval` | A pending request, the decision and the human who made it |
| `command` | Durable server-to-daemon commands |

- Issue statuses: `open`, `in_progress`, `in_review`, `done`, `canceled` **[default]**.
- Run statuses: `queued`, `starting`, `running`, `waiting_approval`, `canceling`, `succeeded`, `failed`, `canceled`, `interrupted`, `unknown`.
- Keep write transactions short. Never hold one open across I/O. Enforce one active run per runtime session and one active writer per worktree with partial unique indexes.

## 5. Behavior

### Department chat
- Each department has a persistent home conversation with its coordinator.
- Human `chat` reaches the coordinator by default. Resolved mentions address only the named agents. Either the department or coordinator name addresses the coordinator. A room can address any current worker of its own department. A worker gets only the addressed input and its own issue context. It cannot read the room or other issues.
- The coordinator stays available while issues run: its home session and issue runs are separate sessions.
- The owner can read the department's calls, newest first. The room folds calls by `exchange_id` at the time of the newest call. A question and calls forwarded during its coordinator run share that run's ID. A later run's message uses its own run ID. Multiple questions in one run can share a fold. Without an explicit link the server cannot identify forwards across runs. Each line keeps its source issue. Reading calls adds no home messages and gives workers no access to the room.
- The coordinator can answer directly, or open and start issues without asking first **[default]**. A department has a limit on concurrent runs (default 2); more are queued.

### Issues
- Humans and agents can open issues. The opener is always shown.
- Only people can edit the title and description. Record each changed field, including both titles but no description text. The web timeline groups consecutive title edits by one person. Edits leave a running worker alone. The next run receives the current text.
- People set priority (`none` by default, `urgent`, `high`, `medium`, `low`) and add or remove one label at a time. Workspace labels use the same name keys as departments. The last removal frees the name. Record priority changes and each label addition or removal.
- People can link two distinct issues in one workspace across departments. Record both ends with the other number and title. The picker searches by number or title. A link grants no access. Agents receive only related numbers, including in activity.
- An issue has one conversation. The activity timeline shows `comments` alongside issue changes. The work log shows `log` messages, including run results. Each stream pages independently. Older clients can still read both together.
- The Start button, coordinator and human messages that start work all use the same idempotent path.
- Starting creates the issue's worker if needed, then a run in the issue's worktree.
- A human `comment` sent to `comments` reaches each mentioned agent once, or the coordinator alone if no mentions resolve. Only the department, its coordinator and this issue's current worker resolve. A coordinator receives the source issue ID when it fits alongside the full body.
- A human `comment` explicitly sent to `log` always targets the issue worker, starting one if idle. Omitting `stream` preserves legacy behavior. The message goes in `log` and reaches an active worker. Starting idle work then requires a resolved mention of the department, coordinator or current worker.
- Each human recipient gets an idle start, even offline, or ordered input to an active run by steering or on the next turn. Stopping and unknown runs receive no new input. An admitted message stays in its original conversation. An issue worker can see both streams in its own issue, including messages to other recipients.
- A human `thread_comment` saves a message in the selected stream (default `log`) without starting or delivering work, even with a mention. Both streams contribute to recent issue history.
- A coordinator on the server or machine can use `message_worker` to send input to its department's issue worker. The server saves the message in `log` and tracks delivery separately in `agent_call`. It starts an idle issue through the same Start path, with the coordinator run as parent and the original human as `initiated_by`. An active worker receives the call in order with human input, by steering when possible or on the next turn.
- A worker can use `ask_coordinator(body)` only for its own department. The question stays in the worker's issue log with one call to the coordinator. Its input includes the source issue ID. The worker ends its turn without waiting. The coordinator can forward work with `message_worker` and uses the same tool to answer in the original issue, starting or steering the worker.
- The server binds each admitted question to one home run in the same transaction as the message and receipt. It queues an idle coordinator, even on an offline machine, or adds input to the existing run in order with human messages. The builtin consumes the prompt when it records the turn start. No scan of questions, notices or history starts runs. Restart, reconnect and replay keep the original binding.
- The server prefixes agent input from either tool with the sender's name and role. The stored message keeps the original body. A call stays `pending` until the initial turn starts or the daemon acknowledges the follow-up, then becomes `delivered`. Stopping, ending or losing ownership of the target run marks remaining calls `missed`. Calls to stopping or unknown runs are saved as missed and never restart them.
- Messages with calls show each recipient and its current state in `addressed_to`. A missed call before the first assignment has a null recipient. Human activity comments and room messages with resolved mentions use one `agent_call` per distinct target with no caller run. A retry keeps the original recipients even after renames or Start fresh. Messages without calls omit the field. The legacy delivery fields describe only input to a run in the message's own conversation.
- Stop requests cancellation. The UI shows "stopping" until the daemon confirms.
- When a run ends, its result is posted as a message by the worker, and a linked notice appears in the home conversation. The notice does not start a model turn. The coordinator sees it on its next turn **[default]**. The one exception is a machine wake-up that a server coordinator asked for (see below).
- Progress is shown as an expandable run, not as many comments.

### Server coordinator

Decided by the owner on 2026-12-28. It is the first step of the builtin agent.

- A department can run its coordinator on the machine, as before and by default, or on the server. Workers always run on the machine.
- The owner of the workspace enters their own API key for OpenAI or Anthropic and picks the provider and model for each department. Only these two are supported. No model name is built in; the list comes from the provider. The server sends keys only to that provider's fixed address, stores them encrypted with a key from its environment, and never returns or logs them. Without that environment key the feature is off.
- It has the coordinator tools below and `notify_when_online`. It has no shell, file, repository or web access, and must not guess about code it has not seen. It asks a worker to look.
- When it starts an issue and the machine is offline, the call fails at once with `machine_offline` and creates no run. Shortly after a lost connection or a server start, it first waits up to 10 seconds for the machine. A human's Start still queues.
- `notify_when_online` stores a one-time request with a note, and does not hold the run open. When the machine has been connected for 10 seconds, the server uses up the request and starts one coordinator run in the same transaction, after any active home run ends. If the machine is already online it says so and stores nothing. A department has at most one request; a new one replaces it. It ends after 7 days, when the user cancels it, or when the machine is revoked. The chat shows it and how it ended. The run is initiated by the human behind the original run.
- A run in progress when the server stops becomes `interrupted` and is never restarted automatically. Each run has a limit on model calls and tokens.
- Model calls use `rig-core`, pinned to an exact version, behind one module. The agent loop is Akaito's, in its own crate, so the daemon can use it later.

### Loop prevention
- For agents, only explicit `message_worker` and `ask_coordinator` invocations create calls. Agent comments, results and mentions never start or steer a run. Resolved mentions still render in either stream. A call cannot grant approval.
- A worker has at most one open question across its runs. Admission opens it. A missed question closes unanswered. Once delivered, the first `message_worker` prompt or queued input the server accepts from the receiving coordinator run for that same worker answers it. Later delivery failure does not reopen it. Agent comments, results, earlier instructions and refused calls never answer a question.
- A human message closes the question when delivered to the asking worker. Retiring that worker (including Start fresh) or setting the issue to `done` or `canceled` also closes it. If the coordinator run ends with the question still open, the server closes it and moves the issue to `in_review` (Needs you) once. An `unknown` run still owns its session and keeps delivered questions open. A late `message_worker` is an ordinary call.
- The server admits at most 10 calls per coordinator run, 3 questions per worker run and 4 consecutive calls in either direction per department without a human message in its home or any of its issues. A human message resets only the consecutive count. Human deliveries never spend an agent call or open a question. Past any limit the server saves the message, records a missed call, and sets the issue to `in_review` (Needs you) without sending input or starting work. Replays return the original receipt.
- Workers cannot open or start issues in v1. They can comment on their own issue and propose a status change to `in_review`. Only humans and coordinators set `done` or `canceled` **[default]**.
- A coordinator run can open at most 5 issues **[default]**.

### Agent tools
The daemon gives each session a local MCP server with only the tools for its actor kind. A server coordinator calls the same tools in process:
- Coordinator: `list_issues`, `read_issue`, `create_issue`, `start_issue`, `message_worker(issue_id, body)`, `comment`, `set_status`, `stop_run`. Limited to its own department. A server coordinator also has `notify_when_online`.
- Worker: `read_issue`, `comment`, `ask_coordinator(body)`, `request_review`. Limited to its own issue.

The `comment` tool always writes to `comments` and notifies nobody, even with mentions. A worker leaves a short comment before requesting review. Its run result stays in `log`. The `read_issue` tool can filter messages by stream.

The server authorizes every call again using the run's credential. It never trusts the daemon's tool filtering.

## 6. Daemon

- The daemon connects out to the server over WebSocket (TLS required except on loopback). It opens no inbound network port.
- Pairing uses a short-lived, single-use code. The daemon then holds a revocable credential for one workspace. Store it with owner-only permissions, and store only a hash on the server.
- **The server must not be able to reach arbitrary paths.** Repositories are registered on the machine, with the daemon CLI. The server refers to them by id. The daemon rejects unknown ids and never accepts a path or shell command from the server. On a hosted instance, this limits what a compromised server can do to users' machines.
- Worktrees live in the daemon's own data directory. Never touch the user's checkout, and never delete a worktree with uncommitted or unmerged work without explicit human confirmation.
- Agents run with worktree-scoped write access and the runtime's own sandbox and approvals. Requests beyond that go to a human in Akaito. An unanswered request expires as denied.

### Protocol
- Versioned messages, at-least-once delivery, idempotent handling.
- A start creates the run and its command in one transaction. The daemon journals a command before acknowledging it. A repeated command id returns the existing state.
- Run events carry a per-run sequence number. The server deduplicates them and acknowledges the highest contiguous one stored.
- On reconnect, both sides exchange active runs and cursors, then replay what is missing.
- After a daemon crash, a run whose state cannot be proven becomes `interrupted` or `unknown`. **Never restart or reassign it automatically.**
- Bound every buffer, and define what happens when it fills.

## 7. Runtime adapters

Operations: `initialize`, `open(context, resume_ref?)`, `prompt`, `steer`, `interrupt`, `respond`, `close`.

Events: `turn_started`, `text_delta`, `tool_started`, `tool_updated`, `tool_finished`, `request_pending`, `usage`, `turn_finished`, `runtime_disconnected`.

Capabilities: `resume`, `history_replay`, `steer`, `approval_kinds`, `mcp_transports`, `usage_reporting`, `sandbox_controls`.

- Use Akaito ids everywhere, and keep native ids and stop reasons alongside them.
- An interrupt is pending until the runtime reports a terminal event.
- Do not assume that approvals mean every tool call was seen.
- If a session cannot be resumed, start a new one from the issue, recent messages and the last result, and say so in the UI.
- Installed runtimes use their own logins. Never read, copy or transmit their credentials.

Order: a scriptable fake, then Codex app-server over stdio (generate its schema from the installed CLI). The fake must be able to imitate a runtime with no steering, no resume and delayed cancellation.

## 8. Milestones

Work in order. A milestone is done when its gate passes and all earlier gates still pass. Hours are ceilings, not targets.

| # | Hours | Milestone | Gate |
|---|---|---|---|
| M0 | 0–2 | Foundation | Rust workspace, web build, migrations and Pyratite sign-in on SQLite work. Tests prove workspace isolation |
| M1 | 2–5 | Product model | Department chat, issues, comments, mentions, activity log and idempotent Start. Identity tests below pass |
| M2 | 5–9 | Daemon | Pairing, revocation, repository registration, worktrees and journaled fake runs |
| M3 | 9–12 | Full fake slice | Browser test: chat stays usable while an issue runs; progress, approval, stop, continue and completion notice. Every screen matches the layout, checked as `design/DESIGN.md` says |
| M4 | 12–15 | Failure matrix | Duplicate delivery, lost acknowledgement, disconnect, server restart, daemon crash, cancel while offline |
| M5 | 15–19 | Real Codex | In a disposable repository: real edits, streaming, continue, interrupt, approval, and a coordinator that opens and starts an issue |
| M7 | 19–21 | Handoff | A clean clone builds and runs from the README. Full test run passes. Limitations documented |

M6 (OpenCode over ACP) was removed by the owner on 2026-12-26. M7 follows M5 and keeps its number.

### Stretch goals

CLI releases are done. On 2026-12-27 the owner asked for the GPUI and Compose apps to be built now, side by side, with rich, purposeful animation in both. The Claude Code runtime is blocked by Q6. Each needs its own tests, and all earlier gates must keep passing.

1. **Claude Code runtime**, through ACP or its supported programmatic interface, using the login already on the machine. If that use is not clearly permitted, treat it as a blocker.
2. **GPUI desktop app** for chat, issues, approvals and pairing, using the same API and layout. It can install and start the daemon but does not contain it.
3. **Compose app** for chat, issues and approvals.

### Identity tests (M1)
- A coordinator takes the department's name, follows a rename, keeps an override through a rename, and returns to the department's name when the override is cleared.
- Many workers created concurrently in one department all get distinct names, also when the word list is exhausted.
- A retired worker's name is not reused. Colliding overrides and renames are rejected.
- An agent request that names another actor is rejected. An ended run's credential is rejected.
- Issues, comments and status changes made by a human, a coordinator and a worker each show the right actor and initiating human.
