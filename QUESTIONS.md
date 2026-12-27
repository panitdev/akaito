# Owner questions

## Q1 · Git metadata is read-only (answered)

The checkout is writable, but its `.git` mount is read-only.
`findmnt -T "$PWD/.git" -o TARGET,VFS-OPTIONS -n` shows `ro`.
`git worktree add -b akaito/m0-contract .worktrees/m0-contract HEAD`
failed while creating the local branch. The same mount holds the index,
objects and references needed for commits to `main`.
`git add -- PROGRESS.md QUESTIONS.md` failed on `.git/index.lock`.
Automatic approval review rejected the request to stage only those two
files because it would modify read-only Git metadata without explicit
owner authorization.

PROMPT.md permits a single writer when worktrees are unavailable and
requires committing shared contracts before parallel implementation.
AGENTS.md requires small commits and forbids working around sandbox limits.

Can you authorize Git-only writes for staging, local commits and worktrees,
provide a checkout with writable Git metadata, or authorize serial changes
with reviewed, uncommitted checkpoints? No remote operation is needed.

**Owner decision, 2026-12-25 18:44 UTC.** Local Git writes are authorized in
`/home/usize/panit/akaito` for staging, commits to `main`, local branches,
merges and creating or removing worktrees under `.worktrees/`. Commit the
reviewed work first, then use the planned worktrees. No pushes, remotes,
history rewriting, hook changes or global configuration changes.

## Q2 · Codex sandbox cannot start a command (M5, answered)

Codex 0.180.0 starts its stdio server, but in a disposable repository the
following local probe failed before executing `true`.

```sh
codex sandbox -c 'sandbox_mode="workspace-write"' \
  -c 'sandbox_workspace_write.exclude_slash_tmp=true' \
  -c 'sandbox_workspace_write.exclude_tmpdir_env_var=true' \
  -c 'sandbox_workspace_write.network_access=false' -- /usr/bin/true
```

The reported error was `error building bubblewrap command: app-server socket directory must be a user-owned directory with mode 0700`.
Both independent checks used a fresh private home, Codex home, temporary
directory and runtime directory inside the checkout. The stdio handshake
alone cannot prove that a real agent can edit a file or run a tool.

Can you make a compatible sandboxed runtime available here for M5, or
provide another approved environment for the M5 checks? Until then,
authenticated editing, streaming, approvals and interruption are unverified.
No model prompt was sent, no login was inspected and no sandbox was relaxed.

**Owner decision, 2026-12-25 18:44 UTC.** The owner reports that
`codex sandbox -- /usr/bin/true` works outside the outer sandbox. For M5
and M6 checks only, the Akaito daemon and real agent CLI may run outside
the outer sandbox in disposable repositories created for the checks.
Use the existing login through the CLI. Keep Codex workspace-write
sandboxing and approvals enabled. Never use danger-full-access or bypass
flags. Never read or copy credential files. This authorizes the checks.
Their results are still pending.

## Q3 · Private test directories outside Git checkouts (M2, answered)

The local CLI review found that pairing from a subdirectory or an
unrelated directory could put the bearer credential in a Git checkout.
The data directory must be checked before opening SQLite, independently
of where the CLI was invoked. This protects the original checkout and
keeps the machine credential out of source control.

The checkout also contains all of our current test directories, including
`test-results/` and the private test home. An unmodified CLI that refuses
every Git ancestor would refuse all of them. Unix sockets additionally
require short absolute paths. AGENTS.md allows file changes only in this
repository.

Can the tests use newly created, private, disposable directories under
`/tmp` for daemon state, sockets, test worktrees and the disposable runtime
checks, with cleanup limited to their own fixtures? Alternatively, specify
another short writable test area outside Git. No extra access to existing
files, external services, credentials or sandbox changes is requested.

**Owner decision, 2026-12-26 04:16 UTC.** The owner authorized private,
disposable directories under `/tmp` for tests, including daemon state,
sockets, disposable repositories and test worktrees. Clean up only
the fixtures we create. Q2 still governs real runtime access.

## Q4 · M5 disposable directory on the host (answered)

The sandboxed test paired and registered its private repository under
`/tmp`. The authorized host daemon then refused its data path. On the
host, `/tmp/.git` is an empty, writable 0755 directory. Inside the sandbox
it is a separate read-only mount. The daemon correctly rejects the host
path to protect credentials. We must leave that marker alone and keep
the Git check intact. No real turn was submitted.

May the M5 check use a private disposable directory under `/var/tmp`
and run its local Playwright harness, Chromium with its own sandbox,
server and CLI there outside the outer sandbox? Q2 protections still
apply. Alternatively, provide another short, writable, shared test
root without a Git marker in any ancestor.

