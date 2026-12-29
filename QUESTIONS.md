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
the Akaito checkout for staging, commits to `main`, local branches,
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

## Q7 · Retention of completed prompts (review 11, proposed)

May the server and daemon compact frozen prompts after a proven terminal
outcome and acknowledgement of all commands, events and receipts? Keep
the scoped IDs, a versioned payload fingerprint, final cursors and
receipts so duplicates can still be checked without launching work.
Keep conversation and audit history intact. Preserve full payloads while
any acknowledgement or ownership is uncertain, including unknown runs.
Before changing the append-only rules, decide how long to retain exact
prompts for audits and test interrupted compaction and replay on upgrades.
No compaction is implemented.

## Q8 · Third-party notices (open)

The package stages Akaito's license. Which third-party notices should
ship with each artifact? Before release, inventory the actual bundled
fonts (including Pretendard and Geist Mono), web assets and linked
dependencies offline. Match them to the license and notice files of the
versions shipped, then decide where to include those files and how to
check them in packaging tests. The inventory is still open.

## Desktop · web port · 2026-12-30 (Korean wrapping open)

The owner approved opt-in Charlotte controls. The sole library default
change in this round is the DropdownMenu width fix. It now lays out the
whole row, including the leading element, indicator and secondary text.
The original window regression measured 180 px for 284 px of content.

- Recipient and account menus now use the web alignment, width constraints,
  row metrics, indicators and separate border layer. Pointer opening leaves
  the highlight unset until navigation. Keyboard opening still highlights.
- The issue select uses the web option heights, selected text and check.
  Its arrow reads the expanded state and turns over 200 ms. Dialogs use
  36 px fourth-power superellipse corners, including the closing surface.
- The message form, text area, send arrow and prompt group are real
  observed elements. The delivery line belongs to the prompt group.
  The day heading paints the capitalized form of the measured source.
  Restoring an exchange or remounting a chat retains the initial gap.
- The desktop uses grayscale text, the Medium instance of the bundled
  Geist Mono font, shaped truncation in room links, inset avatar outlines,
  thread curves, subtle link underlines and the web button shadows.

The previous check used charlotte-gpui af9dd6f0. The reference scenes and
limits are unchanged.
The full run of `scripts/desktop-reference desktop/target/polish`
matched 200 of 200 scenes (23,452 elements).
See `desktop/target/polish/compare.log` and the pairs in `diff/`.
An independent review of all 200 pairs and 12 enlarged details confirmed
the recipient labels fit and the account menu opens without a pointer
highlight. The measurements do not require pixel identity. Text weight,
baselines (about 1 px), shadow edges and avatar antialiasing still differ
slightly between renderers.

**Still open by owner decision.** GPUI does not support Korean
`word-break: keep-all`. In both themes of `quick-1000-ko` and
`quick-1440-ko`, the visible breaks include 주|세요., 방|식과 and
주실|래요?. The second approval at `issues-700-ko` and
`issues+by-room-700-ko` breaks at 주실래|요?. A break can move a word
without changing the measured line count. Keep native wrapping until
upstream support is available. No break characters were inserted.

**Desktop follow-up · 2026-12-30.** The pinned charlotte-gpui adds
opt-in trigger radii, closing pictures and send motion. Escape now
restores the account circle and status pill outlines. The closing menu,
select and dialog retain non-interactive pictures of the icons and content.
Repeated day headings keep separate identities. In the middle-insertion
capture the headings below the insert stayed at 406 and 603 px and the
following turn at 641 px. The desktop send flight kept 18–48 px of
clearance above the bubble. Both browser and desktop started at y=802
and landed at y=709, rounded to CSS pixels. The side pane retains the
web's clipped half-width shift during travel. Release performance on the
owner's display remains unmeasured.

The third pass captured all 200 scenes once. The wrapper was interrupted
while writing the pairs. Running the unchanged
`python3 desktop/reference/compare.py desktop/target/desk4/compare` on
those captures matched all 200. Independent review covered every pair.
It also caught clipped retry text outside the reference set. A narrow
failure now wraps inside the heading (`retry-wrap` in
`scripts/desktop-frames`).

## Conversation UI · web wiring · 2026-12-30 (closed)

Claude, who owns the views, fixed the gaps Codex listed: quick view controls
stay mounted, focus returns to its opener, rows and replies move once, bubbles
and commands wrap, phone links are 44 px. The comment count shows `50+` while
older comments are not loaded. API keys stay in settings. No library changed.

## Web · a reply above a waiting approval · 2026-12-30 (open, minor)

A waiting approval stays at the end of a room, so a new reply opens above it.
Charlotte's `useAgentChatFollow` (labs, `agent-chat.tsx`) watches only the last
turn for growth. The log used to stop 32 px early here. Rows now have their full
height when they arrive, so this no longer happens (`tests/arrive.spec.ts`).

From reading the code, not seen in a test: a bubble that still grows after its
last update, above an approval, may leave the end out of view until the next
update. Watching every turn in Charlotte would close it. Should it?

## The recipient line before sending · 2026-12-30 (open)

The line above the message box names who will get a message. It can be wrong in
two rare cases. The server still delivers to the right agents, and the sent
message shows the real recipients.

- The workspace has more than 1,000 issues, and the mentioned worker belongs to
  an older one that the app has not loaded.
- A name differs from the mention only by a letter that Unicode folds specially,
  such as `Straße` and `@STRASSE`.

Options: ask the server who a draft would reach, hide the line while the issue
list is incomplete, or leave it. It is unchanged for now.
