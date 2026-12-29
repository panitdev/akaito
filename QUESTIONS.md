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

## Desktop · Charlotte GPUI · 2026-12-28

Resolved upstream in 06f4962, which the client now pins: the first painted
frame of a restored conversation is meant to show the saved position. The
new-message row stays open until scripts/desktop-frames repeats that check.

## Desktop · Charlotte GPUI input gaps · 2026-12-28 (open)

Both need a change in charlotte-gpui (checked at 06f4962). Nothing in Akaito
works around them.

1. **The check mark looks like "connected".** `Input` draws a check for any
   nonempty value without a validation error, and offers no way to hide it.
   Proposed: an opt-out, or a check only when `validate` is set.
2. **Text typed after choosing a name lands before the mention.** After
   `TextareaState::set_value("@Juniper ")`, `selected_range` is `0..0`. The
   same call on `InputState` gives `9..9`. The multi-line editor in gpui-base
   resets the caret to the start, and `TextareaState` exposes neither a caret
   setter nor an insert. Proposed: `insert(text, window, cx)`, which gpui-base
   already has. Akaito would then insert the mention at the caret.

May these change in charlotte-gpui, followed by a new pin here? Otherwise
both stay as they are.

## Desktop · web port · 2026-12-30 (open)

The owner lifted the desktop hold. The gate remains 200/200 using the
unmodified reference. The following gaps need an owner decision. The pin
is still charlotte-gpui 06f4962. Each scene name below includes both
languages and appearances and all captured widths except as noted.

- **Chat and editor.** In `room`, `room-first`, `room-offline`,
  `room+fold`, `room+mention`, `room+to`, `room+panel-closed` (1000
  and 1440), `quick` and `issue-log`, Charlotte's AgentChat owns the
  scroll area, user turn, gradient, send flight, tail following and editor.
  Its stream.rs (1325–1339, 2062–2489) caps rows at 736 px with 14 px
  gutters, fixes the prompt tint, 24 px corners and 86% width, and handles
  turn spacing. The web's 760 px log, bubble shape, wrapping, selectable
  user text and position after expanding a group differ. ComposerView is
  private (composer.rs 14, 79–139). Its form has its own insets, 14/20
  editor and 14 px corners. There is no slot for live state and notices
  between scroll and form, or for the recipient in the editor. The native
  control puts those rows below the form. This also affects the comments
  editor height and visible area in `issue`, `issue+properties`,
  `issue+status` and `issue+confirm`. The disabled send button also
  multiplies opacity by 0.5. Wrapped editor height and the caret after
  mention insertion need public editor APIs (see earlier question).
- **Buttons.** All `issues`, `issues+by-room`, issue views and rooms with
  action buttons. Web styles.css 69–84 removes the outline border and
  changes padding on small screens. Charlotte button.rs 63–80, 344–388
  and 482–499 requires a 1 px outline and has fixed size-dependent
  padding. For instance the 44 px button uses 24 px horizontal padding.
  Buttons and adjacent text get different widths. This includes the new
  issue button, review and approval actions and the room panel trigger.
- **Menus and dialogs.** `rooms+account` and `room+to` use DropdownMenu.
  Charlotte menu.rs 72–125, 389–416 supports text entries without a
  custom trigger, avatars, label, radio rows or current-item check.
  Select (420–497) uses a fixed bordered trigger, value and triangle,
  with no status glyph, custom text or accessible label slot. Affects
  all `issue+properties` and `issue+status`, plus 1440 px `issue`,
  `issue-log` and `issue+confirm`. The labels picker also needs custom
  rows. In `issue+confirm` the pinned dialog has different heading,
  line wrapping, controls, placement and phone height. Dialog::confirm
  dismisses before the callback (dialog.rs 97–121). The footer cannot
  remain open on an action error or disable dismissal while saving.
  This also blocks the web's new issue modal (outside the 200 scenes).
  The existing form host still handles creation. Input's minimum height
  and Textarea's 64 px minimum differ from lists.css. The same modal
  constraints affect key management.