**Owner decision, 2026-12-26 13:04 UTC.** For M5 only, use a private
disposable directory under `/var/tmp` and run the Playwright harness,
sandboxed Chromium, server, daemon and Codex outside the outer sandbox.
Keep workspace-write and manual approvals. Clean up only our fixtures.

## Q5 · Confirm the live coordinator's tool requests (answered)

This Codex installation asks a human to confirm each Akaito MCP call.
The live test waits for a separate one-time decision for `create_issue`
and `start_issue` in its disposable workspace. The issue asks a worker
to write `FIRST` to `proof.txt`. Grant or decline each specific request
while it is pending. No blanket grants or automatic approvals.

**Owner decision, 2026-12-26 13:27 UTC.** Allow this one `create_issue`
call for “Edit proof 9dd39d6e-d95a-4158-96e8-1c7304d1f416”. Native
resolution was confirmed. The `start_issue` request is separate.

**Owner decision, 2026-12-26 13:31 UTC.** Allow this one `start_issue`
call for the same disposable issue. Both decisions were entered by hand.

**Owner clarification, 2026-12-26 13:31 UTC.** Handle the same low-risk
fixture actions on subsequent checks without asking again. Keep each
decision manual, limited to the verified disposable issue. The owner
requests confirmation only for very high risks.

## Q6 · Claude Code login permission (checked, not clearly permitted)

The first stretch goal requires clear permission to use the machine's
existing login from Akaito. With an empty home and networking blocked,
`claude --version` and `claude --help` showed Claude Code 2.1.358,
noninteractive streaming and host-mediated permissions. The help does
not establish whether a third-party app can use this login. Bare mode
excludes OAuth. No account or credential was inspected.

AGENTS.md limits outside contact to dependencies and M5. Q2 and Q4 do
not cover Claude. May I consult Anthropic's official terms and technical
docs, then run a disposable test with the existing CLI login only if
clearly permitted? That check may consume account usage. Keep the normal
sandbox and human approvals. Alternatively, supply the applicable
permission and authorize the test, defer Claude and proceed to GPUI,
or stop with v1. The ordered stretch goals are on hold.

**Owner decision, 2026-12-27.** Consult the official documents. Test with
the existing login only if that is clearly permitted.

**Finding, 2026-12-27.** It is not clearly permitted, so no test was run.
[Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance)
says developers building products should use API key authentication and may
not route requests through subscription plan credentials on behalf of their
users. The [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview)
says the same of offering claude.ai login unless previously approved. The
legal page does not prevent an end user from signing in to the unmodified
Claude Code binary, but does not say whether a third-party daemon may drive
that binary. The Claude runtime stays blocked until the owner chooses API
key authentication or gets confirmation from Anthropic. The desktop and
Android apps do not depend on this.

## Desktop · Charlotte GPUI · 2026-12-27

At 37123cd4, can the owner request these upstream changes or provide a
later approved revision? Keep the affected criteria open until retested.

- Build a TextState::input() and Input::new in the README example and try
  .masked(true). Neither exposes masking. Keep the existing masked
  gpui-component password editor until Charlotte supports secrets.
- Open a DropdownMenu and AlertDialog as in examples/gallery/overlays.rs,
  then press Escape. OverlayStack::close removes the layer synchronously
  (src/overlay.rs), and Dialog::open takes focus but no origin bounds.
  An anchored opening and closing transition needs upstream support.
- Scroll AgentChat away from the tail in Korean. Jump to latest, New replies
  and the composer's accessible names are fixed English strings in labs.
  Request locale or label parameters. AgentChat also owns its ScrollHandle
  privately with no API to save/restore an anchor after unmount.

- In a light Sidebar with SidebarItem::active(true), hold the mouse down
  over the selected department. The fill goes from gray 226 to 246 in
  scripts/desktop-frames (x178 y246). The press lens paints with the base
  sidebar color. Can Charlotte keep the active fill under the lens?
- Xvfb, Fcitx5 5.1.25, XMODIFIERS=@im=fcitx, LANG=ko_KR.UTF-8, Hangul
  input method, AgentChat::composer with TextState::textarea. Type gksrmf
  and press Return once. The last syllable is still in XIM preedit before
  Return. The editor reports value 한 and is_composing() false. Return
  commits 글 and sends 한글 (one message becomes two). The check in
  labs/stream.rs cannot distinguish this from intentional submission.
  Can GPUI/XIM expose the preedit and commit event to Charlotte, or can
  Charlotte offer an explicit submit shortcut policy? No replacement
  editor, timing heuristic or global key interception was added.
- AgentChat counts each custom turn as an unread reply. Append one actor
  turn and one reply while reading history. The jump control reports two.
  Request a reply header slot or a way to exclude metadata from counts.