- **Measurement.** Charlotte exposes no real layout or style hooks for
  the internal prompt, editor, send control, overlay surfaces, select
  values and menu items. These are visible in the PNG but missing from
  the dump. This also shifts subsequent ordinal keys for icons, buttons
  and avatar elements. The probes do not substitute web bounds.
- **Text layout.** GPUI 0.3 StyledText uses Unicode break opportunities
  without the web's word-break keep-all (view.css 11). At 1000 and 1440
  in Korean `quick`, 주 and 세요. split, as do 방 and 식과. In 700 px
  Korean `issues` and `issues+by-room` the second waiting card breaks
  inside 주실래요? In Korean `issue+confirm` the dialog can leave 다.
  on its own line. English wrapping also differs on the 1000 px waiting
  card. Inline mentions report the shaped 22 px line, while the web
  measures an 18 px inline box. English day labels paint an uppercase
  first letter via CSS in the web, whose text measurement stays lowercase.

May Charlotte add the missing composition, typography, layout, accessibility
and measurement APIs, followed by a new pin here? For Korean wrapping, may
the GPUI dependency add a keep-all mode? The other option is to keep the
current pins and leave these gaps and the visual gate open. No reference,
threshold or dependency source was changed.

### Motion and setup evidence from the desktop run

The 2026-12-30 isolated 1380 × 880, 30 fps specimen recording contains
90 consecutive frames. At frames 17–18, closing the room panel clips the
left edge of both agent avatars, editor and footer. The header changes
width under the outgoing panel. On reopening at frame 35, it takes the
new width before the panel arrives. The desktop uses the half-width
shift and unshifted header from web useSide. Matching browser frames
would be needed to judge the clipping against that motion.

Frames 59–60 go directly from draft to prompt in the active-run case.
The live turn stays after the new prompt as in the room adapter. The
pinned AgentChat starts a flight only when the submitted text appears
after its previous tail (stream.rs 1429–1448 and 2190–2205). It has no
public API to capture and land that prompt by message ID. In every
`room+fold` scene the first question stays in view now, but the native
Jump to latest button appears over the lower conversation when detached.
May Charlotte expose the flight target, jump affordance and log insets,
or should the current motion differences stay open?

Outside the reference scenes, the machine pairing dialog cannot scroll
the active control to the center through Charlotte's public API. Revoke
uses the pinned confirm behavior described above, so a server failure
appears on the page after the dialog closes. A controlled modal with
scroll-to-focus would address both issues.

### Desktop live agent-call verification on 2026-12-30

The updated web container reads `GET /departments/{id}/calls` within a
workspace. It treats a first-read 404 as an older server without agent
calls. This checkout's `server/src/product/api.rs` registers the department
detail route but lacks that calls route. Desktop implements the web client
contract, including the older-server case. Loopback tests cover opaque
cursors, paging, refresh boundaries, duplicates and 404s. Successful live
delivery, the changing delivery state and history across polls cannot be
verified against this server. Should that verification wait for the server
change, or will the owner supply a local build with the route? No server
changes were made.

### Keyboard and log evidence from the desktop run

In a private X11 specimen, typing `Hi @` in issue comments and accepting
Backend with Tab or Enter now chooses the name. In both cases typing
`ready` immediately afterwards submits `readyHi @Backend `. Escape
dismisses the suggestion and leaves the original caret in place.
This reproduces the open multi-line caret issue above.

In a second 30 fps specimen capture (105 consecutive frames), a 46-character
stream delta appears at frame 14 and the added text continues fading through
frame 20. Existing text stays dark. Approval insertion and decision reflow
the previous turns in single frames at 38 and 65. Charlotte owns the chat
layout and streaming. This is evidence of the desktop behavior only. Exact
web timing and the release-build monitor metrics are unverified. While
scrolled up, the visible lines stayed stationary on another arrival.
||||||| 4e57470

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
