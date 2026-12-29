# Akaito progress

## UI handoff

The conversation UI is built in two halves: Claude owns `web/src/product/view/`,
GPT the containers. A request for the other side's files is one line here.

- Contract: frozen on 2026-12-30 after GPT (Codex) reviewed it against the
  current containers and answered "agreed with changes". `types.ts` replaces
  the version in the plan. A change needs both sides and its own commit.
  - Added by Claude: `notices`, `Reply.confirm` and `disabled`, `message.code`
    and `link`, `RoomProps.backHref` and `children`.
  - Added after the review: `IssueState` for the glyphs, who opened and
    initiated an issue, partial lists and counts, waiting rows without an
    issue, app feedback on an approval, separately paged histories, issues and
    rooms that are not loaded yet, department mentions, several recipients,
    the outcome of `onAction` and `onSend`, room names and `onNew`.
  - Not taken: `activeRuns` per room. Its running issues are listed under it.

- For GPT: open `RoomProps.panelOpen` by default only above 1180 px. Below
  that the panel covers the conversation.
- For GPT: keep one `Room` mounted per department, with its own draft. New
  messages arrive with motion only when their id was not in the first list.

- Changed after the freeze: `closing` is gone. `Room` keeps a quick view on
  screen while it leaves, so the container only stops passing `children`.
- For GPT: a result in an issue's own work log carries no `replies`. The same
  actions are above it. Approvals keep theirs.

- Codex made the inline save and draft fixes in the web views at Claude's
  request, after a review. Only the issue ID and edit logic changed in the two web views.
  The view contract, layout, wording and motion are unchanged.

## Conversation UI review · 2026-12-30

- Findings 1 through 7 were reproduced before the fixes. Approval buttons
  require the matching service capabilities, and only offered actions are
  accepted. Notification tests use a fake on a private bus.
- Web and desktop keep title and description drafts in memory per signed-in
  account, workspace, issue and field. A blurred edit waits for the current
  save, even after navigation. A successful edit retires older retries for
  its field or membership, including a link viewed from the other issue.
- Human activity deliveries belong in the existing room folds per
  `docs/product.md`. Both clients validate the owner and show recipients
  from delivery records. The calls API and composer predictions are unchanged.
- A revoked machine on an unknown run leaves a missed call in a group
  message. The same lookup still has to find the machine in the workspace,
  and database failures still abort the transaction.
- Using the local target, `cargo build --workspace --locked`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` and
  `cargo test --workspace --locked --no-fail-fast` passed (482 tests, none
  ignored). After adding the database failure assertion, reran
  `cargo fmt --all -- --check`, workspace Clippy and
  `cargo test --locked -p akaito-server --test daemon_scope` (6 passed).
- In desktop, `cargo fmt --check`,
  `cargo clippy --all-targets --all-features --locked --offline -- -D warnings`
  and `cargo test --all-features --locked --offline` passed (45 library and
  35 application tests). The private bus subprocess is part of those 35.
  `scripts/native-flow cargo run --manifest-path desktop/Cargo.toml --locked --offline -j4 --example native_flow`
  passed with the local server and daemon.
- `scripts/desktop-reference "$PWD/target/review-scenes"` matched 200 of
  200 scenes. Independent review covered every pair on contact sheets and
  two Korean scenes at full size. The known text rasterization, Korean
  line breaks, shadow and avatar edge differences remain in `QUESTIONS.md`.
- The independent review caught a retry-order case on desktop and queued
  edits after Escape, stale reads and duplicate blurs on web. Reproduced
  the first two with `editing_retries_are_bound_to_the_complete_payload`
  and `Escape discards a waiting edit without canceling the in-flight request`.
  Added tests for the other cases as well.
- In web, `bun run format:check`, `bun run lint`, `bun run build` and
  `bun run test --project pages --workers=3` passed (217 tests).
  `bun run test --project frames --workers=1` passed all 17 tests.
  `bun run test:integration` passed all 6 with `AKAITO_TEST_SERVER` and
  `AKAITO_TEST_DAEMON` set to the local debug binaries.
- Claude read the changes and ran all of these checks again before committing.
- One finding is left open. See "The recipient line before sending" in
  `QUESTIONS.md`.

## Issue fields and notifications on the desktop · 2026-12-30

- The desktop edits title, description, priority, labels and related issues as
  the web does.
- A request that starts to wait while the window is in the background shows one
  system notification, without a sound. It opens the room, and it can allow or
  deny where the notification service supports buttons. The app first checks
  with the server that the request is still open and unchanged. A notification
  can be cut, so a request over 160 characters or three lines cannot be allowed
  there, only denied or opened.
- `cargo test --all-features`: 73 passed. `scripts/desktop-frames`: 52 checks,
  and 19 at phone width. `scripts/native-flow` passes with a real server.
- Not verified: a real notification service. The tests use a fake one on a
  private bus.
- CI now runs the tests that sample drawn frames alone
  (`bun run test --project frames --workers 1`). Three of them, or of tests near
  them, failed on a busy runner. One of those failures was a real race and is
  fixed.

## Issue fields on the server and web · 2026-12-30

- I2 adds owner edits, per-field activity and inline saves. The next worker
  start already reads the latest text. No migration is needed. Done and
  canceled issues show the new fields read-only until reopened, since
  there is no separate archive state.
- Passed `cargo test --locked -p akaito-server --test product_issues issue_edits`,
  `cargo build --workspace --locked` and, in web, `bun run build` and
  `bun run test fields.spec.ts --workers=2` (2 tests). Also passed
  `bun run test:integration story.integration.ts --workers=1` with the
  built server and `akaito` daemon.

- I3 adds priority, workspace labels and single-label writes to avoid lost
  updates. Unused labels disappear to free capacity. Migration 0017 adds a
  column and two tables. A system entry within the existing worker history
  limit preserves compatibility with strict v2 decoders.
- Passed `cargo test --locked -p akaito-server --test product_issues --test product_schema --test daemon_queue`
  (76 tests including a populated 0016 upgrade), `bun run build` and
  `bun run test fields.spec.ts --workers=2` (4 tests including Korean at 390 px).
  The live story caught a reverse-offset delivery mismatch. Prepending
  metadata preserves those offsets. The same story passed on rerun.

- I4 adds one ordered pair per link, a mirrored read view and owner-only
  candidate search. Cap each end at 50 so the picker and properties can
  account for every current link. Agents see only numbers. Migration 0018
  creates the table, reverse index and view.
- Passed `cargo test --locked -p akaito-server --test product_issues --test product_schema --test http`
  (67 tests), the worker context test, `cargo build --workspace --locked`,
  `bun run build`, `bun run test fields.spec.ts --workers=2` (6 tests) and
  `bun run test:integration story.integration.ts --workers=1` with both
  binaries. The story saves an edit, label and link.

- Full Rust checks passed with `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` and
  `cargo test --workspace --locked` (481 passed, none ignored).
- In web, `bun run format:check`, `bun run lint` and `bun run build` passed.
  The first full browser run had one ambiguous textbox selector. The retry
  test now finds the comment composer by its accessible name.
  Reran `AKAITO_TEST_PORT=4192 bun run test --workers=3` (223 passed).
  Cross-room picker and property rows include the room because issue
  numbers are local to each department.
- All 6 live browser tests passed with
  `AKAITO_TEST_SERVER="$CARGO_TARGET_DIR/debug/akaito-server" AKAITO_TEST_DAEMON="$CARGO_TARGET_DIR/debug/akaito" bun run test:integration`
  after `cargo build --workspace --locked`.
- The populated upgrade uses SQLite in-memory temporary storage and checks
  table root pages and foreign keys. The production image check is separate.
- Claude ran every check again with the same results. The production image
  with 512 MB took a database at 0012 with 200,066 messages to 0018 in under a
  second. Messages are identical and the integrity checks are clean.
- CI found a race in the room: "New issue" stood in the header until the issue
  list arrived, so an early press was lost. It now waits for the list. The test
  fails without the fix, and 40 repeated runs under load pass with it.

## Desktop app follows the web · 2026-12-30

- The owner asked for the desktop app to match the web without its own ideas,
  and let Codex write it. Codex ported the screens, Claude measured the web,
  reviewed the code and compared the pictures.
- `scripts/desktop-reference OUT` compares 200 web scenes (17 screens and
  states, three widths, both languages and themes) by element and by picture:
  200 of 200 match. Text drawing differs slightly, and Korean words can break
  inside a line, which GPUI cannot prevent yet. The owner accepted that.
- The owner found the animations in conversations dead: the app drew its own
  static bubbles and gave a reply a new identity when it was saved. Replies,
  arriving and sent messages, rooms, folds and approvals now move as on the web.
  `scripts/desktop-frames` checks sampled frames: 45 checks, and 9 at phone
  width with `AKAITO_NARROW=1`.
- The window refreshed only while it had focus. It now always refreshes.
- charlotte-gpui got the missing options and comes from Git at a fixed
  revision. It is not published.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` with and
  without all features and `cargo test --all-features` (60 tests) pass.
  `scripts/native-flow` passes with a real server and daemon.
- Not verified: speed on a real monitor, Wayland, a screen reader.

## Agents reach each other (S1 to S4) · 2026-12-30

- Codex wrote the server steps and their wiring, Claude reviewed and committed
  them: a coordinator messages its workers (S1), a room shows calls between
  agents (S2), a worker asks its coordinator (S3), and mentions decide who gets
  a person's message (S4). Migrations 0013 to 0016 add to tables and rebuild
  none.
- An issue comment goes to each agent it mentions, or to the coordinator. A
  work-log comment goes to the worker. The composer names who gets it.
- A missed call without an assigned worker also shows in the opened list.
- `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test --workspace` pass.
- Production image built from this tree and started with
  `scripts/check-image.sh`. In the same image with 512 MB, a database at 0012
  with 200,066 messages reached 0016 in under a second. Messages are identical,
  `integrity_check` and `foreign_key_check` are clean, and it starts again.

## Conversation motion · 2026-12-30

- The owner tried the app: switching rooms had no exit and replies looked like
  height and clipping. A room now leaves before the next one shows. Charlotte
  draws its own bubble again. An arriving message has its full height at once
  and rises with the ones above it. A reply is one row from its first words
  until it is saved.
- `tests/arrive.spec.ts` samples the drawn frames: nothing is cut off, steps
  back or leaves the end of the log, also above a waiting approval.
- `bun run format:check`, `lint` and `build` pass. `bun run test`: 215 passed.
  `bun run test:integration` with this server and daemon: 6 passed.
- Not verified: a screen reader.

## Conversation UI · step 4, real data · 2026-12-30

- The app uses the new screens: Codex wrote the containers and moved the browser
  tests, Claude fixed what real data showed in the views. The old components and
  their styles are gone.
- Changed after the freeze: `commentsPartial` says that older comments are not
  loaded, and the count shows `50+`.
- Fixed in the views: text cut off at the right of a wide bubble, focus after a
  confirm dialog and after closing an issue beside the open panel, quick view
  controls that were replaced on every issue, rows, replies and new messages
  that jumped, commands that scrolled sideways, and small links on phones.
- With reduced motion nothing folds; buttons leave at once.
- `bun run format:check`, `lint` and `build` pass. `bun run test`: 196 passed.
  `bun run test:integration` with a server and daemon built here: 6 passed.
- Two tests failed once each under load in an earlier full run (`approvals:13`,
  `coordinator:54`) and passed alone and in the last full run.
- Not verified: a screen reader, a production build in the image.

## Conversation UI · step 3, layout side · 2026-12-30

- Built the quick view, the issue page with both tabs, the properties and the
  Issues page. `design/DESIGN.md` describes the new web design.
- Opened all nine screens at 1440, 1000 and 390 px in both languages and themes:
  no page errors, no sideways scrolling, no target under 44 px on a phone.
- Sampled per frame at 1440: the quick view opens and closes in about 300 ms and
  the room's text wraps once. It takes the panel's place at once. Focus moves to
  the issue's title and back to its link. On a phone the covered room leaves the
  tab order.
- Tried by hand in the preview: title editing with Enter and Escape, status,
  labels, mentions, the confirm dialog and grouping by room.
- Not verified: comment arrival motion, a screen reader, real data.
- `bun run format:check`, `lint` and `build` pass. `bun run test`: 190 passed.

## Conversation UI · step 2, wiring side · 2026-12-30

- Codex wrote `adapt.ts`, the shared timeline, the four groups with one count of
  what needs you, and the routes for the quick view and the work log.
- Read and checked by Claude. `bun run test`: 190 passed, 11 of them new.

## Conversation UI · step 2, layout side · 2026-12-30

- Buttons have Charlotte's own size and pill shape again. Rows and cards use
  12, 16 and 22 px corners; `--pill` is for controls.
- Built `Frame` and `Room` with the folded exchange, reply buttons, notices,
  mention menu and recipient switch. The app does not use them yet.
- Looked at in Chromium from the sample: four screens at 1440, 1000 and 390 px
  in both languages and themes. No sideways scrolling or page errors.
- Panel at 1440, sampled per frame: opens x 1376 to 1100 and closes to 1440 in
  about 300 ms; the conversation changes width once and travels with it. It
  reverses from the shown position. Reduced motion changes at once.
- Not verified: the send flight frame by frame, streaming text, a screen reader.
- `bun run format:check`, `lint` and `build` pass. `bun run test`: 179 passed.

## Conversation UI · step 1, layout side · 2026-12-30

- Added the contract, sample data in English and Korean, and `preview.html`.
  The preview shows each screen's props as text until its component exists.
- `cd web && bun run format:check && bun run lint && bun run build` passed, and
  the build leaves the preview out. `bun run test`: 179 passed.
- All nine preview screens opened in Chromium at 1440, 1000 and 390 px in both
  languages, with no page errors and no sideways scrolling.
- Step 1 is done: the contract is committed and agreed.

## Server coordinator · deployment fixes · 2026-12-28

- The image build failed because `.dockerignore` left out `agent/`. Local
  `docker build .` now passes.
- The image had no root certificates, so every provider call failed. With
  `ca-certificates`, a fake key sent from the image's file system changed from
  `provider_unreachable` to `key_rejected` for both OpenAI and Anthropic.
- The first deployment took the site down: migration 0012 uses temporary
  tables, and SQLite could not create a file for them in the read-only
  container. The database stayed at 0011 and the server was rolled back.
  Temporary tables now stay in memory. The failure and the fix were both
  reproduced with a copy of the production database and `/` read-only.
- CI now starts the image with production's limits before pushing it
  (`scripts/check-image.sh`). The check rejects the image that failed in
  production and one without certificates, and accepts the current one. It
  starts with an empty database, so it does not test migrating existing rows.
- Migration 0012 kept every row in a copy of the production database. The only
  difference was `daemon.connection_id`, which each server start clears.

## Server coordinator · stage 2 web · 2026-12-28

- New and existing departments share the three-part form. The selection is
  part of the frozen draft and both sides of the conflict check. Model
  discovery never writes a default. The editable list accepts unlisted IDs.
- Keys are separate workspace writes. The unnamed, detached password input
  is cleared on success, unmount and page hide. No key goes into action
  retries. Deletion confirms the affected departments.
- Chat distinguishes the server from offline workers, cancels by request
  ID and identifies fired turns by run ID and system activity. Public run
  summaries and events omit the native stop reason. For failed coordinator
  results only, the UI recognizes the four exact fallback strings from
  `server/src/product/builtin/turn.rs` and gives localized recovery advice.
  Changing those strings requires keeping the web mapping in sync.
- Compared the five `design/web.html` states in Chromium at 1280 and 390
  pixels, light and dark. See `.akaito/runs/coordinator3/pair-*.png`
  (draft left, app right). The app keeps explicit labels, a searchable
  model field, the access notice below the actions, existing sidebar
  controls and the test workspace's own chat and issues.
- Server field height and reversal passed. Ran
  `AKAITO_FRAMES=1 bun run test coordinator.spec -g 'height|switching back|phone key' --workers=2`
  and inspected 30 consecutive frames (`frames.jpg` and `height/`).
  Measured height reversed at 93 px, returned to 19 px and expanded to
  112 px. Reduced-motion phone and desktop tests check the collapsed state.

Checks used `TMPDIR=/run/user/1000` and
`PLAYWRIGHT_CHROMIUM_EXECUTABLE=/usr/bin/chromium`. Built the local binaries
with `cargo build --locked --bin akaito-server --bin akaito`. From `web/`,
`bun run format:check`, `bun run lint` and `bun run build` passed.
`bun run test --workers=4` passed all 178 tests, including 15 new coordinator tests.
`AKAITO_TEST_SERVER=$PWD/../target/debug/akaito-server AKAITO_TEST_DAEMON=$PWD/../target/debug/akaito bun run test:integration`
passed all 6 tests. Start integration after Playwright finishes its own Vite
build to avoid reading an incomplete dist directory. Provider calls were
mocked. Live credentials, external password managers and a physical screen
reader were not tested.

## Server coordinator · stage 1 review · 2026-12-28

- OpenAI now uses Responses with storage disabled. The split-stream HTTP
  stub verifies the path, encrypted reasoning request and replay with a
  function call and its result. No live provider was contacted.
- The output cap is 16,384 tokens per call, subject to the remaining run
  budget. History is limited to 48,000 bytes. After a usage report the
  agent reserves the measured input plus one token per added byte. The
  full-history test completes eight tools and a final answer with 35,500
  of 256,000 tokens left.
- Text batches flush after 100 ms even on a quiet stream, or at about
  8 KiB. The agent drains pending text before usage, tools and terminal
  events. The server accepts buffered text during cancellation while
  keeping tool authority revoked.

With `TMPDIR=/run/user/1000`, `cargo fmt --all`, `cargo fmt --all -- --check`
and `cargo clippy --workspace --all-targets --locked -- -D warnings` passed.
`RUST_TEST_THREADS=2 cargo test --workspace --locked --no-fail-fast`
passed 437 tests with none ignored. Browser tests were outside this review.

## Server coordinator · stage 1 · 2026-12-28

Implemented the [server API and execution path](docs/server-coordinator.md).
The agent crate isolates Rig 0.47.2 behind a single module. The first
workspace test exposed a rustls provider conflict in the daemon HTTPS test.
The agent now selects the workspace's ring provider and disables automatic
HTTP retries, redirects and proxies. This keeps the installed daemon and
protocol unchanged. The lockfile adds 41 external packages including
platform-specific dependencies and a second version of reqwest.

- Migration 0012 keeps commands machine-only. A generated non-null execution
  flag binds runs to sessions even when both machine columns are null.
  `cargo test -p akaito-server --test product_schema builtin_upgrade_preserves_0011`
  passed against two synthetic workspaces with messages, active and finished
  attempts, approvals, receipts and acknowledged cursors. All old business
  column values and explicit index, trigger and view definitions matched.
  The foreign key check returned no rows.
- `cargo test --locked -p akaito-agent` passed six tests including local
  OpenAI and Anthropic HTTP streams, split tool arguments, usage, fixed
  errors, cancellation, limits and retry boundaries.
- `cargo test -p akaito-server --locked --lib builtin` passed six tests.
  BEGIN IMMEDIATE serializes each wake-up decision with home run creation.
  Tests exercise replacement, flapping, concurrent scans, restart, expiry,
  cancellation, revocation, switching back, reconnect grace, follow-ups,
  credential fencing, encrypted storage and workspace isolation.
- Old clients retain the coordinator actor and can omit the provider
  selection on update. Provider key writes use owner, CSRF and expected
  identity checks outside the action receipt path to avoid storing key data.
  The executor permits eight jobs and one per workspace to isolate slow
  providers. It shares 16 calls and 256,000 tokens across follow-ups.
  The input reservation uses serialized bytes as a conservative estimate.
- With `TMPDIR=/run/user/1000`, `cargo fmt --all -- --check` and
  `cargo clippy --workspace --all-targets --locked -- -D warnings` passed.
  `cargo test --workspace --locked --no-fail-fast` passed before the last
  three tests were added. Two default-concurrency repeats then timed out
  in the unchanged daemon steering flood test. It passed in isolation
  with `cargo test --workspace --locked --lib steering_is_fair_under_flood`.
  The final `RUST_TEST_THREADS=2 ./scripts/check` passed all 434 Rust tests
  (zero ignored), the build, 163 browser tests and six local integrations.
- No real provider, live agent, private database, native app or deployment
  was exercised. Provider stubs and server execution were tested separately.
  Web settings and live provider trials are later stages.

## Web layout and motion · 2026-12-28

Implemented the Web draft for owner review. Common 52 px headers, compact
rows, chips, composers and quiet run disclosures use the shared scale.
Chat stays mounted. The grid changes once per direction and transforms move
the final layout. The active issue keeps its header and composer across
issue changes. Writes are scoped to the issue to prevent a late result
from affecting another issue. Source CSS went from 1,662 to 1,559 lines
and source TSX from 6,302 to 6,546.

In `web/` with `TMPDIR=/run/user/1000`, `bun run format:check`,
`bun run lint`, `bun run build` and `AKAITO_FRAMES=1 bun run test --workers=4`
passed (163 tests). After adjusting the moving row's stacking order,
the three static checks and `AKAITO_FRAMES=1 bun run test motion.spec.ts --workers=1`
passed (12 tests). The final test refinement uses natural polling to
avoid triggering a session check and adds a mid-fold reversal. Static checks
and `AKAITO_FRAMES=1 bun run test motion.spec.ts -g 'regroup|new row|fold and|detached' --workers=1`
passed (4 tests).

Reviewed all 84 comparisons under `.akaito/runs/web-ux/` in system Chromium.
The reference is web.html for its four screens and layout.html for machines,
settings and welcome. English and Korean app captures use both themes at
1440, 1000 and 390 px. The layout tests also check reduced motion, horizontal
overflow and small touch targets. Reviewed consecutive compositor frames in
travel.jpg, interactions.jpg and the individual strips. Raw frames and
requestAnimationFrame samples are in motion/. Poll timings below measure
movement after data arrival. Reversal timings start at the turning point.
Sampled travel stayed within its endpoints.

| Interaction | Result | Chromium observations |
|---|---|---|
| Open and close over 820 px | Pass | At 1440, pane x 1440 → 715.2 → 1440 in 298/297 ms. Chat center 676 → 473.6 with one width change 888 → 483. At 1000, x 1000 → 232 → 1000 in 298/312 ms. Reversed at x 1163.3 and 656.1, returning in 291/297 ms. |
| Open and close up to 820 px | Pass | At 390, x 390 → 0 → 390 in 303/299 ms over mounted chat. Reversed at 160.8 and returned in 300 ms. |
| Switch issues | Pass | Same header and textarea for 33 samples. Pane x 715.2, header y 0 and composer y 802 throughout. |
| Change page | Pass | Content visible at 21 ms, 4.29 px maximum sampled offset, settled by 144 ms. Selection y 192 → 86 by 288 ms. |
| Status change | Pass | Running → Done on the same anchor. Row y 220 → 424 in 272 ms, glyph changed in its slot. |
| New row or message | Pass | Neighbor y 220 → 264 in 287 ms. A detached reader stayed at y 68 for 115 samples as human messages increased from two to three. |
| Expand and collapse run | Pass | 168 → 0 → 168 px in 310/296 ms with 90° chevron rotation. Reversal from 77.1 px reached 168 in 288 ms. |
| Decide approval | Pass | In the issue, height 118 → 106 px by 270 ms, result y 456.8 → 420 by 303 ms. Outgoing controls removed at 321 ms. |
| Press and hover | Pass | First scale change 1 → 0.989 within 22 ms of sampled press onset, 0.96012 at 85 ms. Tint changed within 16 ms and settled in 96 ms. Row width held at 848 px. |
| Loading | Pass | No loader on fast opens. Delayed issue showed it at 162 ms and content at 309 ms. Header and composer stayed at y 0 and 802. |

These are measurements of the sampled flows with Playwright fixtures.
The approval measurement covers the issue detail. Inbox removal on a fast
refresh, real devices and other browser engines have no separate motion trace.

## Remote Pyratite · 2026-12-28

- The owner chose the host's existing Pyratite server for hosted Akaito.
  Embedded SQLite remains the default for self-hosters. Remote mode leaves
  `auth.db` untouched. Different identity IDs prevent workspace carryover.
- Proxied logout cannot clear the bearer cache, so its lifetime is five
  seconds. The request timeout is also five seconds. Web sign-in checks the
  registration policy before offering sign-up and accepts bare usernames.
- Passed `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` and
  `cargo test -p akaito-server --locked` (202 tests). Loopback tests cover
  ownership, 401 and 503 responses, proxy headers, cookies and startup settings.
- In `web/`, `bun run format:check`, `bun run lint`, `bun run build`,
  `bun run test --workers=4` (151 tests) and `bun run test:integration`
  (6 tests using local binaries from `cargo build --workspace --locked`) passed.
  Updated browser mocks after two tests rejected the earlier policy request.
  Used the default temporary directory after read-only `/var/tmp` blocked tests.
- Against a real local Pyratite 0.1 server with a token holding only the two
  grants: the native flow fixture passed, and in Chromium sign-up, sign-out (401
  at once) and sign-in with a bare username passed. With that server stopped the
  API returned 503. Native apps cannot enter a second factor yet.

## Sign-in logo duration · 2026-12-28

- The owner found 6.9 s too slow and asked for a duration setting. `seconds` in
  `web/src/brand/wordmark.json` sets it for all three apps, now at 3.
- A frame used to count for at most 34 ms, which stretched the logo below 30
  frames a second. In a debug build with a software renderer 3 s took 4.1 s. The
  limit is now 100 ms, and the same build took 3.0 s (Xvfb, 15 captures a second).
- The owner saw the finished part of the red thread move. It had a deliberate
  sway of up to 3 px, which is gone: ink on the page now stays where it is.
- Not verified: the new length watched by a person on a phone, in a browser or
  on a real desktop.

## Sign-in logo · 2026-12-28

- Owner decision: the wordmark is written once on the sign-in screens of web,
  Android and desktop, with its red thread. `design/DESIGN.md` now allows the
  thread there; see "Sign-in logo".
- All three apps paint `web/src/brand/wordmark.json`. It lives under `web/`
  because the image build copies only that folder. The script that bakes it
  from the artwork is not in this repository.
- CI run 52192570680 on `80f8c8d`: Rust, web (150 browser and 6 integration
  tests), desktop (11 tests) and Android passed. Android first failed while
  Robolectric downloaded its API 30 image. The same commit passed on the one
  re-run.
- The desktop app ran in Xvfb in light mode. Its frames went from the first
  stroke to the finished logo, and the form did not move.
- Not verified: a phone, a browser window or the owner's desktop watched by a
  person, frame times on any of them, and the desktop app in dark mode.

## Background service · 2026-12-28

- Owner decision: `akaito service install` registers and starts a systemd user
  service on Linux, and the web setup steps use it instead of asking people to
  keep a terminal open. macOS still uses `akaito run`. launchd is not built.
- Codex stays opt-in through `AKAITO_CODEX_BIN`, saved in the service.

## Daemon directory inside a checkout · 2026-12-28

- Owner decision: warn instead of refusing. An unusable `~/.git` left by a
  sandbox blocked every daemon directory under the home folder. The CLI now
  warns when an ancestor is a checkout that Git would accept (a `.git` file, or
  a directory with `HEAD`) and continues. This replaces the refusal from Q3.
- Still refused: symlinks, `..`, a `.git` path component, and registering a
  repository that overlaps the daemon directory.

## Hosted instance and CI · 2026-12-28

- The owner approved deploying to Panit. `https://akaito.panit.dev` runs the
  image that `.github/workflows/ci.yml` builds from `main` once the Rust and web
  jobs pass. The infrastructure repository follows `latest`, so every push to
  `main` that passes is deployed.
- `AKAITO_TRUST_PROXY=1` makes sign-in limits use the visitor's address. Without
  it one visitor could use up everyone's attempts.
- CI passed on its first run (52141514285): Rust, web with integration, Android,
  desktop and image.
- A copy of `scripts/native/flow.js --self-test` passed against the public
  address: sign-up, sign-in, workspace, pairing, a simulated run, approval, stop,
  continuation and access checks between accounts. Its accounts were deleted.
- The signed Android release build succeeds. It has not been used on a phone
  against this address yet.
- Open: no backup of `/opt/akaito`, and registration is open to anyone.
- A push to `main` with a new wire version disconnects older daemons. The
  published CLI v0.1.1 predates wire version 2 and cannot connect here.

## Reviewed run on completion · 2026-12-28

- The web issue view, desktop and Android finished a review with `set_status`,
  which skipped the server's check of the reviewed run. A result that arrived
  meanwhile could be completed unseen. They now send `mark_done` with the run
  on screen, and the server refuses it if a newer run exists. Other status
  changes are unchanged.
- Merged tree with `native/desktop-charlotte`: 413 Rust, 148 browser,
  6 integration, 69 Android and 19 desktop tests passed, plus the desktop
  `native_flow` example and Android `LiveTest` against the built server. The
  desktop release and Android benchmark builds succeeded.

## Shared UX fixes · 2026-12-28

- Message views preserve stored receipts and check position and text in acknowledged frozen history. Web and Android show one live issue card and link later updates using source-run status. Android labels the fake runtime Simulation.
- Rename test failed 2/40 times. Deferred select focus restoration redirected Enter. Waiting for trigger focus passed 60/60 with `bunx playwright test setup.spec.ts -g 'retrying a rename' --repeat-each=60 --workers=4` in web.
- `./scripts/check` completed once with 413 Rust, 147 browser and 6 integration tests passing. The outer zsh command failed afterward assigning its read-only status variable.
- In android, `../scripts/native-flow ./gradlew --max-workers=1 testDebugUnitTest lintDebug lintBenchmark assembleBenchmark --continue` passed including 69 tests and live verification.

## Desktop · first-use fixes · 2026-12-28

From the notes of a first-time user. Two items wait on charlotte-gpui, see
[QUESTIONS.md](QUESTIONS.md): the check mark in text fields and the caret
after a chosen mention.

- `included` and `missed` have words. An unknown value says the delivery
  status is unknown.
- The first mention of an issue in a chat keeps the live card. Later notices
  are one line with their own `source_worker_name` and `source_status`.
- `$XDG_STATE_HOME/akaito/desktop.server` keeps the last server signed in to,
  also without a keyring. Sign-out still deletes the session. No user name or
  password is stored.
- Sign-in opens the only workspace. Switch workspace leads to the chooser.
- The create department button is always shown, with the reason while
  disabled. The runtime choice has a label.
- A run that could not resume says what remains: worktree files (workers)
  and messages. The agent's memory does not, and it gets recent messages only.
- The storage warning first says that sign-in worked. It shows only while
  signed in.

**Passed:** formatting, Clippy with warnings denied and 18 tests, each with
default and all features, and `scripts/native-flow` with the desktop
`native_flow` example. The changed flows were tried once in a debug build
under Xvfb against a disposable server, in Korean and partly in English.
That server returned `missed` and `included`. A proxy supplied the unknown
value. Not checked: a real keyring, a release build and motion.

## Desktop · session persistence · 2026-12-28

Owner approved remembering desktop sessions. The desktop uses the encrypted
D-Bus API of `oo7` 0.7.3, already in GPUI’s dependency tree. A worker orders
reads, saves and deletions with a three-second limit per keyring operation.
It never asks to unlock a collection. Storage failure leaves sign-in usable
until exit and shows one dismissible English or Korean notice.

The keyring holds the exact origin, cookie value and expiry. Max-Age takes
precedence over Expires. The state file `$XDG_STATE_HOME/akaito/desktop.json`
(default under `~/.local/state`) holds only a random lookup ID and the last
workspace ID. Clearing invalidates that lookup before deletion. A null
marker retries deletion at startup if the keyring was inaccessible.
Startup stays on Loading until GET /api/session confirms the session.
Network and server failures retain it for retry or local sign-out.

The fake store exercises restart, replacement, expiry, corruption, locked
storage, failed writes and deletion. The native flow passes a session over
a private pipe to a fresh process without login credentials, checks both
output streams for the cookie and confirms revocation. The first run saw
an approval between the event and approval reads. The test now waits for
both matching records. No owner keyring, live desktop UI, frame analysis
or Android tests were used. The separate Charlotte gate remains open.

**Desktop session checks passed.** Formatting, Clippy with warnings denied,
15 tests each with default and all features, and the fake-runtime flow passed
with the local checkout. The Git entry in the lockfile was restored after
testing. The real Secret Service providers and their prompts remain unverified.

```sh
export CARGO_BUILD_JOBS=4
export TMPDIR="$(mktemp -d /var/tmp/ak.XXXX)"
patch_config='patch."https://github.com/panitdev/charlotte-gpui".charlotte-gpui.path="/home/usize/panit/charlotte-gpui"'
cd desktop
cargo --config "$patch_config" fmt --all -- --check
cargo clippy --config "$patch_config" --offline --all-targets -- -D warnings
cargo clippy --config "$patch_config" --offline --all-targets --all-features -- -D warnings
cargo test --config "$patch_config" --offline
cargo test --config "$patch_config" --offline --all-features
cd ..
AKAITO_TEST_SERVER="$CARGO_TARGET_DIR/debug/akaito-server" AKAITO_TEST_DAEMON="$CARGO_TARGET_DIR/debug/akaito" scripts/native-flow cargo run --config "$patch_config" --manifest-path desktop/Cargo.toml --example native_flow
```

## Desktop · Charlotte GPUI · 2026-12-28

**Gate open.** Tested Charlotte GPUI 0.1.0 with Labs from local 1625529.
The owner will update the Git pin. The old 37123cd4 pin cannot compile this
API. The Charlotte dependency and Git pin are unchanged. Work is uncommitted.

The shared Root and theme remain. Typed Charlotte inputs replace TextState
and the separate password editor. AgentChat handles sending and clearing
the draft. Akaito tracks arrival only for approvals in previously loaded
runs. Actor headers, notices, activity, delivery labels, cards and run
progress use metadata. A conversation keeps a scroll handle across mounts.
The mounted view counts history rows through its previous tail. The overlay
host sits outside the app key handler. Charlotte anchors synchronous button
and menu callbacks, supplies the active press fill and translates built-in
labels through the app's language setting.

### Desktop acceptance

An independent reviewer inspected consecutive 1380 × 880 release frames
under Xvfb. The script samples wall time at 1/60 s and drops missed samples.
It does not inject a clock into Charlotte. The retarget unit test steps time
explicitly. No owner-monitor timing or idle result is inferred from Xvfb.

| Interaction | Xvfb | Observed | Full gate |
|---|---|---|---|
| Work in progress | Pass | Spinner inside Stop, zero changed header pixels. | Not verified |
| Open and close an issue | Pass | Divider 1042 ↔ 703, title 1098 ↔ 749 by mouse and 1099 → 749 by keyboard. | Not verified |
| New message | Fail | One send, log y502 → 434. History still for 26 samples. Return shows part 1 at 21 ms, saved part 6 at 35 ms. | Fail |
| Streaming | Pass | Six additions at 102–386 ms, zero prefix changes in 40 samples. | Not verified |
| Expand and collapse | Pass | y632 ↔ 67. Opening ends 92, 80, 73, 67 and closing ends 626, 629, 631, 632. | Not verified |
| Approval card | Pass | Neighbor y632 → 489, then 493, 497, 499, 500, 501, 502. | Not verified |
| Menus and dialogs | Pass | Menu ink y159 → 169 → 158. Confirm center (805,448) → (822,476) → (804,448). Escape returns focus and Enter reopens both. | Not verified |
| Hover, press, selection | Pass | Hover gray 226, press 226 → 218 → 226. | Not verified |
| Interruption | Pass | Divider reverses 1042 → 770 → 1042 without a reset. | Not verified |
| Reduced motion | Pass | One divider change 1042 → 703. Composer stable for 22 samples. | Not verified |

The two six-character password samples had identical masked pixels. A
notice left the jump label unchanged. An actor and one reply showed
“New replies (1)” and “새 답변 1개” in the respective languages. Returning
showed the loaded text immediately without typing. The first-frame offset
remains blocked upstream in [QUESTIONS.md](QUESTIONS.md).

**Hangul accepted.** One Enter may commit the last syllable and send the
whole message once. Under X11 with Fcitx5 5.1.25, `gksrmf` sent 한글 once.
Shift+Enter produced 한 and 글 on separate lines in one submission. Empty
Enter sent nothing. Wayland and other IMEs remain unverified.

### Checks and size

From this worktree, with four build jobs, one build at a time, the following
commands passed except the regular frame probe, which reported only
`Failed restore`. Seven tests passed in each configuration. The dialog
geometry probe was also replayed against the saved sequences using the
confirm button to measure low-opacity exit frames. The native flow used
the fake runtime. The full cross-platform suite was outside this run.

```sh
export CARGO_BUILD_JOBS=4
export TMPDIR="$(mktemp -d /var/tmp/ak.XXXX)"
patch_config='patch."https://github.com/panitdev/charlotte-gpui".charlotte-gpui.path="/home/usize/panit/charlotte-gpui"'
cd desktop
cargo build --config "$patch_config" --release --features specimen
../scripts/desktop-frames "$CARGO_TARGET_DIR/release/akaito-desktop"
AKAITO_HANGUL=1 ../scripts/desktop-frames "$CARGO_TARGET_DIR/release/akaito-desktop"
cargo --config "$patch_config" fmt --all -- --check
cargo clippy --config "$patch_config" --all-targets -- -D warnings
cargo clippy --config "$patch_config" --all-targets --all-features -- -D warnings
cargo test --config "$patch_config"
cargo test --config "$patch_config" --all-features
cargo build --config "$patch_config" --release
cd ..
AKAITO_TEST_SERVER="$CARGO_TARGET_DIR/debug/akaito-server" AKAITO_TEST_DAEMON="$CARGO_TARGET_DIR/debug/akaito" scripts/native-flow cargo run --config "$patch_config" --manifest-path desktop/Cargo.toml --example native_flow
```

`wc -l desktop/src/*.rs desktop/src/views/*.rs desktop/examples/*.rs`
went from 4,199 to 4,267 (+68). Excluding specimen.rs, 3,864 → 3,914
(+50). The frame script grew from 226 to 339 lines (+113).

## Android · persistent sign-in · 2026-12-28 KST

S10 check of f9061a3 on 2026-12-28, benchmark build with R8, compiled with
`cmd package compile -m speed`: after signing in, a force stop and a cold
start reopened the last conversation without a sign-in form (real Keystore).
Three fresh launches without warm-up, each with tab changes and one list
swipe, dropped 6.3%, 7.5% and 7.4% of frames, p95 34 to 36 ms. The app
without that compile step was not measured. Backup extraction and a device
restart remain unverified.

Owner approved session persistence. The Android record uses AES-GCM with
a fresh Android Keystore key per login. Only the origin, cookie and expiry
go into the binary plaintext. The no-backup directory is under the root
excluded by extraction.xml for both cloud backup and device transfer.

- In android, `TMPDIR=$(mktemp -d /var/tmp/ak.XXXX) ../scripts/native-flow ./gradlew --offline --max-workers=1 testDebugUnitTest --tests '*SessionFileTest' --tests '*LiveTest' --tests '*ApiTest' lintDebug --continue`
  passed. Six tests included a fresh client restoring the encrypted record
  against the disposable server. JVM tests substitute an AES key.
- Startup confirms the saved cookie before opening an owned workspace.
  The workspace ID is a preference, separate from the encrypted session.
  Account changes cancel sign-in and restore jobs. File operations run
  in order so a pending save cannot undo a sign-out.
- The first Robolectric run timed out at the first asynchronous wait in
  six new tests. The helper now drains the paused Android main looper.
  Tests cover restart, expiry, offline retry and logout, rejected access,
  late responses, storage failures, origin changes, and checks for the
  cookie in ciphertext, Android logs, preferences and UI semantics.
- `scripts/check-android-ui`, ktfmt Kotlin style and `git diff --check` passed.
- In android, `TMPDIR=$(mktemp -d /var/tmp/ak.XXXX) ../scripts/native-flow ./gradlew --offline --max-workers=1 testDebugUnitTest lintDebug lintBenchmark assembleDebug assembleBenchmark --continue`
  passed, including the fixture's server checks. All 69 tests passed,
  none skipped. Both lint reports had 0 errors and 12 existing warnings.
  Checked the benchmark mapping against APK DEX descriptors for Ticket,
  SessionFile, Session, Api and the Flow, Account and Workspace models
  and serializers. Binary UTF and long I/O, Keystore and AES-GCM strings
  and API field names survived R8. No reflection or extra keep rules.
- No device or adb use. Real Keystore creation, invalidation, process
  restart, backup/transfer behavior and running the minified APK on
  Android remain unverified.

## Android · release shrinking · 2026-12-28 KST

Release enables R8 and resource shrinking. Benchmark inherits both.
The merged R8 configuration includes kotlinx.serialization's consumer
rules. No application keep rules were needed. Checked both mapping.txt
files against all 19 serializable models and the login Flow. The APKs'
DEX files contain the mapped types, generated serializers and original
serial names for all 20. Device behavior is unverified.

- Release unsigned went from 8,619,798 to 1,492,159 bytes (82.7% smaller).
  Benchmark went from 8,627,990 to 1,500,351 bytes (82.6% smaller).
  Measured with `wc -c build/outputs/apk/{release,benchmark}/*.apk`.
- `scripts/check-android-ui`, ktfmt Kotlin style and `git diff --check` passed.
- In android, `./gradlew --offline --max-workers=1 testDebugUnitTest lintDebug lintBenchmark assembleDebug assembleBenchmark assembleRelease --continue`
  passed. 54 tests passed, none skipped. Each lint report has 0 errors
  and 12 warnings. The device and live flows were outside this check.

## Android · control feedback · 2026-12-28 KST

The owner changed the press requirement in design/DESIGN.md. The outer
target owns semantics and input. The inner surface owns fill, clipping,
hover, keyboard outline, ripple and optional button scale. Press starts
before scroll arbitration. A short tap gets a draw before ripple release
without delaying the action. Rows, cards, tabs and fields stay at rest.

- `scripts/check-android-ui`, ktfmt Kotlin style and `git diff --check` passed.
- In android, `./gradlew --offline --max-workers=1 testDebugUnitTest --tests '*FormTest*picker*' --tests '*ContinuityTest.pressed' --tests '*MotionTest.buttonPress*' --tests '*MotionTest.rowRipple' --tests '*FeedbackTest*'`
  passed all seven tests. Inspected build/screens/controls-{light,dark}.png
  with 17 targets in idle, hover, keyboard focus and press. The 1 ms tap
  showed a ripple and returned to idle after hover. API 35 skips patterned
  ripples on a software canvas, so ripple pixel tests use Robolectric API 30.
- `./gradlew --offline --max-workers=1 lintDebug lintBenchmark assembleRelease assembleBenchmark` passed before shrinking.
- Press motion on the phone remains unverified. The previous tint result
  below predates this change. No device or adb use at the owner's request.

## Android · shared screens and S10 retest · 2026-12-27 to 28 KST

Part 1 landed first in `7a943cd`. The trace, both sets of five benchmark
restarts after the rebuild, missed attempts and earlier recordings
are below. The keyboard and global audit are still incomplete.
No forced package compilation. The owner waived the review wait.
The network, authentication, approval transport, polling and session
code are unchanged. No messages sent to Backend.

- Chat groups messages by author and initiator, shows local time on a new
  group or minute, wraps selectable code and URLs, and uses compact issue
  rows. A URL is selectable, never launched automatically. The composer
  has no separate bar above the floating navigation. The first "Latest message" button
  covered the final line of history. A failing bounds test caught that
  overlap. Its own space above the reversed list leaves the tail anchored.
- Steps expand below their status. Approval shows the requester, uncut
  selectable command and countdown. Separate allow and deny actions each
  open a sheet with the same full command, a specific confirmation and a
  cancel action. Expiry, changed requests and resolved decisions invalidate
  confirmation. The receipt retains the decision and actor. Existing
  authority and pending-request checks remain in force.
- New issue opens on the title with the IME, description and department
  selector below and Create in the header. Title, body and destination
  remain in the originating board's in-memory drafts until success.
- Login and picker use shared fields, actions, errors, notices and rows.
  Store only the validated origin in private preferences on successful
  login. No app persistence of a password, username or cookie. The fields
  expose Android username and password autofill semantics and request
  commit on success. No third-party password manager exercised on this phone.
- `scripts/check-android-ui` scans every top-level Kotlin file in the
  screen package. Its clean disposable copy passed, then rejected 36
  deliberate Material, unit, color and motion violations across five
  screen files and an extra file. The debug preview is opened with
  `adb -d shell am start -W --activity-clear-top -n dev.akaito/.SpecimenActivity --es review chat --es language ko --ez dark true --ef font 1.6`.
  Synthetic rooms are closed. They cannot write or fetch. In particular,
  `chatmotion` lost its example conversation on Back. Use the local
  network fixture to test real navigation and cache retention.
- Independent first pass reviewed 136 S10 captures. Fixed local time,
  a split time marker, dark tab contrast, a bar edge and command wrapping.
  A fresh independent pass reviewed 144/144 (18 views per combination
  of en/ko, day/night, 1.0/1.6), including empty, offline, revoked,
  unassigned, queued, stopping, stopped, failed, interrupted, unknown,
  lost history and expired states. No important layout findings. Removed
  the conflicting empty-chat prompt on revoked machines. Linear still
  has a lighter shadow, fewer metadata lines, and less boxed content.

### Clock, phone and reviewer evidence

The time-stepped tests run under Robolectric SDK 35. The S10 clips use
`adb -d shell screenrecord` and FFmpeg extraction in ignored
`.akaito/dec27`. The numbers use presentation timestamps. A sample pixel
is 4 phone pixels, **not** 1 dp. Video times from first visible tint
exclude the unrecorded dispatch interval. Debug recordings use synthetic
data. The comparison and motion reviewers wrote no product code.

- `timestampedBackReleasesWithoutAStationaryFrame`: seven 16 px moves
  16 ms apart end at 112 px. Commit x136.859/171.157 and cancel
  x117.105/108.127 at 16/32 ms infer 999.9986/1000.000 and
  999.9987/999.9995 px/s from 1000. Invert the spring at both
  times to account for acceleration. Comparing raw displacement per
  frame to the previous finger speed would conflate the two.
- `SheetMotionTest` uses the configured slop and stamped MOVE events.
  From 500 px/s, settle measures 499.997/499.995. At 1000 px/s,
  dismissal measures 1000.043/1000.046. At 1500, 1500.052/1500.049,
  caught and held four frames then returned at −1000.023/−1000.026
  from −1000. Maximum error 0.0046%. No extra slop on catch.
- `interruptedControls` reverses both tab and menu after 48 ms of travel.
  At 16/32 ms the 192 px selection measured 1659/1713 of 1702 px/s,
  and 288 px menu 2578/2538 of 2554 px/s. Max error 2.54%.
  `buttonPressHasNoUnanimatedScaleStep` failed at 1.44 dp. Keep the
  immediate tint separate from spring scale. Wide-button edge now
  starts within 1 dp. Full rows never scale.
- `FormTest`, `RunTest` and `ChatTest` step through focus, draft
  persistence, field error, picker press, history, command wrapping,
  confirmation withdrawal and step height. The long command assertion
  needs native text layout in Robolectric. The initial non-native
  attempt failed. Both copies must reach the last character.
- Debug `draft` 15 title caret and 27 keyboard, both fields preserved
  through 64–75 close and 103–120 reopen. `department` 34–44 y509→455,
  within 5 px at 237 ms. Mobile retained at 105–120. `error` 55–68
  opens inline without hiding the active field. `decisions` 3–18 and
  29 onward collapse and expand steps. Frames 70–93 and 150–171 show
  the entire four-line command with distinct confirmation actions.
- Independent follow-up checked all 26 revised stills, including the
  large Korean password view, new destination, history, revoked state
  and latest action. The first history revision still let an avatar
  draw outside the moving viewport (`latest3` 6). Clip the list as
  well as the button. Check the two bounds for twelve moving frames.
- `short3` debug second row took 171 ms to first movement. It failed
  100 ms. Its loader followed a 191 ms fetch. The benchmark evidence
  below is separate. The 500-row debug specimen measured 4/254 (1.57%,
  p95 31 ms), then 3/252 (1.19%, p95 34 ms).

- `reducedFinal` showed an extra 48 physical px of platform window
  zoom on entry, 20 on exit, with animator scale zero. The window
  test failed with animation resource 16974602. After removing it,
  `reduced2` kept y395 fixed but the system dim continued for 218 ms.
  The window test failed again with FLAG_DIM_BEHIND (2). Use a drawn
  scrim driven directly by the sheet fraction instead. System animator
  scale restored to its original unset value. Font scale restored to 1.0.
- A loopback fixture at 127.0.0.1 with a selectable detail delay and
  synthetic credentials exercised the real cache and network path.
  `livechat` returned directly to its chat. It took 100.9 ms from
  visible tint to first movement (fail). The linked issue clock test
  expected a 360 px premeasured page and got zero. Measure one visible
  linked chat issue at rest as on the board, without fetching it.
  `loadFinal` (112.7/1017.2 ms from index request to sending detail):
  no fast loader, slow loader at 57–66, data at 67. Title y73, chips
  y108 unchanged. First motion at 19.0/81.5 ms. The 500-row fixture
  measured 4/129 (3.10%, p95 27 ms) on benchmark. Two 420 ms swipes
  from (530,1880) to (530,480), gfxinfo reset before, framestats after.
- `testback`: swipe x564/592/615/638/679/738/801 across seven
  consecutive frames with no hold. Eight injected moves tracked
  80–640 px exactly. 640→685 took 31 ms, with 31.05 ms between
  last MOVE and UP. CANCEL followed MOVE by 51.06 ms. 360→361 after
  a further 13.6 ms, then 326. These timing differences include
  separate shell invocations. Velocity comes from the clock tests.
- Each cold issue sample used `adb -d shell am force-stop dev.akaito`,
  MAIN/LAUNCHER, login, verified Backend list, `input tap 400 430`
  and key Back. No warm-ups. A separate setup attempt entered an
  invalid server address, stopped at login and produced no issue sample.
  Clip columns are ms from tint to first movement, its displacement
  in sample px, ms from tint to 95%, and ms from first Back movement
  to 95%. The first five below preceded the final scrim and chat changes.

| Process | First movement | Travel / 270 | Open 95% | Back 95% |
|---|---:|---:|---:|---:|
| final1 | 41 | 15 | 196 | 183 |
| final2 | 39 | 15 | 196 | 205 |
| final3 | 38 | 15 | 189 | 175 |
| final4 | 32 | 15 | 177 | 193 |
| final5 | 35 | 15 | 172 | 168 |
| gate1 | 37 | 15 | 179 | 205 |
| gate2 | 16 | 15 | 172 | 183 |
| gate3 | 33 | 15 | 202 | 188 |
| gate4 | 44 | 15 | 199 | 197 |
| gate5 | 33 | 15 | 180 | 181 |

The final build series also had setup failures. A board tap during
sign-in left chat visible. Later, two sign-ins returned a generic
request error before opening the board. None produced an issue tap.
Ten sign-ins within the 900 s authentication window are consistent
with the default Pyratite limit, though the phone did not show an HTTP
status. Waited for the next window without changing limits or server.
For the last two tests the saved local address was checked and reused.

### Android motion acceptance

Pass requires both a clock test and independent review of consecutive
S10 frames. Percentages for inferred velocity below are from the test
clock. Real video alone does not supply that precision.

| Interaction | Result | Clock and phone measurements |
|---|---|---|
| Open and close issue | Pass | sharedTitle, firstOpeningHasAnEarlySmallStep, shortTitleKeepsBothWords, openingAnotherRowKeepsOneTitle, linkedIssueIsMeasuredBeforeFirstTap. Cold series above. All first steps 15/270 vs 161/270 before. Linked chat issue 23.6 ms from first tint, 212.8 ms to 95%, 220.4 ms back. Single title, chat restored. Cadence still uneven. gate2 f4→5 jumps 47→159. gate3 has a 52 ms gap and gate4 advances 85→208 after 42 ms. |
| Back gesture | Pass | backTracksDistance, timestampedBackReleasesWithoutAStationaryFrame. 16–112 px within 1 px, speed error ≤0.00014% both directions. gateback 50–55 continuous swipe x609/633/657/696/754/814, no hold. Spaced MOVE steps 80–640 exact. One repeated frame on both sparse UP and CANCEL. 61.6/45.9 ms last pose to new pose includes 38.44/29.87 ms before release dispatch. App doFrame began 3.2/7.7 ms after dispatch. Cancel 360→370→339→284. |
| Press | Pass | rowTint and ContinuityTest.pressed. Tint by frame 2, unchanged row width. Pickerpress 1–8 red 253→233 in 99 ms, returns 13–18 in 80 ms. Press spring t95 112 ms. |
| Sheet | Pass | sheetTracksAndCanBeCaught and SheetMotionTest. 21 px slop. First 200 px travel gave 179 px, fresh MOVEs after a catch have no new slop. Inferred speed error ≤0.0046%. gatesheet 24–28 y1347→1376/1426/1476/1526. Settle to 1354 in 252 ms. Fling to 1840, hold for 186 ms, pull back to 1366 in 185 ms and rest within 1 px. part1cross full dismissal in 245 ms. Scrim now follows. The content below remains visible through the moving sheet. |
| Bottom bar | Pass | selectionAndMenu, interruptedControls. countsAfter 14–23 and 43–52 one selection x95→53→95. Menu 73–88 expands in 281 ms, 102–118 retracts in 310 ms, selection x95→179→95. |
| Row after status change | Pass | regroup and movingIssueOccludesOtherInkInBothDirections. Zero foreign ink in the tested line. part1cross 118–135 y98→161 in 299 ms, part1reverse 88–105 y161→99 in 295 ms. Once each, no visible ink conflict. |
| New message | Pass | arrival, approvalArrival. eventsAfter 21–33 y469→444 in 217 ms, one push. 291–295 avatar y120 and text y153 unmoved across arrival in history. Latest4 5–25 action clears the viewport, returned by 27. Debug gap 102 ms at 13–14. |
| Streaming | Pass | stream samples at 64 and 32 ms. eventsAfter 72–77 finished prefix red 33, new suffix 255→182→129→104→94→91 over 89 ms. |
| Run and approval | Pass | approval, approvalArrival, approvalGlyphsKeepTheirNaturalHeight, RunTest, ContinuityTest. eventsAfter 233–243 in 251 ms, command y443→475, no squeezed lettering. Button surfaces shrink to within 1 sample px of settlement. Labels fade away before the surfaces. actions3 12–24 and 65–78 confirmation title y485/488→395 and uncut commands. |
| Counts, status and icons | Pass | digits both directions at 64 ms, stepsExpandFromTheirHeadingAndCollapseBack. countsAfter 14–23 and 43–52 roll 3→0→3. eventsAfter 218–229 rolls 53→52, eventsFinal 256–267 status swap and chevron turn. |
| Loading | Pass | loading and delayedIssueKeepsItsHeaderAndReceivesBodyInPlace. Absent at 96 ms, present by 224 ms. loads 21.7 ms no loader, first movement 22 ms, t95 198 ms. 1007.3 ms first movement 83.1 ms, t95 274.9 ms. Loader 55–65, body 66, title y73 and chips y109 unchanged. |
| Keyboard | Not verified | keyboard uses nine inset values, list and composer within 1 px. keyboard1 and ime.trace below show only one callback per direction, no intermediate device insets. draft 27 and 120 also one step. active2 2–8 and 14–26 large Korean password above IME. |
| Reduced motion | Pass for sampled paths | SheetMotionTest checks zero platform animation and no system dim. reduced3 15→16 immediate y395 and red 254→193, 20→21 both gone in one frame. Run steps and digits switch in place. |
| Interruptions, overshoot, unanimated motion | Not verified globally | SpringTest t95 112/192/176 ms, peak 1.000 and reversal error ≤0.00164%. Sampled components below. No complete per-frame audit of every rendered shared part, in particular interrupted lazy placement, digit swaps and IME motion. |
| S10 six cycles × three | Pass | `./scripts/android-motion 400 430` on the installed benchmark. 15/250 (6.00%, 31 ms), 12/252 (4.76%, 26 ms), 13/252 (5.16%, 26 ms). Median **5.16%, p95 26 ms** against limits 12% and 73 ms. Missed the 5% aim by 0.16 percentage points. |
| 500-row scroll | Pass | Benchmark loopback 3.10% janky, 27 ms p95. Debug specimen 1.57% then 1.19%. |

`ContinuityTest` measures actual control positions at 16 ms intervals
and reverses at 48 ms. It checks the 2% bounds and compares with
the spring path within 1 dp (0.01 dp for scale). The first comparison
rounded the three approval areas together and applied the Float stop
threshold in the wrong units for a button. Compare each separately
rounded area and a subpixel reference. The 10% limit applies to
the velocity inferred from frames 1 and 2 after reversal.

| Part | Expected px/s | Measured at 16 / 32 ms | Largest error |
|---|---:|---:|---:|
| Button edge | 50.734 | 50.733 / 50.733 | 0.002% |
| Run steps | 3020.1 | 3031.9 / 3013.3 | 0.40% |
| Error notice | 2879.1 | 2957.5 / 2881.7 | 2.73% |
| Approval | −2748.3 | −2746.1 / −2725.4 | 0.84% |

### Checks

- `cd android && ../scripts/native-flow ./gradlew --max-workers=1 testDebugUnitTest lintDebug lintBenchmark assembleDebug assembleBenchmark --continue`
  with a private short TMPDIR passed. 52 tests including LiveTest,
  0 failed and 0 skipped. An earlier build passed 48 before adding
  the four extra continuity tests.
- `NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost AKAITO_TEST_PORT=43176 RUST_TEST_THREADS=2 CARGO_BUILD_JOBS=2 ./scripts/check`
  with a short temporary directory passed. 385 Rust, 140 Playwright
  and 6 integration tests. A first attempt encountered an occupied
  test port. A separate native flow start coincided with web/dist
  rebuilding and was retried after the web build finished.
- `java -jar .akaito/ktfmt.jar --kotlinlang-style` on changed Kotlin
  files, `./scripts/check-android-ui`, `git diff --check` passed.
  `adb -d install -r android/build/outputs/apk/benchmark/akaito-benchmark.apk`
  passed. `dumpsys package dev.akaito` shows no DEBUGGABLE flag.
  Checked the foreground MainActivity and the signed-in Backend list
  after measurements. Removed the temporary delay fixture and its
  adb reverse. Kept the owner's disposable connection. No recording
  staged. Stopped Gradle with `cd android && ./gradlew --stop`.

## Android · motion follow-up · 2026-12-27

S10, Android 15, 420 dpi, benchmark unless marked debug. No package
compile. All recordings stay in ignored `.akaito/dec27`, with timing
from MP4 PTS, numbered JPEGs at 270 × 570, four physical pixels per
sample pixel. Removed device copies. Linear comparison in `linear` and
`choices`, navigation only. The review used consecutive frames, not
just the rendered end states.

- `adb -d shell atrace --async_start -b 16384 -a dev.akaito gfx view input dalvik`
  through `--async_stop` around the first tap after force-stop and sign-in.
  In `initial.trace`, main-thread frames were 25.61, 66.66, 11.97 and
  42.19 ms. The 66.66 ms frame starts the spring then spends 30.72 ms
  recomposing and 29.85 ms measuring/laying out the first issue. One 1.72 ms
  TextLayout section, JIT on background threads, no comparable class-load
  stall on main. The later 42 ms frame includes 27.54 ms measuring the
  fetched data. The board now measures one visible issue shell offscreen
  at rest, without a request. Other issues still open on demand. The
  shared page/sheet spring advances at the first frame after handoff,
  independent of time spent composing before it.
- Five cold opens of Backend #2. Each used `adb -d shell am force-stop dev.akaito`,
  MAIN/LAUNCHER, fresh sign-in, issue tab, `input tap 400 430` then key
  Back. Each first moving frame travelled **15/270** (5.6%, previously
  161/270). Timings below start at first visible press, not input dispatch.
  Key Back duration is first movement to 95%. A fifth attempt (`cold5`)
  missed the board during sign-in and returned from chat. It supplied no
  issue measurement. Repeated after verifying the list. No Backend chat sent.

| Clip | Tint → movement | Tint → 95% | Back → 95% |
|---|---:|---:|---:|
| cold1 | 36 ms | 199 ms | 187 ms |
| cold2 | 34 ms | 198 ms | 184 ms |
| cold3 | 35 ms | 212 ms | 181 ms |
| cold4 | 16 ms | 205 ms | 182 ms |
| cold5b | 24 ms | 172 ms | 192 ms |

- Independent review found a 52.5 ms gap later in cold4 and cropped
  lettering in these clips. The short-title test then failed at frame 4
  (two lines instead of one). Use the available widths for both anchors
  and reveal additional lines without clipping through glyphs.
- Back commit previously rebuilt four tabs at release. In `swipe.trace`
  that frame cost 35.63 ms, including 18.27 ms recomposing and 11.46 ms
  measuring. Retain the measured bar. The timestamped test initially got
  a stationary 112 px frame. Now it injects 16 px per 16 ms for commit
  and cancel, and infers initial speed from the displayed positions at
  16 and 32 ms accounting for spring acceleration. Android repeats
  positions during dispatch and can leave over 40 ms between MOVE events.
- Sheet tracking initially lagged by a MOVE on each drag. Measuring input
  on the stationary parent avoids discarding a MOVE when the local finger
  and translated sheet moved together. `SheetMotionTest` measures configured
  slop and inverts the spring at 16 and 32 ms for +500 px/s settle,
  +1000 and +1500 px/s dismiss and −1000 px/s return after catching.
  `part1sheet` 25–29, full resolution, y1347 → 1376/1426/1476/1526 for
  50/100/150/200 px finger travel, **21 px slop**. Within 5 px of rest by
  frame 40 (278 ms). Fling y1709 → 1893, then caught and pulled back
  60 px followed by six 80 px steps, exactly. Opening 95% by 274 ms.
- `SpringTest.frameBudgetsAndReversal` sampled press/travel/settle at
  16 ms intervals. t95 112/192/176 ms, peak 1.0 and maximum relative
  error 0.00164% in inferred velocity after reversal. Sampled on the scalar springs. The
  tests alone do not certify every rendered component.
- `load2` used a local loopback fixture with 15 and 900 ms controlled
  delays. 94.0 and 993.3 ms from index request to detail sent. Frames
  1–25 no loader, body at 11. Loader 62–71, delayed body at 72. Header,
  chips and field stable. `keyboard1` 38–39 and 45–46 move the tail and
  composer 190 and 191 sample pixels together with bar and IME. Atrace
  `gfx view wm input` in `ime.trace` shows only one app insets_animation
  callback per InsetsAnimation: ime span. Show 14.620 ms, hide 22.316 ms.
  No intermediate IME positions supplied. The clock test injects nine
  intermediate and end insets and checks the list and field within 1 px.

- The independent replay confirmed `part1cross` 3–16 dismissal in 245 ms,
  118–135 title y98→161 in 299 ms and `part1reverse` 88–105 y161→99
  in 295 ms. No overlapping ink between crossing rows. Protected the
  travelling title from property chips on longer paths. `events1` 22–36
  pushes y453→393 once, 335–339 holds all seven anchors. 68–77 fixed
  prefix red 40, suffix 254→92. 221–226 rolls 53→52. Approval glyphs
  kept their proportions, but the disabled controls faded 3 sample pixels
  before settlement. Preserve pill shapes longer and fade only their
  lettering before clipping. Needs another recording with rebuilt cards.
- #2 went from review to Done and back for crossing evidence (two activity
  entries). No run started. `part1back` used explicit DOWN, eight 80 px
  MOVE steps and UP. Frames 95–109 tracked 80–640 exactly but a 48 ms
  gap at commit and 87 ms on cancel remained. The brief's controlled-time
  velocity test passes, real callbacks and recording still need rechecking.
- `cd android && ./gradlew --max-workers=1 assembleBenchmark testDebugUnitTest lintDebug lintBenchmark assembleDebug --continue`
  passed after the title-width change. A prior Gradle run terminated with
  status 143, reran serially. Formatting with ktfmt Kotlin style, the
  Android UI guard and `git diff --check` passed.
- Updated `improvedback` 46–51 continuous edge swipe x534/594/633/673/742/805
  physical px, frame gaps 14.4–19.1 ms. Separate injected MOVE steps hit
  80–640 px exactly. Last MOVE → movement 50 ms on commit, 70 ms on cancel
  including separate input command latency. Nonzero velocity in both
  directions. Real input-to-photon speed error not measured.
- `titles` another fresh process, 15/270 px at 47 ms, 95% by 179 ms,
  third line intact. `short2` showed the first short title intact but
  15→188 px on the uncached second issue. A new test reproduced two
  copies on the second row. Start the spring from the composition that
  lays out the new pair, never from the composition it replaces.
- `cd android && ./gradlew --max-workers=1 testDebugUnitTest lintDebug assembleDebug --continue`
  rerun after the second-row and approval changes. 33 tests. The first
  second-row fix removed the duplicate but did not start the animation.
  Reading the pair in composition fixed the missed invalidation. Initial
  repository check reached Playwright and reported port 43276 occupied.
  Retrying with 43176. The full final gate and table supersede this
  intermediate checkpoint. Global rendered limits remain unverified.

## Pre-release review fixes · fix/review

Merged into main on 2026-12-28. On the merged tree 412 Rust, 52 Android
(with the live flow) and six integration tests passed. Two problems showed
up while other work ran on the machine. `akaito pair --stdin` exited 1 in
several integration tests in two runs. Explained: a Codex sandbox with
/var/tmp as a writable root leaves an empty /var/tmp/.git while a command
runs, and the CLI then correctly refuses a data directory below it. Use a
TMPDIR that no sandbox can write, such as $XDG_RUNTIME_DIR.
**Not explained yet:** setup.spec.ts "retrying a rename" failed once in the
full browser run (146 of 147 passed) and once in 12 repeats. A later full
run passed all 147.

Using scripted peers and fake runs only. Each Rust change runs Cargo fmt,
Clippy with warnings denied and the affected locked tests. No native
client changes or live model checks.

- #1 reproduced an accept after cancellation with the adapter queue held.
  Fence Stop before journaling it and serialize revocation with each
  nonblocking, atomic grant write. Keep the result of an earlier write.
  `cargo test --locked -p akaito-daemon --lib --test codex --test runner --test driver`
  passed, including both orders.
- #2 reproduced a disconnected worker, a stale inbox and a blocked queue.
  Wire envelope v2 carries an ordered withdrawal. Both stores keep the
  human decision separate from any native receipt. Reconnect uses the
  withdrawal sequence to match the server cursor. The web history shows
  the withdrawal in both languages.
  `cargo test --locked -p akaito-protocol`, daemon driver, journal, runner,
  Codex, link and store tests, server daemon suites and HTTP tests and
  `bun run test approvals.spec.ts client.spec.ts data.spec.ts labels.spec.ts threads.spec.ts`
  cover replay, the next approval, input and start, and stale controls.
- #4 reproduced a false unknown on a lost continuation reply. Capture
  idle readiness before revocation on the same sync page. An owner lost
  on restart still reserves the checkout. Both cases passed with
  `cargo test --locked -p akaito-daemon --test driver --test journal`.
- #3 confirmed that direct MCP comments reached dispatch unchanged.
  One filter handles agent text, summaries and local tool checks. Unsafe
  commands are declined and unsafe comments get a bilingual retry hint.
  `cargo test --locked -p akaito-daemon --test codex --test mcp --test fake`
  passed 60 tests. One earlier elicitation timeout passed 12 repeats.
- #5 a second process on the same port invalidated the live daemon.
  Bind first and hold a data directory lock across the lifetime of
  upgraded sockets. Same-port and alternate-port launches now fail
  without interrupting polling. `cargo test --locked -p akaito-server
  --lib --test daemon_link --test http` passed.
- #6 reproduced failure after pinning with no receipt and with an empty
  private receipt. On explicit Continue, reuse that base only before the
  one-way Git creation claim and after checking all paths. Older pinned
  checkouts have no proof that creation never started, so the upgrade
  treats them as claimed. `cargo test --locked -p akaito-daemon --test git
  --test store --test runner` passed, including missing and partial work.
- #7 reproduced a mention starting a worker after Stop. Thread comments
  keep their no-start and no-delivery intent through polling and retries.
  Explain that later turns may see the history. Server tests daemon_queue,
  product_contract, product_issues and product_scope passed along with
  `bun run test threads.spec.ts client.spec.ts data.spec.ts`.
- #6 independent review found that SQLite could replace a NULL claim
  with its default. A regression failed on UPDATE OR REPLACE. Use IS NOT
  to preserve the claim. `cargo test --locked -p akaito-daemon --test git --test store` passed.
- #8 reproduced stale replacement, closure and settings writes. The web
  sends the reviewed values. The server checks them under the writer
  lock after replay lookup. General actions remain available.
  `cargo test --locked -p akaito-server --test daemon_queue --test product_contract --test product_issues --test product_scope --test product_departments`
  and `bun run test approvals.spec.ts client.spec.ts dialogs.spec.ts setup.spec.ts` passed.
- #9 reproduced a lost draft and changed retry key on a temporary 503.
  Hide and pause until the same membership is verified. Discard on
  identity loss or malformed data. Format, lint, typecheck and
  `bun run test entry.spec.ts workspace.spec.ts data.spec.ts threads.spec.ts` passed.
- #10 `./scripts/check-release.js` rejected the old tag-only release
  condition. The new push-and-tag guard passed that check, actionlint,
  Prettier, oxlint and `sh -n scripts/check`. No workflow dispatched.
- #12 the CLI initially rejected stdin and setup placed the code in
  argv. Default examples and test drivers now use bounded --stdin.
  Keep positional support for compatibility. `cargo test --locked -p akaito-daemon --test cli`,
  `bun run test setup.spec.ts -g 'welcome|pairing'` and six fake
  integrations passed. The live harness was typechecked only.
- #13 inactive workspaces retained expired codes. Index expiry and
  unused codes and remove up to 64 oldest expired rows per issuance.
  Preserve unexpired digests. `cargo test --locked -p akaito-server --test http --test daemon_schema --test daemon_machines` passed.
- #14 reproduced numeric overflow and a stuck progress cursor. Send
  counts above the JS safe range as canonical decimal strings. Reject
  malformed and out-of-range values. `cargo test --locked -p akaito-server --test daemon_convert --test daemon_contract --test http` and
  `bun run test data.spec.ts client.spec.ts setup.spec.ts` passed.
- Worker attribution failed on an intentionally wrong author and run
  trailer. The fake worker now follows the actual prompt in a disposable
  worktree. Check the commit object against the local identity and all
  three UUIDs. `cargo test --locked -p akaito-daemon --lib --test runner --test runtime_contract`
  passed. This does not establish live model behavior.
- The old race test passed with the write notification removed. Under
  the same mutation the new write-only case failed and coalescing still
  passed. Restored the notification. `bun run test data.spec.ts` passed.
- Independent review requested wiring and reconnect checks. Disconnecting
  the adapter context from its owner failed the new assertion. Restored
  the link and exercised Stop, revoked authority and both sides of a
  lost withdrawal acknowledgement. `cargo test --locked -p akaito-daemon --lib --test driver --test codex --test runner` passed.
- #2 follow-up. A full native stdin blocked withdrawal, and a split
  resolution yielded a false accept. Prioritize complete or partial
  incoming frames and revalidate before the atomic decision write.
  `cargo test --locked -p akaito-daemon --lib --test driver --test codex --test runner`
  passed. Independent review found no further blocker. Codex only
  supplies an ID, so a resolution first observable after the write
  remains indistinguishable from its confirmation.
- Three scripted negative controls previously passed with buffered text,
  a denied file write or cancellation before execution. All three now
  fail. A disposable local sleep held and released the expected lock.
  `cargo test --locked -p akaito-daemon --test codex` passed, including a
  delta read before item completion. Web format, lint and typecheck
  passed. The opt-in real Codex test was **not run** by instruction.
- The schema allowed two active home runs across runtime sessions.
  Added a partial unique index that includes unknown ownership. A
  populated upgrade from migration 9 preserves historical sessions,
  message targets and integrity. `cargo test --locked -p akaito-server --test product_schema --test daemon_schema --test product_runs --test product_departments --test daemon_queue --test daemon_events` passed.
- A missing target and a deferred cross-conversation target both
  succeeded before migration 11. Check deliveries on writes to the
  message, run or session. Keep the deferred foreign key for either
  insertion order. Valid populated upgrades and integrity checks passed
  with `cargo test --locked -p akaito-server --test product_schema --test daemon_events --test daemon_schema --test product_issues --test daemon_queue --test product_views --test product_runs`.

### Review gate

**Passed, exit 0.** With a private `TMPDIR` from `mktemp -d /tmp/ak.XXXX`,
`CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=3 AKAITO_TEST_PORT=43276 ./scripts/check`
passed formatting, lint, builds, 412 Rust tests, 147 web tests and 6
fake integrations. The direct rerun held the same exclusive Cargo lock.
`git diff --check` and `bash -n` on the Bash examples in both READMEs
and the daemon guide passed.

- The first `./scripts/check` stopped on a scripted-peer timeout in
  `preserves_terminal_status_and_answer_without_native_error_details`.
  Eight isolated repeats passed. Limited Rust test concurrency to three
  for this shared machine. No deadlines changed or tests excluded.
- The next run reached the final integration summary with every suite
  passing. A zsh wrapper then failed while recording the exit status.
- The independent reviewer checked approvals, cancellation, continuation
  recovery and checkout claims. The extra claim and partial-frame cases
  above cover the issues raised in review.
- Q7 proposes retention rules for #11. Q8 leaves bundled notices for the
  owner. No retention, packaging identity or
  history changes. The native clients, real Codex, publishing and the
  separate notices inventory are outside this verification.

## Android motion · 2026-12-27 · partial

- S10 benchmark (release settings, debug signature, same ID), Backend #2.
  Two warm-ups then six cycles per run, no package compile. Baseline
  44/244 (18.03%, 89 ms), 43/255 (16.86%, 73 ms), 42/260 (16.15%, 69 ms).
  Median **16.86%, 73 ms**. Computed from the three summaries because
  framestats repeated each summary twice and skewed the script output.
  scripts/android-motion now uses plain gfxinfo for a single summary.
- cd android && ./gradlew assembleBenchmark lintDebug testDebugUnitTest passed.

- atrace gfx view input dalvik, main thread, warm #2. Opening frame 56.7 ms
  (16.8 ms recompose, 31.5 ms measure/layout), Back 61.3 ms (41.8 ms
  measure/layout). Keep a measured page pair and freeze board grouping until
  the shared title returns. Frame tests initially found duplicate titles.
  ./gradlew testDebugUnitTest lintDebug assembleBenchmark passed (11 tests).
- ./gradlew testDebugUnitTest lintDebug assembleBenchmark --continue passed
  (20 tests). New clock tests first caught a 54.3 px sheet response to 50 px,
  a 90 px chat jump, restarted suffix opacity, instant digits and loader,
  a 48 px IME jump and approval growth from 147 to 154 before collapse.
  Independent S10 replay found the approval still clips controls early.
  Debug specimen --ez motion true uses synthetic events with writes disabled.
- Independent review caught a 153 px approval insertion jump. Added a failing
  arrival test, expanded the card in the tail, anchored outgoing controls at
  the bottom and changed the countdown to roll. Menu now clips to an actual
  rounded outline. ./gradlew testDebugUnitTest assembleDebug lintDebug
  assembleBenchmark --continue passed (21 tests).
- Strengthened the title test to check every one of the first five frames.
  It reproduced two titles. Placing the outgoing and incoming page offscreen
  gives the transition both bounds on first movement. Read IME in measure.
  ./gradlew testDebugUnitTest lintDebug assembleBenchmark --continue passed.
- First cold tap showed chat for 82 ms. A new test reproduced the title at
  x=410 on a 360 px board. Read current page roles inside the layer.
  Drive both approval regions and tint from the same spring, including the
  outgoing controls. ./gradlew assembleDebug testDebugUnitTest lintDebug
  assembleBenchmark --continue passed (22 tests, including 14 motion).

### Acceptance evidence · S10, Android 15, 60 Hz

- `scripts/android-motion 400 430` on f02f815, two warm-ups before each
  six-cycle sample. **Pass** for the 12% / 73 ms ceiling. Runs were 23/250
  (9.20%, 34 ms), 24/252 (9.52%, 31 ms), 23/252 (9.13%, 29 ms). Medians
  **9.20%, 31 ms**, above the 5% stretch target for jank. Linear 1.113.0
  reference in DESIGN.md is 12.07%, 73 ms. No AOT compile command.
- `adb -d shell atrace --async_start -b 16384 -a dev.akaito gfx view input dalvik`
  and corresponding `--async_stop` around tap and Back. Final warm main-thread
  doFrame maxima 11.8 ms opening and 17.2 ms closing in this sample.
- Debug-only specimen `--ei rows 500`, gfxinfo reset, twice
  `adb -d shell input swipe 530 1880 530 480 420`, then gfxinfo. Initial
  12/226 (5.31%, p95 36 ms), updated 8/231 (3.46%, p95 32 ms). Latest
  sample passes 5%, limited to two swipes. No release fixture.
- Each row names a MotionTest clock test and independent review of consecutive
  frames in ignored `.akaito/` directories. Frame indices start at 1. Positions
  in the extracted JPEGs are quarter-size (270×570), timing uses the original
  MP4 timestamps. Recordings were removed from the phone. `events3` and
  `counts` use local debug fixtures, other Akaito clips below use benchmark.
  Timing relative to the first visible press cannot prove tap-to-frame latency.
  Tests first exposed missing behavior or failed on missing nodes. The initial
  Back test missed its header and the first press capture timed out, so those
  initial failures alone do not establish the original motion.

| Interaction | Result | Clock and S10 evidence |
|---|---|---|
| Open and close an issue | Fail | sharedTitle, coldOpenKeepsBoard. finalpages 2–8 cold 99 ms to displacement and 195 ms to 95% from tint, 39–52 warm 40/217 ms, key Back 18–31 212 ms. Single title, but 83 ms cold hold and first moving frame already 161/270 px across. |
| Back gesture | Fail | backTracksDistance, 36/72/108 px within 1 px and cancel. abort 25–30 tracked 120/200/340 px exactly and returned within 5% in 221 ms on CANCEL. cancel 31–33 held 65 ms before commit. Release velocity unproved. |
| Press | Pass | rowTint shows tint by frame 2 (32 ms), unchanged width, spring release. pages 2–11 row red channel 253→233 in ~101 ms without shrinking. |
| Sheet | Fail | sheetTracksAndCanBeCaught, 50 px drag within 1 px, caught 48 ms after release. sheet 73–83 within 9 px of target by 221 ms. catch 23–42 showed 292/330 px and 37 ms stationary. Touch slop or sampling may account for the gap. Could not demonstrate catching a fast fling or 10% velocity continuity. |
| Bottom bar | Pass | selectionAndMenu at 80 ms. retest 25–39 one sliding shape, 57–70 and 89–104 rounded expansion and return. Aligned icon columns, removed choice arrows on worker and repository. |
| Row after status change | Pass | regroup at 320/384 ms plus refresh. sheet 136–153 y99→162 in ~300 ms once, restore 84–102 reverse once. Crossing rows overlap briefly. |
| New message | Pass | arrival at 64 ms and history anchor at 80 ms. events3 27–41 y452→393, one push. Seven history anchors stationary 337–345, new tail seen at 355. |
| Streaming text | Pass | stream at 64 ms and 32 ms into next update. events3 72–95 only suffix fades. Earlier events 79–90 prefix minimum R40, suffix R175→68. |
| Run and approval cards | Pass | approvalArrival and approval, 64/96 ms and four more frames. events3 241–248 controls shrink through settlement at y248, no overlap, compressed lettering at 244–247. Run changes 252–266. |
| Counts, status and icons | Pass | digits at 64 ms in each direction. counts 3–8 and 32–37 roll 3→0→3. events3 229–233 countdown 53→52, 252–266 status swap and chevron rotation. |
| Loading | Not verified | loading absent at 96 ms, present by 224 ms. events3 long load header stable, loader at 224 ms and gone by 1494 ms. No timed sub-150 ms phone response or arbitrary late body evidence. |
| Keyboard | Not verified | keyboard checks nine insets between 0 and 180 px within 1 px. retest 10–11 and 19–20 IME, composer and bar change together without a later jump. No intermediate IME frames captured. |

Global 10% velocity continuity, 2% overshoot and the 1 dp limit across all
controls remain unverified. Korean 1.6× empty list with animator scale zero
and English dark controls spot-checked. Restored font 1.0 and unset scale.
No full reduced-motion recording. Linear opening and edge gesture compared
in `linear`. Cold launch smoothness, crossing row readability, approval text
compression and gesture release remain concerns despite the warmed-up results.

### Final checks

- `cd android && TMPDIR=$(mktemp -d /tmp/a.XXXX) ../scripts/native-flow ./gradlew --max-workers=1 lintDebug lintBenchmark testDebugUnitTest assembleDebug assembleBenchmark --continue`
  passed, warnings only. 23 tests including LiveTest, 14 motion tests and
  backClosesTheMenuBeforeLeavingTheScreen. `./gradlew --stop` found no daemons.
- `adb -d install -r android/build/outputs/apk/benchmark/akaito-benchmark.apk`
  succeeded, no DEBUGGABLE flag. Signed in through MAIN/LAUNCHER. Backend #2
  moved to Done and back to review for evidence, leaving two activity events.
  Left the issue list open. No Backend message or worker start.
- `AKAITO_TEST_PORT=43176 TMPDIR=$(mktemp -d /tmp/ak.XXXX) RUST_TEST_THREADS=3 CARGO_BUILD_JOBS=2 ./scripts/check`
  passed 385 Rust, 140 browser and six integration tests. Earlier runs
  timed out at web/tests/approvals.spec.ts:64 (139/140), exited 143 during
  the browser suite, then encountered occupied port 4176. Used the test
  runner's alternative port setting. No test changes between runs.

## Android · stage one · 2026-12-27

- Debug specimen (no account or server required) opens with
  `~/Android/Sdk/platform-tools/adb -d shell am start -n dev.akaito/.SpecimenActivity`.
  Optional extras are `--es language en` or `--es language ko`, `--ez dark true`,
  and `--ei rows 0` or `--ei rows 500` for the list fixtures. Back exits.
  Tap the status chip for choices, type to enable Send, hold controls for
  press feedback and use the bottom bar for selection, counts and expansion.
  Only src/debug registers or compiles this activity.
- Compared Linear’s list, pressed row, detail, status choices, expanded bar
  and edge swipe on the S10. Kept Akaito’s actor marks, worker/status line,
  restrained red/amber roles and original icons. The extra metadata makes
  the list taller than Linear’s. No borrowed assets or video.
- Checked Korean on device, English in the specimen and Robolectric screens,
  light and dark, long title, keyboard, drag dismissal, status and review
  count, 1.6× system font and animator duration scale zero. Restored light,
  font 1.0 and the unset duration scale. No Backend message or worker start.
- Final debug APK installed with `adb -d install -r android/build/outputs/apk/debug/akaito-debug.apk`.
  Reopened using MAIN and LAUNCHER, signed in, verified an immediate Back
  during opening, then left the department issue list visible. Final
  native-flow command below passed all eight tests, lint (warnings only)
  and assembleDebug. `cd android && ./gradlew --stop` reported no daemons.
- S10 debug, `adb -d shell dumpsys gfxinfo dev.akaito reset` before each
  sample, then `adb -d shell dumpsys gfxinfo dev.akaito framestats`.
  Two swipes over 500 local specimen rows gave 10/155 janky frames, median
  13 ms, p95 38 ms. Opening the long issue on the server gave 5/19 janky,
  median 9 ms, p95 77 ms. Reopening gave 4/20, median 10 ms, p95 93 ms.
  Small samples. Opening still hitches more than Linear. No release timing,
  large remote workspace or tactile assessment. Owner phone review pending.

- Enabled Android 15 predictive callbacks explicitly after a mid-gesture
  screenshot showed only the system arrow. A second swipe showed both pages
  tracking the gesture. Kept a platform dialog for isolation, with shared
  spring travel for the sheet and drag settling. Tightened row spacing and
  raised the department heading after side-by-side phone checks.
- `cd android && TMPDIR=$(mktemp -d /tmp/a.XXXX) ../scripts/native-flow ./gradlew lintDebug testDebugUnitTest assembleDebug --continue`
  passed including the live fake daemon. /var/tmp was read-only. A short
  private temp directory outside Git worked here.
- `TMPDIR=$(mktemp -d /tmp/ak.XXXX) RUST_TEST_THREADS=2 CARGO_BUILD_JOBS=3 ./scripts/check`
  passed 385 Rust, 140 browser and six live integration tests. First invocation
  exited 143 during browser tests. No tests changed for the rerun. Temporary
  copies with Material, dp, sp, Color.Red and spring each failed the guard.

- Board, inbox and issue now use shared parts. Navigation exposes the existing
  back target for predictive back. Account and workspace actions, departments
  and All issues are under the bottom bar’s expand control. No protocol changes.
- Rebuilt screens passed `cd android && ./gradlew lintDebug testDebugUnitTest assembleDebug --continue`
  including Korean 1.8× text and empty to 500 rows. S10 opened the new issue,
  showed its full title, changed status to review and kept the field above the IME.
- `./scripts/check-android-ui` runs from `./scripts/check` on the three migrated files.

- Shared controls, original stroked vectors, five text styles, six spacing steps,
  three radii and light/dark roles in dev.akaito.ui. Compose springs retarget
  on press and placement. No new app dependencies.
- Foundation passed `cd android && ./gradlew lintDebug testDebugUnitTest assembleDebug --continue`
  after ktfmt 0.58 --kotlinlang-style and git diff --check.

## Current milestone · native clients · gates passed

Shared contract in docs/native.md, motion in design/DESIGN.md. The existing
Pyratite password flow and cursor reads cover both clients. At that gate both apps kept sessions in memory. Separate desktop Cargo package keeps the CLI and
server build independent of window libraries. Both apps merged. Both READMEs
have commands. No open native blocker. Q6 remains separate.

- On merged 0a7a3dd the unchanged `RUST_TEST_THREADS=2 CARGO_BUILD_JOBS=4 ./scripts/check`
  passed 385 Rust, 140 browser and six live integration tests with no skips,
  using a fresh private TMPDIR under /tmp. The first run hit the existing
  ten-second daemon steering flood test timeout. Reducing Rust test
  concurrency for the full rerun kept every test and deadline intact.
  The cause of the initial timeout is unconfirmed.

- Shared contract b1c2192. GPUI 0.3 and gpui-component 1.1 compile on Linux.
- Native fixture f658b34 passed. From .worktrees/fixture before merging,
  `AKAITO_TEST_SERVER=../../target/debug/akaito-server AKAITO_TEST_DAEMON=../../target/debug/akaito AKAITO_WEB_DIR=../../web/dist scripts/native-flow --self-test`
  checked password rejection, account isolation, a scripted fake run,
  approval, stop, continuation and attribution. A no-op client failed as
  intended. Both native API clients have now passed the flow.
- Desktop 04dd8eb ran `scripts/native-flow cargo run --manifest-path desktop/Cargo.toml --locked --example native_flow`.
  Android ran `(cd android && ../scripts/native-flow ./gradlew testDebugUnitTest)`.
- Android 50e78ca and 67598a4 merged. From android/ the final command
  `../scripts/native-flow ./gradlew clean lintDebug testDebugUnitTest assembleDebug --continue`
  passed all six JVM tests with zero skipped, including Robolectric renders,
  navigation, drafts, approval expiry in Korean and the live API flow.
  Inspected light and dark sign-in, chat, board, issue and inbox.
  `(cd android && ./gradlew assembleDebug)` passed in a clean detached
  worktree at 52e77a0 with cached dependencies. The debug APK under
  android/build/outputs/apk/debug/ passed `apksigner verify --verbose` (v2).
  SDK 36.1, Build Tools 36.1.0, JDK 21. No SDK changes. No device or emulator.

- Desktop 04dd8eb, 7cebb58 and dd4f757 merged. From desktop/ passed
  `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo test --locked` (seven) and `cargo build --locked`. The final
  `scripts/native-flow cargo run --manifest-path desktop/Cargo.toml --locked --example native_flow`
  also tested install, pairing, start and revocation of a separate CLI
  using AKAITO_TEST_DAEMON pointing to the main build.
  `cargo build --locked --manifest-path desktop/Cargo.toml` passed from
  a clean worktree at 0a7a3dd with the shared Cargo target and
  CARGO_PROFILE_DEV_DEBUG=0. Opened and closed on Wayland. Drove sign-in,
  chat, opening the issue, approval, Stop and Continue through GPUI under
  Xvfb. Fixed Enter handling and header targets. Inspected light and dark
  chat, issues, approval and machines. GNOME motion preference is read at
  startup. Other environments have an in-app toggle. Both apps use system
  fonts for native text input and fallback.

### For the owner to check

- On Linux, check Korean font fallback and long histories in narrow panes.
- On a phone, check the keyboard, system insets, Back and reduced motion.

## Previous milestone · v1 passed, CLI releases

M0–M5 and M7 passed. The owner removed M6. The Claude runtime is blocked:
the official documents do not clearly permit using the existing login. See
[Q6](QUESTIONS.md#q6--claude-code-login-permission-checked-not-clearly-permitted).
No Claude login was used.

On 2026-12-27 the owner chose Apache-2.0 and a public repository, and set
the order to CLI releases, the Compose app for Android, then GPUI.
Later that day the owner asked for both apps to be built side by side.
A `v*` tag runs `.github/workflows/release.yml`, which tests the daemon and
publishes static Linux binaries, Debian and Arch packages and an install
script for x86-64 and ARM64. `scripts/test-install` runs the installer in
clean Debian, Ubuntu, Arch and Fedora containers before publishing.

## M7 handoff · passed

- Built `c70cc20` in a clean local clone with empty dependency caches via
  `(cd web && bun install --frozen-lockfile && bun run build) && cargo build --workspace --locked`.
  The [README](README.md) setup worked through registration, pairing,
  simulated chat and issue runs, Continue, Stop, revocation and restart.
  Both [English](README.md) and [Korean](README.ko.md) cover limitations.
- The first gate caught a test pressing Enter before the picker restored
  focus. `afb7318` checks keyboard focus before opening the workspace.
  In that clone, `./scripts/check` passed 385 Rust, 140 browser and six
  live integration tests with no skips. The real Codex proof is in M5.

## M5 real Codex · passed

[Q2, Q4 and Q5](QUESTIONS.md) cover the real check.

- Generated the 0.180.0 reference with
  `codex app-server generate-json-schema --out schema`. Require scoped
  writes, manual review and only the role's Akaito tools. The adapter
  disables inherited MCP servers per thread and checks the inventory.
- Codex requested individual MCP confirmations. Route them to the owner.
  A worker disconnect before turn start kept its reservation. Continue
  exposed a saved usage snapshot before the next turn. Ignore it only
  during initial resume and keep active turn checks strict.
- On `4a48989`, the [real M5 check](docs/codex.md#m5-proof) passed with
  `AKAITO_LIVE_CODEX=1 bun run playwright test --config playwright.codex.config.ts`.
  Verified coordinator creation and Start, streaming, both edits on the
  same worker and branch, native resume, command denial, confirmed
  cancellation, linked notices, retained owner edits and revocation.
  All disposable fixtures were cleaned. `./scripts/check` passed
  385 Rust, 140 browser and six live integration tests with no skips.

## M4 failure matrix · passed

`./scripts/check` on `cbe2242` passed 349 Rust tests, 140 browser tests
and six live integrations with no skips. `c725c7d` covers dropped replies,
duplicate delivery, cursor replay and journal recovery. `fcef424` covers
server restart, offline cancellation and retained edits after daemon death.
These checks used the fake and POSIX process signals.

## M3 browser and fake runtime

**Started 2026-12-26 at 04:32 UTC.** M0 through M2 passed. No open
owner questions. M5 and M6 still need the real checks under Q2.

### Plan

1. Review the published Charlotte components, authenticated API and
   screenshot strategy independently. `m3_labs_plan`, `m3_data_plan`
   and `m3_test_plan` completed the read-only investigations.
2. Settle and commit the web API types, navigation, shared UI contracts,
   Charlotte dependencies and test fixtures before building on them.
   Keep workspace and identity checks at every boundary. Preserve
   drafts and scroll within a department, clear both on owner change.
3. Implement the seven screens using the supplied layout. Verify each
   independent change in a separate worktree on a `codex/` branch.
   Review the real screens against the reference. Cover keyboard,
   reduced motion, long names, translated copy and all required states.
4. Run a browser against the actual server and scripted daemon. Keep
   chat usable while an issue runs, inspect progress, answer an approval,
   stop and continue, then follow the linked completion notice.
5. Compare all seven screens at 1440, 1000 and 390 px in English and
   Korean, light and dark. Correct discrepancies, rerun the live slice
   and run the full gate on main before starting M4.

### Browser decisions

- Keep the account and workspace chooser at the root. Add an explicit
  Open workspace action. A deep link carries the workspace ID and, on
  issue pages, both department and issue IDs. Recheck membership on
  focus, keeping same-owner drafts and scroll. Clear the workspace on
  sign-out or a different account.
- Show a pairing code only following an explicit request. Creating one
  invalidates earlier codes. Keep it in memory. Always include the server
  origin and show `akaito run` after registration.
  The static layout omits the foreground command, which is needed for
  the connection and repository advertisement.
- The sample labels, agents and commands in the layout are examples.
  Use actual department names and issue numbers, advertised runtimes,
  recorded actor IDs and approval summaries as plain text. Role and
  opener labels take precedence over shorter examples in the layout.
  Human decisions always require explicit action.
- `m3_web_deps` delivered the published dependencies and independent
  test ports in `acc5589`. `review_m3_deps` cleared the diff. I checked 13
  required component and hook exports with Vite, including all three
  published Labs subpaths. I verified default, boundary and invalid
  ports, rejection of an occupied port and loopback-only sandboxed
  browser configuration. I ran the web checks with
  `AKAITO_TEST_PORT=4182 bun run test`. All 32 browser tests passed.
- `m3_contract` supplied browser types and hash navigation.
  `review_m3_contract` cleared the diff. We always submit all five
  settings, even on creation where two are optional. My first browser
  check overlapped another Vite build in the same worktree. It passed
  34 tests and failed one at navigation to the local preview. Keep
  each worktree's build and preview runs sequential. On the final
  revision `9fdf57a` I ran `cd web && bun install --frozen-lockfile && bun run format:check && bun run lint && bun run build && bun run test`
  and `bun run test --repeat-each=10 --workers=2 -g 'hides both identities'`.
  All 35 tests and all 30 repeated identity cases passed.
- I examined the server's live thread and event responses during a
  two-turn scripted attempt. System notices have an empty body. Use
  the linked issue and original run for historical names and outcomes.
  Use only confirmed delivery as evidence that a worker received text.

### Independent work after the contract

The integrated browser contract at `4e17996` passed the web checks,
including all 35 browser tests. The next three independent worktrees
start here.

- `m3_client` owns the workspace-scoped API, data loading and mutation
  hooks. Bound reads and event retention. Key actions by intent, check
  identity on response and clear old state on changes of ownership.
- `m3_marks` owns the actor and status marks, issue card, common
  typography, time and role labels, and the shared page controls.
- `m3_scene` owns the deterministic authenticated layout fixture and
  Playwright comparison helpers. The reference has English samples only.
  Keep that reference unchanged when checking Korean.
- Commit and review these interfaces before authors use them in
  parallel screens. No two writers share files.

I measured the original layout in Chromium at widths of 1440, 1181,
1180, 1000, 821, 820 and 390 px. At 1440 the home columns measure
248, 852 and 340 px. Opening an issue gives 248, 477 and 715 px.
At 1000 the home measures 248, 462 and 290 px. The issue replaces
chat at 1180 and below. Use the drawer through 820. The mockup's
mobile composer, run summary, notice links, inbox rows and settings
inputs can measure less than 44 px. Follow the minimum touch target
rule from DESIGN.md. Count admitted runs awaiting approval per the
server even where the example counter is smaller.

### Browser integration checks

I used sandboxed Chromium, a disposable local account, the built server
and a paired CLI running the scripted fake. I bundled the worktree's
client in memory using Vite. These checks exercised the client and hooks
directly. The full screen flow is still pending.

- Verified 54 issues and 56 messages across independent cursors. The
  older activity page did not repeat records. A Korean name following a
  supplementary Unicode character resolved to the new coordinator name
  on rename. Seven owner actions produced the expected typed receipts.
- Tested a grant, daemon acknowledgement, review, linked result, fresh
  worker assignment and denial. A separate React harness checked live
  lists, both thread details and queued delivery. Pausing for ownership
  verification blocked new writes. The following attempt showed history
  loss and retained its worker. Stopping it produced a second notice.
- I found that a large issue list could block the entire workspace and
  that some completed run histories could stop loading after a tab was
  hidden. The author is correcting both. Keep a bound and show partial
  counts as lower bounds. Resume pending reads on return to a visible tab.
- The scene fixture passed my web checks on port 4187, 42 tests. It
  uses the English reference as a self-check for the comparison tool,
  separate from the pending comparison of real product screens.
  `review_m3_scene` confirmed corrections to a live worker comment
  receipt, issue status timestamps and the activity history. All 42
  passed again. The fixture is on main at `10aa8f7`.
- I repeated the three client checks against the revised hooks. All
  passed. My `AKAITO_TEST_PORT=4187 bun run test` in `m3-client`
  passed 50 tests including the new hidden-tab coverage. Full review
  by `review_m3_client` is in progress.
- The first shared component screenshots match the card geometry at
  1000 and 390 px. The bundled Pretendard changes some line wraps
  relative to the standalone layout's fallback font. Issue codes are
  display labels derived from the department name and issue number.
  The example Backend is BA, and Web is WEB. Different departments can
  have the same abbreviation. Use UUIDs for navigation, include the
  full department in accessible labels and disambiguate visible duplicates.
- `review_m3_marks` and I verified the corrected calendar dates and
  numbered worker names. I ran the web checks on port 4188 with
  `node test-results/marks/check.mjs --full` in the component worktree.
  All 44 tests passed. The local component harness produced 82 captures.
  At 209 px the action wraps below the intact worker name. I checked
  both numbered suffixes and compared the board with the reference.
  The merged web checks on port 4187 passed 51 tests. The issue detail
  must always visibly identify the opener and initiating human. Compact
  links follow the mockup, including opener information for screen readers.
- I reproduced `review_m3_client`'s account-switch finding against two
  actual disposable accounts. Without a focus event, a new session gets
  404 on the old workspace. A head collection 404 now ends access and
  the same check passed. The reviewer found an additional case when
  a cookie changes between pages of a machine's repositories. The author
  is fixing index polling and a timing failure in the older-pages test.
  The latter observed six reads instead of five under load.
- The client reviewer cleared both fixes. I ran the web checks on port
  4189, then `bun run test tests/data.spec.ts --repeat-each=8 --workers=4`
  on the same port. All 53 tests and 64 repetitions passed. The four
  browser checks with real accounts passed again. In an additional
  check I registered 51 disposable repositories on one daemon. The first
  attempt switched accounts while the detail was also polling. It got
  401 during sign-out, ending the session early. With just the index
  mounted I switched after the first machine page. Both repository reads
  returned 404. The next departments poll returned 404 and the old
  workspace closed with the correct account-change signal.

### Screen integration plan

I ran the merged client and shared UI through the web checks with
`AKAITO_TEST_PORT=4187 bun run test`. All 69 tests passed.

Use the [browser](docs/browser.md), [data](docs/browser-data.md) and
[UI](docs/browser-ui.md) contracts. These three independent changes all
consume the same committed types. Verify them in isolation against the
scene fixture before integrating them into the account entry point.

- `m3_shell` owns the sidebar, workspace menu, drawer and page frame
  in `product/shell.tsx` and scoped CSS. Under the provider,
  `Shell` takes the current `route`, `account`, `onSignOut` and a
  `children(route, onMenu)` renderer. The shell resolves Open workspace,
  handles index states and supplies the same menu control to each page.
- `m3_setup` owns the welcome, machines, new department and department
  settings views in `product/setup.tsx` and scoped CSS. `Setup` takes
  `route` and `onMenu`. Key settings forms by department, leave drafts
  intact during polling and use only advertised repository and runtime IDs.
- `m3_run` owns progress and approval controls in `product/run.tsx`
  and scoped CSS. `RunProgress` takes the `run` and its `progress` from
  `useRun`. `ApprovalCard` takes the `approval` and matching `actor`.
  Keep human approval separate from daemon acknowledgement and render
  runtime data only as text. Show pending decisions outside the collapsible
  progress area. Include the history warning on a new session.

Next connect the verified account, complete the department, list and issue
pages, then run the browser flow and visual matrix. The bundle-size advisory
from the original sign-in build is still present.

The three screen authors are working independently from `10ce9ac`. I
verified the disposable, local Vite entry and the scene fixture with
`cd web && AKAITO_TEST_PORT=4190 bun run playwright test --config test-results/proof.config.ts`.
This checks the test mount. Its results do not count as screen coverage.
Charlotte's approval control fixes the two button variants and has a
shared disabled property. Use the design's custom card option for
per-choice retry behavior, countdown and a single primary action.

I rehearsed the live slice through the owner API, using a paired CLI
with a temporary `AKAITO_FAKE_SCRIPT`. The coordinator opened and started
one issue. I sent another chat and got its response while the worker was
waiting for a decision. I posted a comment, allowed once and waited for
a text delta. Stop returned `canceling` immediately. A 2,350 ms scripted
delay produced a confirmed `canceled` at 2.41 s with the issue still in
progress. Continue kept the worker, reported history loss and requested
review. The home thread had exactly two attempts and two linked notices.

An unacknowledged human comment still has `delivery: queued` on its
original canceled run. The next attempt includes recent messages in
context. The old attempt cannot confirm receipt. Label this unconfirmed
when its target ends. Do not say a worker is still about to see it.
The actual browser interaction test is pending.

I measured the sign-in JavaScript in an in-memory Vite build. Loading
the workspace picker after sign-in lowered the initial bundle from
522.5 kB to 422.0 kB. Keep that split when connecting the entry point.

I reproduced a layout diagnostic on the real 1 px screen-reader labels
and Radix's hidden form mirror in the issue card and repository picker.
`m3-layout` has a small test-only integration change. It excludes
fully clipped text and the non-tabbable native mirror. Tests still
report a clipped button, a one-pixel focusable select, visible overflow,
CSS animation and script-driven movement. I saw the regression fail
before the change. The 69 web tests passed on port 4186 afterward.
I also verified the accessible issue link names and selecting an option
with the keyboard on mobile. Review pending.

I ran the isolated setup entry with Chromium, the actual server and
the foreground CLI. I started at the normal account form. I verified
the displayed origin, an explicit code, replay rejection and clearing
the code before the CLI first connected. I registered a disposable
repository and ran the daemon. After it came online I created the first
department, renamed it, cleared a Korean coordinator override, changed
the limit, canceled a revocation and then confirmed it. The daemon
exited and the dirty source checkout stayed intact. This check used
the isolated setup page in place of the final navigation.

### First screen reviews

- `review_m3_layout` cleared the layout diagnostic in `199ffcc`. I
  verified that dropping either the ARIA or tab-order safeguard on the
  hidden form mirror would now fail the regression. All 69 simulated
  cases plus my isolated keyboard and screen-reader check passed again.
- `review_m3_setup` caught two problems in the first implementation.
  Omitting the origin for localhost could send a code to a previously
  configured server. My browser check failed on the default origin and
  passed on a custom port. Pinning the origin fixed both. I verified the
  copied command stays on one line and the instructions scroll in short
  drawers. I reran the live setup proof. All 69 simulated tests and 32
  isolated tests passed in `m3-setup` with `AKAITO_TEST_PORT=4182`.
  The reviewer cleared `3dc53b7`. New machine registrations do not
  identify the code consumed. Clear the display on any new registration
  and describe only the observed state.
- `review_m3_run` found that a moving window of 300 events restarted the
  reveal of the entire retained message. On four consecutive updates
  I observed four replacement rows and opacity zero each time. The end
  of a run could also close a focused tool. The author is correcting
  both. A separate real-server check at 390 px interrupted an approval
  POST, blocked an opposite choice after navigation and accepted an
  explicit retry. Streaming, stopping, stopped, history loss and the next
  successful attempt all appeared in the isolated run controls.
- `review_m3_shell` found that a machines failure could block an entire
  direct issue link. I reproduced this and the loss of focus on both
  ordinary and portaled drafts during ownership checks. The author is
  fixing both. Preserve focus only for the same visible target and owner.
- `m3_textarea` is verifying the published Charlotte multiline control
  needed for new issue bodies. It owns only the web dependency manifests.
- The merged setup and textarea changes passed all 69 web checks.
  `review_m3_textarea` cleared `f47bac0`. I ran the frozen install,
  format check, lint, build and `AKAITO_TEST_PORT=4184 bun run test`,
  then checked the controlled Charlotte textarea in Chromium with
  Korean, English, newlines and literal untrusted markup.
- `review_m3_run` cleared `7b061a5` after the streaming and focus fixes.
  I repeated the rolling-window check in normal motion. The same row
  stayed visible at full opacity through all four updates. A focused
  tool stayed open on completion. An older run started collapsed. The
  live decision, stop and continuation proof passed again. I ran
  `cd web && bun install --frozen-lockfile && bun run format:check && bun run lint && bun run build && AKAITO_TEST_PORT=4183 bun run test && AKAITO_TEST_PORT=4183 bun run playwright test --config test-results/proof.config.ts`.
  All 69 regular and 25 isolated tests passed, including 24 comparisons.
  I reran the merged web checks on port 4187. All 69 passed.
- The revised shell passed my direct link and three focus checks,
  including a portaled input. I then reproduced a separate draft loss
  when visiting the mobile board during a machine lookup failure.
  `m3_shell` now keeps all three department routes mounted independently
  of the index. The board must handle an unavailable index explicitly.
  Review and retest of this last change are in progress.

### Department and list screens

Use [run progress](docs/browser-run.md) and the same verified workspace
provider in all three worktrees. Resolve a department from its own
detail even when the index is unavailable. Keep the following interfaces
stable until the screens and the entry point have been verified together.

- `m3_home` owns `product/home.tsx` and its styles. `DepartmentView`
  takes a home, board or issue `route`, `ownerName`, `onMenu` and
  `children(department)`. The argument can be undefined during loading.
  Key this parent by department. It renders the main grid, persistent
  chat pane and its sibling. Visible coordinator approvals can be
  primary on home. Defer to the issue pane when an issue is open.
- `m3_issue` owns `product/issue.tsx`, its styles and comment controls.
  `IssuePane` takes `departmentId`, `issueId`, the optional department
  value and `onMenu`. Key it by issue. Load the detail independently.
  Verify real activity, historical workers and initiating humans. Distinguish
  stopping, confirmed delivery and an attempt with uncertain ownership.
- `m3_lists` owns `product/lists.tsx`, its styles and new issue controls.
  `Board` takes `departmentId` and the same optional department value.
  `Lists` takes an issues or inbox `route` and `onMenu`. Resolve requests
  against the matching actor and run before showing the decision.
- Connect the reviewed screens to the existing account flow in a
  separate change. Then commit integrated browser tests, compare all
  84 screen combinations and run the full gate including the live slice.

`review_m3_shell` cleared the final board change at `7b352ea`. I
repeated the isolated 390 px check with machines returning 503 and
confirmed that Back restored the draft. The same web and isolated
commands as for progress, on port 4181, passed all 69 and 42 cases.
I ran the merged web checks on port 4187. All 69 passed. Verify with
the full chat and detached scroll in the next set of screen tests.

### Checks during screen assembly

The three authors started from `56a28b8`. The lists worktree also owns
the unassigned issue card's screen-reader label in `shared.tsx` to
include the department. The three sets of comparisons and the
integrated entry point still need review.

- I mounted setup under the actual shell. The first keyboard check
  matched the form link and three sidebar links. I scoped the locator
  to the form. `cd web && AKAITO_TEST_PORT=4191 bun run playwright test --config test-results/proof.config.ts --workers=1`
  passed 33 checks. At 390, 820, 821, 1181 and 1440 px a paused session
  hid the pairing command and blocked hidden keyboard and pointer actions.
  The original selection, dropdown and portaled form focus returned.
- I built a disposable preview from the three works in progress. It
  uses the real shell and provider with a local account and paired CLI.
  I checked two previous attempts by one worker and a denied third
  attempt after Start fresh. On desktop in English and mobile in
  Korean each notice named the worker from the original attempt.
  The old comment displayed all three current names after a rename.
  Its original quoted mention contained both quotes and a backslash.
  Following a notice and Back made no writes.
- On both screen sizes I used the browser to chat, open the resulting
  issue, inspect progress, chat again while awaiting approval, comment,
  allow once, stop and continue. I saw the stopping interval, confirmation,
  loss of history and the same worker on Continue. There were two home
  attempts and two notices. The client submitted five product writes
  and one approval. The source checkout retained all edits.
- I verified two failures before and after the authors' changes. A sent
  chat message resurfaced as Saved after 51 newer messages displaced
  it. The refreshed log now contains exactly 50 recent rows. In a
  separate live check I dropped the first Start response after the
  server committed it. Another client completed a second attempt. The
  first client's explicit retry correctly reused the original UUID and
  got the first receipt back. The button stayed on Starting indefinitely.
  It now returns to Continue on a refreshed detail, without launching
  another attempt. Repeat both checks after review.

These previews use ignored test entries. The M3 gate requires the
real account entry, committed tests and integrated layout comparisons.

### Review findings and retests

I reran each branch's web and isolated commands before the first review
round. All three passed 69 regular tests. Lists on port 4183 passed
59 isolated checks, home on 4181 passed 47 and issue on 4182 passed 26. These checks missed cases in the combined product.

- A second real browser flow held a worker and its coordinator at
  different approvals simultaneously. I denied the coordinator, checked
  that only the worker was still pending and allowed that worker once.
  The worker commented with a department mention and requested review.
  I marked the issue done. I checked each decision, both initiating
  actors, the final status and the absence of a new turn. This passed
  in English and Korean.
- `review_m3_lists` identified stale names in review previews and an
  obsolete Done button after replaying a lost receipt. Both failed and
  then passed with the live server. I verified that a new click uses a
  new key if a review is reopened. On mobile, Back could leave the
  creation dialog over chat. Key Board by home or board in the entry
  point. I checked Back both before posting and while a receipt was
  outstanding. Neither the dialog nor a late redirect displaced chat.
- Board and All issues now say Waiting for the machine after an owner
  decision while the daemon response is pending. This requires a
  complete and successful pending list. Carry the same display state
  into home links and the issue pane when integrating.
- I confirmed the two `review_m3_issue` findings. Before the active
  activity window, a worker result and three comments appeared in
  reverse order when timestamps went backward. Continue also removed
  a visible history warning. The same checks passed after the fixes.
  The keyed attempt now owns its progress. Recheck in progress.
- `review_m3_home` found invisible attempts and duplicate replies. With
  53 attempts and two messages per run, loading earlier runs left only
  25 disclosures. Replaying a lost chat receipt while a read failed
  showed a duplicate Saved bubble. The author is fixing both, sharing
  detail reads across notices on the same issue and labeling the
  default runtime when a run might be using earlier settings.
- My assembled preview checked 320, 360, 390, 640, 820, 821, 960, 1180,
  1181 and 1440 px. The grid dimensions were correct. On two widths
  the motion check detected that every refresh replaced three sidebar
  marks. I reproduced this with an element handle across a poll.
  `m3-nav-mark` is a small integration change keeping the same marks
  mounted. The ten-width sweep now passes. Independent review pending.

### Screen retests and integration plan

For each change I reran the web checks and then, from `web`, the
isolated browser harness. The commands were

```sh
bun install --frozen-lockfile && bun run format:check && bun run lint && bun run build
AKAITO_TEST_PORT=4182 bun run test
AKAITO_TEST_PORT=4182 bun run playwright test --config test-results/proof.config.ts
```

Use the branch's own port below. The harness is review evidence in
`test-results/review/`. The integrated tests will live under `web/tests/`.

- `review_m3_issue` cleared all fixes and 12 screenshot comparisons.
  On port 4182 I got 69 regular and 30 isolated passes. The issue pane
  is on main at `cdc9097`. In the combined preview I verified that a
  previous run keeps its expanded tools as well as its history warning.
- `review_m3_nav_mark` found a second focus problem on additions from
  another tab. Charlotte keys an unlabeled section by all item IDs.
  I confirmed the lost focus before supplying a stable empty label.
  Appending and prepending both kept focus and the original mark in
  the preview. The newest-first case moved the old row down 38 px.
  The reviewer cleared the change. On port 4189 I got 69 regular and
  44 isolated passes. I repeated the regular suite on main with the
  sidebar and issue pane together on port 4187. All 69 passed.
- On port 4183 I got 69 regular and 67 isolated passes in `m3-lists`.
  Review found that an older approval could still retain a stale name
  when both indexes stop at 20 pages. Poll just the visible rows
  missing their departments in a partial index. Recheck cleared.
  The author is investigating a keyboard test that lost title focus
  when opening the creation dialog after choosing a filter.
- On port 4181 I got 69 regular and 53 isolated passes in `m3-home`.
  In the preview I loaded 53 historical attempts and checked a lost
  reply during failed reads. Both passed. A retry after 51 new messages
  still produced an obsolete Saved row. The author is correcting this
  and the empty result shown before an earlier attempt is loaded.

Next connect the authenticated entry point, align the waiting status
across issue links and capture the integrated layout matrix. These
changes use the committed browser, data and screen contracts above.
Then add repeatable setup, interaction and live fake tests. Repeat all
checks using the real entry point before accepting the milestone.

### Final review of the department and list screens

- The first rapid keyboard sequence failed four times in my combined
  preview. A closing department filter moved focus out of the creation
  dialog, 12 ms after the title got focus in one trace. Suppress this
  restoration only once focus is in a dialog. The list reviewer checked
  this guard, Escape, normal selection and immediate title typing.
- My local Playwright cases for fast and ordinary filtering, delayed
  receipt replay with and without eviction, 53 attempts and a rolling
  chat window all passed twice with two workers. After replaying the
  old receipt, earlier messages showed exactly one historical copy.
  The author also removed blank turns while waiting for older attempts.
  The home reviewer cleared both fixes.
- In my check of past worker names I mistakenly looked for a second
  link inside the notice link. The first attempts timed out. I checked
  that the notice itself had the role and the expected hash, then
  followed it. Both histories passed in the combined preview against
  the paired CLI. Clicking through and returning caused zero writes.
- The author's home run in the older worktree detected the sidebar
  replacement again. The old shell passed 54 isolated checks and failed
  the reduced motion check after a fast reply. I brought in `4dfd031`
  and kept the original check. I reran both suites on port 4181.
  All 69 regular and 55 isolated tests passed, including both motion
  preferences. On port 4183 I got 69 regular and 70 isolated passes
  for boards, reviews, the inbox and issue creation.
  The combined web suite at `7031afe` plus `e317fd9` passed 69 tests
  on port 4187.

### Account integration

- `m3_entry` will connect the verified workspace to the shell. Keep
  the chooser and account forms at the root. Load the workspace and
  product lazily. Check identity changes with open portals and drafts.
- `m3_hints` will carry the shared waiting state to chat links, issue
  details and run progress. Keep the actual approval records and the
  issue status menu independent from the display label. Use the
  existing reads and keep both panel interfaces stable.
- Run the full screenshot matrix on the authenticated build. Add
  committed tests for the paired live slice and UI behavior alongside
  those comparisons. Use the same real entry point in each test.
- `m3_navigation` is writing the keyboard, drawer, board dialog and
  chat position regressions in `web/tests/navigation.spec.ts`. This
  uses the tested screen contracts in an isolated entry while the
  account work is pending. Check the file against the signed-in entry
  before merging. All three writers started from `d44616f`.

### Integration checks in progress

My combined preview passed 15 checks with
`cd web && bun run playwright test --config test-results/preview-m3.config.ts --workers=2`
and the preview directory in `PROOF_APP`. These are local diagnostics.
The grid, motion and touch checks passed at ten widths from 320 to
1440 px. My first welcome comparison waited on a hidden Charlotte
button label. Targeting the button by role fixed the diagnostic. All
21 English light comparisons passed inspection for this preview.

I also checked vertical scroll. At 320 by 568, scrolling the last notice's
screen-reader label into view moved the entire frame and displaced the
header by 362 px. At 390, 820 and 1000 px it moved by 23, 298 and 94 px.
The `m3-label-scroll` integration change positions these labels relative
to the closest scrolling pane. I verified zero displacement at all five
widths including 1440. The web and isolated checks on 4186 passed 69
and four tests. The latter includes 21 comparisons and tall composers.
Independent review and a tracked regression are pending.

I used a snapshot of the entry build for independent checks before
review. Ten browser checks passed. During revalidation the pairing code
and open menu stayed hidden and Enter, Escape and clicks could not submit.
With the same owner the selection returned. With a different owner the
workspace unmounted and there were no new workspace requests. I repeated
pairing, registration, setup, changes and revocation through the signed-in
entry with the paired CLI and exercised the complete fake browser flow
at 390 px in Korean. Both passed. A separate check blocking the picker
or product script produced a blank screen. The entry author is adding
an explicit recovery action. The hints author is checking a failed
history read after a recorded decision.

The new build shows only a translated alert and Try again after either
import fails. I blocked all requests for each lazy script separately
and confirmed that explicit retry restores the original link, with
zero page errors and zero writes. I repeated the five revalidation
widths and the changed-owner check with the new build. All passed.
I tested a second real login in another tab of the same browser.
My first harness opened a single-page context. With a shared context,
the second account replaced the cookie while the first had a draft and
an open creation dialog. The old workspace and both drafts disappeared.
After reload I saw only the new account. There were no product writes.

- `review_m3_label_scroll` checked the CSS and all 21 comparisons.
  `7d4ad0f` is on main. The navigation writer is adding a tracked
  check with offscreen keyboard navigation and label scrolling.
- I ran the two web commands on port 4182 in `m3-hints`. All 72 regular
  and 25 isolated checks passed, including partial pending lists, expiry,
  grant, denial and a second request during the same attempt.
  Keep the running label on chat cards. The board reads live tool
  summaries for at most two visible cards. Avoid a second set of
  progress polls in the chat log. `review_m3_hints` is checking this.
- `review_m3_entry` is checking the account integration. The production
  build now splits the initial 422.6 kB sign-in script from the 104.7 kB
  chooser and 238.8 kB product. The entry script now fits the configured
  size threshold.

### Review of entry and approval refreshes

- The picker trusted a malformed identity if the two responses agreed.
  I confirmed it before the fix. `review_m3_entry` cleared the updated
  UUID validation, failed script recovery and resuming after a tab
  becomes visible. Check the signed-in entry again after merging.
- I reproduced three findings from `review_m3_hints`. A saved denial
  could still say Needs approval after two reads failed. With a failed
  history read, a new request on the same attempt could look settled.
  An approval with an unrelated issue ID could show buttons. The author
  checks the run, actor, department and issue, retains individual receipts
  while history is stale and shares the verified label with the issue
  header. Review cleared the changes. Independent checks in progress.
- I ran the navigation suite in the separate entry on port 4183, then
  repeated it three times with two workers. All 11 and 33 checks passed.
  `review_m3_navigation` pointed out that the closing filter can disappear
  before the rapid test opens the dialog. The installed exit animation
  lasts 150 ms. The author is making that overlap explicit.
- Next integrate the entry, navigation and approval updates. Use a
  fresh worktree for the server and daemon browser test and another
  for the 84 layout comparisons with the signed-in app.

The entry at `e2e5c7a` passed my web checks on 4181. All 84 regular
tests and both server integrations passed. I repeated both on the merge
with `7d4ad0f` using port 4187 and got the same result. Two additional
diagnostics initially raced the modal's focus restoration and an earlier
event request. Waiting for focus to return to Pair a machine and recording
fetch calls from the visibility event in the browser gave six passes in
three repetitions. Only the session check started while ownership was
pending. My final five account probes also passed.

The independent approval recheck passed all 73 regular tests, 29 isolated
tests and the three additional cases above. The rapid navigation test now
pauses the closing filter until the title has focus. I verified the test
against an isolated Vite build with just the focus guard omitted. All three
negative cases failed on the title focus assertion after menu unmount as
intended. The reviewer cleared the revision.

### Integrated M3 tests

The verified picker and product entry are on main in `b281e5c`.
`m3_story` is writing `web/tests/story.integration.ts` using the existing
server, paired CLI, scripted runtime and disposable Git fixture. Its
first direct run reached the review notice through the UI. Review and
independent proof are pending.

I staged `a959888` with the corrected pending and acknowledged states.
The web build, formatting, lint and 88 regular tests passed. The first
integration suite on 4187 failed in setup. Creating the second account
exceeded the Playwright five-second heading timeout. The page had moved
to Loading workspaces when Playwright captured it. With
`bun run test:integration --repeat-each=2 --workers=2` both tests failed
on the first run and passed on the second. `m3_live_timing` is measuring
registration time independently. Do not count the gate until the
default command passes reliably.

My combined browser diagnostic passed 24 out of 25 checks, including
the three approval cases and account changes. At 320 px the first
chat log moved during a reduced-motion inspection. Check how the log
follows content as the page loads before taking the full comparisons.

On 4187 I reran the full web suite and `bun run test:integration --workers=1`.
All 88 and both live tests passed. A separate timed probe from
`m3_live_timing` recorded a successful HTTP 201 after 5.047 s under
four concurrent registrations, then session reads in under 20 ms.
The author is matching the registration and sign-in checks to their
actual HTTP responses. Keep the existing assertions.

I followed the 320 px home view from the first message through full
issue loading six times. Three linked cards brought the log from 652
to 919 px high. The viewport followed the end from 220 to 487 px while
the notice stayed at y = 420 px. There were no running animations and
all six motion checks passed. Wait for the three cards and the named
worker in the notice before comparison.

The approval merge is on main in `877a6bc`. I repeated the geometry,
overflow, motion and touch checks at all ten widths twice after all
three cards loaded. All passed. I brought `m3-navigation` up to this
revision and ran both suites on port 4183 with the real entry point.
All 99 regular tests and both serial live integrations passed. The 11
navigation tests are on main in `a330d8c`.

- `m3_live_timing` supplied `4063775`. A successful debug password
  request under CPU contention can take over six seconds. Wait for
  the actual 201 or 200 before the existing five-second heading checks.
  Keep a 20-second bound per request, a separate 60-second cap on the
  whole restart test and at most two live workers by default. The
  reviewer cleared the change. My web build, formatting, lint and
  `bun run test:integration --repeat-each=2` passed in the worktree
  and on the merge. I separately used `--workers=4 --repeat-each=2` with
  a temporary server wrapper pinning the four debug servers to CPU 0.
  All four passed with the normal sandboxed Chromium settings.
- `review_m3_story` found the chat check took place during approval with
  a spare slot. The updated test uses one slot, checks the queued
  comment during approval, then chats while the only worker is running.
  It verifies the same active run and rechecks history loss after
  reopening the issue. Review cleared. My full proof is next.
- `m3_matrix` produced the 84 comparison pairs under
  `test-results/web-layout/` in its worktree. `review_m3_matrix` is
  comparing the screens against the reference. I confirmed a role
  placement issue in the live and sample views. The coordinator label
  immediately followed the assigned worker's name. `m3_attribution`
  is correcting this. `m3_setup_tests` is covering pairing and settings.
  Check the final matrix and add focused interaction regressions before
  the gate.

### Final M3 checks in progress

- The live story is on main in `7ce15e3`. My clean web install,
  formatting, lint, build, `bun run test` and `bun run test:integration`
  passed all 99 regular and three live cases. The third test talks to
  the running server and paired daemon with the scripted runtime.
- `review_m3_matrix` and I each compared all seven signed-in screens
  next to the layout at 1440, 1000 and 390 px in English and Korean,
  light and dark. Keep the real origin, expiry and daemon command on
  setup, the warning about shared daemon access, actual active counts,
  delivery labels and explicit role names. Phone controls take at least
  44 px, increasing the height of the settings form. Issue activity now
  places the role before the acting name. The worker assigned by the
  coordinator no longer appears to hold that role. The branch name can
  move down a line. I compared all 12 issue views again after the fix.
- The attribution change in `e74d565` passed 103 regular and three live
  checks. One extra local diagnostic expected superseded copy for queued
  comments. I checked the wording against the actual live test, updated
  the local expectation and all 46 diagnostics passed.
- `d20813d` adds the pairing, settings and revocation cases. I ran
  `AKAITO_TEST_PORT=4186 bun run test setup.spec.ts --repeat-each=2`
  after the build. All 12 passed, including actual scrolling on a short
  phone and the transition from pairing to a populated department form.
- `9dfa7a5` adds approval and review regressions. Its reviewer
  confirmed that the deadline check keeps the clock paused and the
  button focused while pressing Enter. My independent check using
  `AKAITO_TEST_PORT=4188 bun run test approvals.spec.ts --repeat-each=3`
  passed all 15 cases. With the updated build, a separate Chromium check
  paired a CLI, rejected code replay, registered a repository, ran the
  foreground daemon, changed department settings and revoked the machine.
  In another run I changed accounts in a second tab while a new issue and
  chat draft were open. The prior content cleared, the other account
  got a 404 for the workspace and the original tab made no product write.
- I confirmed two open bugs. Tab can reach the underlying page on a
  phone after opening pairing, revocation or Start fresh. `m3_dialogs`
  is correcting focus. With 51 newer messages, navigating away and
  back before retrying an old message can show it as newly saved when
  reads fail. Both writes used the same key. `m3_threads` is fixing the
  display and strengthening the historical and interruption tests.
  Review and integrate both fixes, rerun the layout matrix, repeat the
  live walkthroughs and run `./scripts/check` before closing M3.

### Retry and focus verification

- `78c7eb2` now checks the exact workspace retry key before sending,
  without a second per-chat cache. `review_m3_receipts` cleared the fix,
  the independently paged history and the interrupted worker's result.
  In the worktree I ran the full web checks on port 4189, 119 regular
  tests, three live tests and two more repetitions of all five thread
  tests. All passed. My extra Chromium cases reproduced the stale Saved
  row on the old build and saw none on return to chat after the fix.
  Loading earlier messages restored exactly one copy. Changing either
  the body or department still gave a fresh key and a visible receipt.
- The first mobile dialog fix put focus on Close below the pairing
  instructions. On a 390 by 480 phone that put the heading and Generate
  code offscreen. Focus Generate code inside the pairing dialog and
  Cancel for revocation and Start fresh. Keep the control in view on
  keyboard wrap. I reproduced the reviewer's mouse failure with a short
  desktop window. Hide code moved 69 px during a click so it never
  activated. Limit the scroll to keyboard focus. `review_m3_dialogs`
  cleared the change. I ran six independent checks twice, including
  real pointer presses, Tab in both directions and restoring focus
  after a pause to verify the account. All 12 passed.
- `7b51a59` passed my web install, formatting, lint and build on
  port 4182, all 127 regular tests and three live integrations. All 32
  additional interactive checks passed against a build identical to
  main, including scroll and reduced motion across ten viewport widths.
  `m3_matrix` is ready for the integrated proof. Run the live cases
  against this build, compare the new screenshots and run the full gate.

### M3 integrated comparisons and live checks

`b4d4d5b` adds the 84 side-by-side comparisons and the 820, 821, 1180
and 1181 px boundary checks. My web proof in the worktree ended with
`AKAITO_TEST_PORT=4184 bun run test --workers=3`. All 140 passed.
I checked the captured app and reference images against those reviewed
earlier. Four phone issue comparisons used an earlier height of 900 px.
I reviewed their new 844 px captures. The other differences were small
edge rendering variations, at most 54 changed luminance pixels per image.

On the merged production build I ran separate sandboxed Chromium
walkthroughs against fresh loopback servers, SQLite, paired CLI processes
and disposable Git repositories under Q3. The following checks passed.

- Generate code only on request, pair using the displayed origin,
  reject replay, register a repository, connect, create a department,
  rename and clear its override, cancel revocation and confirm it.
  With mocked responses on two origins I also checked that selecting
  the command gives the same single line as the underlying text.
- Chat during approval, queue a comment, allow once, see streamed text,
  stop, wait for confirmation, continue with the same worker, see the
  history warning and follow the linked completion. Two chat attempts
  and two notices. Check in English at 1440 px and Korean at 390 px.
- Check three notices across two workers including Start fresh, follow
  renamed mentions, deny the coordinator and allow the worker while
  both are waiting, then mark done. Both languages passed.
- Drop the first Mark done and Start replies. Recover the same keys and
  run ID across intervening work without applying obsolete state.
  Check current mention names in a review after a rename. Change the
  account in a second tab and verify both drafts disappear. In every
  case the staged, unstaged and untracked source edits stayed intact.

## M2 daemon

**M2 resumed on 2026-12-26 at 04:16 UTC.**
M0 and M1 passed. On main at `21e5ed6`, `./scripts/check` passed all 336
Rust tests, 32 simulated Playwright tests and one live Chromium test.
No skips. The server and foreground daemon library now work together
with the fake. This does not verify the standalone CLI.

The owner approved [Q3](QUESTIONS.md) for private disposable test
directories under `/tmp`. I ran `cargo test --locked -p akaito-daemon --test cli`
in `.worktrees/m2-cli` with a newly created private `TMPDIR`. Six cases
passed, four failed. The CLI mistook an empty, read-only filesystem at
`/tmp/.git` for a checkout. `findmnt -T /tmp/.git` confirms the separate
read-only mount. `git -C /tmp rev-parse --is-inside-work-tree` rejected
the directory as a repository.

`m2_storage` corrected the overbroad detection in `dca9eb1`.
`review_m2_storage` cleared the change. A marker is disregarded only
when it is an empty, non-writable directory on a different read-only
filesystem. No mount or sandbox changes. In a private test root,
`cargo test --locked -p akaito-daemon --test cli` passed all ten tests.
I repeated the final CLI binary 44 times at concurrency four. The
locked Rust workspace checks passed 346 tests, none filtered.

I ran the built server and CLI together with a new local Pyratite
account, a disposable Git repository with a Korean name and the default
fake. Code reuse failed. Pairing, storage permissions, locking, live
registration, streaming, worker result, home notice, revocation and
rejection of reconnect passed. The staged, unstaged and untracked
contents of the original checkout were unchanged.

Integration at `46d61d4` passed `./scripts/check` with 346 Rust tests,
32 simulated browser tests and one live Chromium test. I also ran a
separate scripted CLI check five times using fresh test accounts
and two live processes. The coordinator opened and started five
issues via MCP. Two workers waited for permission while three queued.
The coordinator still answered a new message. A second owner could
not grant permission. Three grants, a denial and a stop resulted in
five contiguous event histories and five linked notices with no new
coordinator turn. Each run retained all three kinds of local changes.
I repeated this with run limits of 1, 3, 4 and 5. The active and
queued counts matched each configured limit. In a separate race, one
of 12 pairing processes redeemed a shared code. One of eight foreground
processes acquired the saved binding and the others reported it locked.

`m2_flow` added a repeatable check of the built server and daemon
with real browser sessions, a disposable checkout, scripted MCP
tools and owner decisions. I ran `./scripts/check` with a custom Cargo
target path containing a space. All 346 Rust tests and 34 browser
tests passed. `review_m2_flow` found a cleanup race when the test
callback times out. It cleared the Playwright fixture fix. The author
forced a timeout during a pending approval. I independently sent SIGINT
to Playwright while both binaries were active. Neither check left a
private test directory or running child.

In a separate disposable CLI check I let a simulated request expire.
The recorded answer was `expired` with `allowed: false`. The worker
did not execute the following tool. Both late human decisions returned
409 and an explicit retry succeeded with the same worker.

In another CLI check a Korean department mention started an idle
issue. A queued human comment arrived on the next turn of that same
attempt, confirmed by the echoed text and `delivered` state. The API
resolved an agent mention without starting new work. An ordinary idle
comment started nothing. A direct worker mention continued the issue.

After the cleanup fix I ran `bun run test:integration --repeat-each=3 --workers=3`
with both paths from the custom build, plus format, lint and type
checks. All six cases passed. `e360b06` is on main. The M2 worktrees
are removed. Keep real runtime checks for M5 and M6 under Q2.

### Partial CLI check before Q3

In `.worktrees/m2-cli` at `21e5ed6` I ran the commands
below. Formatting, linting and build passed. The test run passed 342
Rust cases including six CLI cases. The four explicit exclusions all
required a real data directory outside Git. All four subsequently
passed after Q3. These exclusions are only a record of the partial
check. Do not use them for acceptance.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked -- \
  --skip pair_persists_only_a_successful_exchange_and_guards_redemption_with_the_lock \
  --skip after_redemption_the_exit_code_depends_on_storage_and_not_the_status_pipe \
  --skip add_requires_a_pairing_and_registers_once_while_the_daemon_is_locked \
  --skip run_holds_ownership_through_sync_and_exits_on_revocation_or_rejection
cargo build --workspace --locked
prettier --check PROGRESS.md QUESTIONS.md docs/*.md
```

### M2 plan

1. Check the server, wire protocol and local daemon boundaries
   independently. Confirm the available Rust dependencies. Commit the
   message types, adapter interface and SQLite contracts before parallel
   production work. Keep schema migration histories independent.
2. Implement one-workspace pairing, durable revocation, an outbound
   connection and local repository registration. The server receives
   IDs and display names. No inbound daemon port or remote path input.
3. Create retained per-issue worktrees below the daemon data directory.
   Journal commands before acknowledgement. Use a scriptable fake and
   scoped local agent tools. Keep events bounded and ordered, replay
   from the contiguous cursor and preserve uncertain ownership.
4. Integrate and independently review the pieces. Verify pairing,
   isolation, revocation, local Git checkout safety and end-to-end
   journaled fake runs. Rerun the full gate on main. M3 has not started.

### M2 shared contracts

The planning commit is `a70470e`. `m2_server_plan`, `m2_protocol_plan`
and `m2_local_plan` checked the M1 bindings and constraints. Git 2.56.1
supports locked linked worktrees. Axum 0.8.9 uses tokio-tungstenite
0.29.0. There are no known blockers from this static review.

- `m2_schema` delivered `25978af`. I ran the Rust checks below, including
  the locked build. All 93 tests passed. A populated SQLite upgrade
  retained 75,008 records across 15 tables and passed integrity and
  foreign key checks. Regression tests guard against replacement of
  pending and spent digests, cursor resets, foreign approvals and
  altered commands. Issue codes with a conditional insert and retry
  random collisions. Store only credential hashes on the server.
- `m2_wire` delivered the `akaito-protocol` crate and docs/protocol.md
  in `bc7180b`. I ran the Rust checks and locked build on the branch and
  on integration at `c557757` with 99 and 106 tests passing. A single
  outstanding RPC per outbound WebSocket limits buffering and avoids
  request correlation state. Use strict versioned messages, bounded
  sync pages, opaque IDs and an 8 MiB frame limit. Preserve raw JSON
  tool arguments for the existing strict dispatcher.
- `review_m2_wire` verified fixes for cancellation after journal loss,
  Unicode separators in titles and clipping long results. Check the
  durable start acknowledgement for a missing canceling run. A null
  acknowledgement proves launch was never authorized. Otherwise retain
  ownership as unknown. Preserve one extra scalar of terminal text for
  server-side truncation so a clipped mention cannot be mistaken for a
  literal one.
- `m2_scope` delivered `6011da3` integrated at `81c5e27`. Formatting,
  Clippy, tests and build passed with 98 tests on the branch and 111 on
  integration. A paired machine needs the current connection for tool
  reads, writes and receipt replay. Fresh attempts check the actual
  repository, including retained checkouts. Test the connection check
  inside the admission and launch transactions once dispatch is wired.
- `m2_owner_contract` delivered docs/daemon-api.md at `ebb6f11`.
  Prettier and my endpoint, event, error and link checks passed.
  Revocation prevents new work on the machine. Preserve old receipts.
  Close unanswered requests on stop, lost authority and termination.
  Never apply an old allow after expiry, even if it remains in history.
- `m2_owner_types` delivered `5124428` with 118 Rust tests passing.
  Require one JSON media type for owner mutations. Allowlist progress
  fields so native IDs, credentials and paths stay private.
- `m2_local` delivered `fa9a3ce` with 116 tests and the locked standalone
  build passing. Integration passed with 128 Rust tests and both the
  daemon and workspace builds. The daemon currently needs Unix owner permissions.
  The store guards its private SQLite files, exclusive foreground lock
  and one pairing. A concurrent first open hit SQLite busy once in 50
  tests before bounded retry. Afterward I ran the compiled store test
  with `--exact competing_pairings_cannot_replace_the_machine` 200 times
  twice without failures. Cargo warns about the dependencies reserved
  for the adapter and WebSocket client until their first use.
- Local regressions cover trailing-slash symlinks, NULL cursor reset
  after event pruning, unconfirmed runtime responses and reusing an
  earlier continuation. Record the next acknowledgement atomically
  with permission to continue. Keep a failed steer unacknowledged
  for later delivery as a prompt under the same message ID.
- At `87d0d1e` I reran `./scripts/check` on main. The earlier gates
  passed with 128 Rust tests, 32 simulated browser tests and one live
  Chromium test. No skips. The live daemon flow is still outstanding.
- `m2_bindings` delivered `e9e7a55` with 135 tests. Exhaustive wire
  conversions drop private progress fields. `m2_adapter` delivered
  `13f3c10` with 137 tests. Its test double exercises backpressure,
  receiver loss, resume fallback and distinct cancellation and
  completion. The runtime queue holds 16 events. Integration passed
  with 144 tests and the locked build.
- `m2_ack` delivered `223e4b7` with 136 tests. A populated upgrade
  preserved the 75,008-row fixture, legacy receipts and foreign keys.
  Integration passed the Rust checks and build with 145 tests.
  A human permission may expire before reaching a machine. Store the
  actual response independently and reject conflicting replay.
  Acknowledge accepted inputs before replaying a later turn finish.
  Record a response after the pending event and before dependent events.
  A permission accepted within the deadline can be reported later.
  Leave unknown outcomes on historical receipts unchanged.
  Resend unlaunched stops until their sequenced cancellation arrives.

### M2 implementation order

1. `m2_git` owns local registration and retained checkouts. `m2_mcp`
   owns the private per-session relay and tool filtering. These use
   the committed local and runtime contracts. `m2_machines` owns
   pairing and revocation. Review each independently and rerun the
   Rust checks before integration.
   - `review_m2_git` cleared registration and checkout handling.
     My branch checks passed with 157 Rust tests. The regression for
     replacing a repository at the same path failed before the fix.
     Pin both the root and common Git directory at registration. I ran
     the compiled `git` suite ten more times, including concurrent
     creation, preservation of staged and unmerged work and replacing
     either directory, with no failures. Review found two further
     cases. Check correctable conflicts before pinning. Stop the Git
     process group even if a caller cancels preparation. My updated
     checks passed with 158 tests including the cancellation fixture.
     `0e044ad` integrated with 182 Rust tests and the locked build.
   - A pending approval can temporarily block a tool. Reject that call
     and allow later calls to be checked again once the run resumes.
     I reproduced a race in the relay test twice in 80 repetitions.
     Waiting for initialization before sending tools fixed the race.
     My 400 repetitions of the updated stdio test passed. After
     `review_m2_mcp` flagged unbounded expansion of a tool reply, the
     fake parser limits inner JSON to 32,768 values and 32 levels.
     Full pages with 3,200 mentions still work. `ae51bbc` passed
     the Rust checks and build with 157 tests. Integration passed
     with 168 Rust tests and the locked build.
   - I ran the pairing race 32 times, plus six repetitions of
     revoking 52 unacknowledged attempts. No failures. A revoked
     machine blocks chat, Start and human mentions even when the
     last run is `unknown`. `review_m2_machines` confirmed the fixes.
     Revocation now preserves expired approvals and records the
     verified owner before each affected run changes state. My final
     checks passed with 155 tests and ten more repetitions of both
     revocation tests. Merged `98297c7` on main.
   - At `fbf111e` I ran `./scripts/check` on main. All 182 Rust tests,
     32 simulated browser tests and one live Chromium test passed.
     No skips. The WebSocket link and live daemon proof remain.
2. `m2_events` is implementing contiguous run events, approval receipts
   and closure on stop or exit. `m2_fake` owns the scriptable adapter
   on the reviewed private relay. `m2_journal` owns local SQLite
   commands, ordered events, acknowledgements and crash recovery.
   - The events branch rejects overlapping prompt delivery and
     preserves receipt history on late arrival. I observed a SQLite
     trigger collision on one repetition. The revised rollback test
     uses distinct names on one connection. I verified the branch
     with 169 Rust tests, then ran all 14 `daemon_events` tests 32
     times in parallel pairs. `review_m2_events` found that a button
     start could skip its first turn. Now require a stored TurnStarted
     before success and a confirmed continuation before a second
     start. Input acknowledgement alone cannot open the turn. The
     review cleared the fix. `a158d8f` passed with 171 tests. I also ran
     the 16 event tests 18 times in parallel pairs without failures.
     Integration passed with 198 tests and the locked build.
   - The fake adapter uses the same local socket for agent tools.
     My initial checks passed with 178 Rust tests. I repeated its
     backpressure case 60 times and both Stop cases 32 times without
     failure. Interrupt first during a stop. Ordinary approval denials
     and expirations fail the turn. The daemon must deliver these
     even when disconnected. `review_m2_fake` found an exact capacity
     case. Releasing a single slot after ToolStarted fills the queue
     must precede MCP dispatch. The fix cleared review. `92f287a`
     passed my checks with 180 tests on the branch and 210 during
     integration. I ran the exact last-slot test 60 more times, three
     at a time, without failures.
   - My initial journal checks passed with 197 tests. Use the exclusive
     foreground lock before crash recovery. Replay a queued terminal
     event before deciding if its continuation can be served. Bound
     each run to 512 events and 2 MiB with room for a terminal. The
     compiled 15-test suite passed 12 more times in parallel pairs.
     `review_m2_journal` found and rechecked two gaps. Recheck authority just before
     supplying approval to the runtime. Fence a pending claim on Stop
     or revocation. Durably claim one prompt per continuation, including
     a steer that became a prompt. `d75360c` passed 203 Rust tests on
     the branch. The store test now expects two migrations. My populated
     upgrade preserved 40,004 commands and rejected six invalid claims.
     I ran the 21 journal tests 24 more times, three at a time, without
     failures. Call `response.authorize(&store).await?` once immediately
     before submission. Preserve the actual acceptance on a later Stop.
     Integration passed with 231 Rust tests and the locked build.
   - At `d07c98b`, before integrating the journal, I ran
     `./scripts/check` on main. All 210 Rust tests, 32 simulated browser
     tests and the live two-user restart test passed. No skips.
3. `m2_queue` owns admission, delivery and cursor reconciliation.
   Then wire the authenticated server WebSocket. `m2_runner` owns
   per-run execution. `m2_cli` owns pairing, registration and stdio
   relay entrypoints on the committed outbound link. Integrate before
   writing the foreground driver and adding its run subcommand.
   Check the actual loopback address before sending secrets over HTTP.
   - `review_m2_approvals` cleared the progress and approval routes.
     `m2_approvals` delivered `34d6715`. My checks passed with 205
     Rust tests and 238 on integration. I ran the compiled `http`
     test binary with filter `approvals` six times and repeated the
     concurrent decision test 16 times. No failures. Revocation
     during a pending approval remains for live testing.
   - I measured five draft polling queries against 25,000 finished
     runs, 37,500 acknowledged commands and 25,000 historical
     approvals. They took 7.36 ms per idle poll inside a writer
     transaction. After indexing I saw another history scan in Stop
     when SQLite had statistics. Canceled attempts could also keep
     undelivered input and unanswered receipts in the search. Start
     from active runs on this machine. After indexing and fixing join
     order I counted SQLite VM steps for all six queries including
     expiry. On 25,000 successful runs they took 800 steps before
     ANALYZE and 1,962 after. With 25,000 canceled runs, 800 and 1,991.
     Both fixtures passed integrity and foreign key checks. The new
     regression test enforces a per-statement budget with and without
     SQLite statistics. The branch passed 211 Rust tests. I repeated
     all 13 `daemon_queue` tests 12 times and the Start vs Stop race
     64 more times.
   - `review_m2_queue` found three gaps. `m2_queue` is fixing those
     on the updated base `7567da8`. Index the turn boundaries for
     steering. Include missed prior human comments in recent history
     on explicit retry. A coordinator follow-up must also see worker
     notices posted during its last turn. Freeze a bounded system-only
     notice list on first prompt dispatch and keep the human text
     unchanged. No notices on steer or worker input. Extend the
     adapter after committing this wire and journal change. Keep
     notices separate from the human task even on replay.
   - In the runner, finish an already pinned Git creation before
     honoring Stop so that a later Continue can use the receipt.
     Check again before any adapter work. Hold MCP calls until
     TurnStarted and dependent responses commit locally. The driver
     must forward response receipts before tools. I ran the compiled
     Stop-at-pin and immediate MCP tests 32 times each without failure.
   - `review_m2_transport` cleared the outbound transport, including
     the added timeout regression. `m2_transport` delivered `78225ff`
     with 245 tests passing on the branch and 252 during integration.
     I ran all 13 loopback cases 32 times and the timeout test 16 times
     without failure. No external TLS service was contacted. Verify both
     IDs on Welcome in the driver. Never enable dependency trace
     logging of WebSocket frames.
   - At `be322f1` I ran `./scripts/check` on main. All 252 Rust tests,
     32 simulated browser tests and the live Chromium restart test
     passed. No skips.
   - The revised queue and wire changes cleared review. I ran the
     migration over 237,511 records in 18 tables. Integrity and foreign
     keys passed, the active home cursor initialized, and six invalid
     bindings failed. Steering past 99,999 progress events used the
     index in 186 VM steps before ANALYZE and 322 after. Older active
     home sessions may repeat recent notices once after upgrade.
     `756cce3` passed 259 Rust tests on the branch and 273 during
     integration. Next, `m2_server_link` will wire the server socket.
   - `review_m2_runner` identified an offline approval hidden behind
     two full event buffers. `m2_runner` reproduced it with 48 echoes.
     Fix this before integrating the runner. Preserve the terminal
     reserve and avoid issuing a false approval receipt. My first
     runner checks passed with 246 tests. The CLI entrypoints are
     with `review_m2_cli` for independent review.
   - Queue integration landed at `4ea7764`. `m2_server_link` is building
     the authenticated socket. My initial CLI proof passed 258 Rust
     tests. `review_m2_cli` found that a different working directory
     could allow writing to a checkout before registration. Check
     ancestors of the data path first. Use a short fixture path for
     Unix sockets. Await Q3 for testing outside a Git checkout.
   - The runner fix cleared review. One retry with full buffers lets
     the journal drain. Persistent overflow that could hide an approval
     stops the producer. Only a successful join of the in-process fake
     proves termination on that path. `7593be9` passed 249 Rust tests.
     I ran the compiled `runner` hidden-approval regression 20 times,
     `akaito_daemon` late approval and downgrade probes 24 times and
     the ambiguous stall checks four times. The stall keeps ownership
     and sends neither a false receipt nor dependent progress.
     Integration passed 291 tests with three fixture inputs updated
     for the wire change. `m2_notices` is next for coordinator prompts.
   - I timed the local journal's replay queries over 25,000 terminal
     pre-admission stops and one active stop. The page took 400,096
     SQLite VM steps and the pending lookup 75,072. Both scanned
     historical rows even after ANALYZE. `m2_replay` is indexing
     active work and unconfirmed receipts. Preserve the original
     replay order and bounds.
   - At `628091b` I ran `./scripts/check` on main. All 291 Rust tests,
     32 simulated browser tests and one live Chromium restart test
     passed with no skips. Q3 remains open.
   - With two partial indexes the same replay fixture took 134 and
     44 VM steps before ANALYZE, then 117 and 44 after. My second
     populated migration with 800 runs, 4,731 commands, 823 events
     and 1,569 approvals matched all 47 pages and 800 pending results
     with and without statistics. Both fixtures passed SQLite
     integrity and foreign key checks.
   - I tested real WebSocket deadlines on the built server with
     disposable machine records. A partial request timed out after
     5 seconds, idle presence cleared after 30 seconds and control
     frames could not extend either deadline. SQLite integrity and
     foreign keys passed. No frame data was logged with RUST_LOG=trace.
     A committed effect followed by a failed presence update must
     close the socket for reconciliation. Retain the same request ID.
     My trigger check confirmed that the committed registration
     replays once on the next connection and revocation fences it.
     The server branch passed 285 tests. I repeated its 12 link tests
     12 times. `review_m2_server_link` found that sending Close can
     flush a previously timed-out reply. `m2_server_link` is fixing it.
   - `review_m2_replay` cleared `513faf1`. My branch proof passed
     275 Rust tests and 12 more runs of the three replay tests. I
     tested 1 through 4,096 unconfirmed receipts on the 63rd or 64th
     run in a 131-run fixture. The pages stayed identical. Work grows
     with outstanding receipts within a page, but a boundary cursor
     skips all receipts for that run on the next page. During
     integration, 293 Rust tests passed.
   - Integrate the connection and prompt changes after review.
     `m2_driver` will build the driver library against the committed runner
     handles and protocol. It can use a private store with a local
     fake under test-results. CLI integration and process-level
     tests depend on Q3.
   - `review_m2_notices` cleared `9569e09`. I verified the prompt
     changes with 294 Rust tests and repeated the steering and
     notice replay cases 18 and 16 times. Only the exact human text
     reaches the fake echo. Model adapters receive separate notices
     from the runner and must render them as untrusted context.
     Worker follow-ups preserve all three commit trailer IDs.
     During integration 296 Rust tests and the locked build passed.
   - `m2_driver` is implementing the foreground library on `598e012`.
     Keep ordinary disconnects separate from lost authority. Verify
     both IDs, reconcile both cursor lists before polling and keep
     each call ID stable across a missing reply.
   - Server link review cleared the stalled-write fix. My corrected
     proof passed 287 tests, including 24 further repetitions each of
     the stalled Welcome and mid-registration generation rotation
     checks. Repeated both public timeout checks against the rebuilt
     binary. At 64 connected machines, 12 polls each with a 250 ms
     pause, all 768 succeeded. With 32 clients polling without delay
     I saw nine errors, several at the five-second SQLite busy limit.
     `m2_server_link` is testing fair access to SQLite for daemon
     traffic. Keep all socket I/O outside the critical section.
   - `review_m2_server_link` cleared the FIFO queue in `f2f30f2`.
     The same 64-link test now peaked at 254 ms. All 8,448 polls
     succeeded across four loads with the existing deadlines, including
     3,840 continuous polls over 64 links. I checked for duplicate
     registrations, stale presence, integrity and foreign key errors.
     No failures. The branch passed 288 Rust tests, eight more runs
     of the 13 link tests and 24 repeats of both stalled-write tests.
     Integration passed with 311 Rust tests and the locked build.
   - Next, `m2_owners` will exercise the authenticated owner and
     daemon routes together, including a live revocation racing an
     approval. Keep this independent of the driver and CLI checks.
   - At `c94175f` I ran `./scripts/check` on main. All 311 Rust tests,
     32 simulated browser tests and the live Chromium test passed.
     No skips. In a separate loopback check I signed up two local
     accounts on the built server and used a scripted WebSocket
     peer. Single-use pairing, repo listing, scoped coordinator and
     worker calls with duplicate delivery, cross-account approval
     rejection, filtered progress, linked notices on the next human
     prompt and both live and reconnect revocation passed. This did
     not run the CLI or driver.
   - `review_m2_cli` cleared the corrected storage guard by inspection.
     Before any writes the CLI checks existing ancestors, including
     linked checkouts and symlinks, regardless of where it starts.
     I ran formatting, Clippy, Prettier and
     `cargo test --locked -p akaito-daemon --test cli -- --exact unsafe_storage_never_creates_files_or_redeems_a_code_from_any_cwd invalid_settings_never_fall_back_and_bad_pair_inputs_stay_local`.
     Both passed. I repeated it with
     `help_and_bad_arguments_never_need_configuration_or_echo_input`
     and `mcp_uses_only_the_relay_socket_and_keeps_stdout_clean` added.
     Four passed and two were filtered. Repeat all cases outside Git
     after Q3, since an outer checkout marker can mask individual failures.
   - `m2_owners` added an authenticated HTTP and WebSocket race test.
     My first proof passed 312 tests. `review_m2_owners` identified
     a sensitivity gap when revocation wins. Use a late denial that
     would otherwise be valid for either outcome and check the receipt
     stays empty. The reviewer cleared the fix and a foreign poll
     while an approval is ready. I ran all 312 tests again and repeated
     the corrected race 20 times with two concurrent test processes.
     Merged `c726edc` on main. On this commit I ran `./scripts/check`.
     All 312 Rust tests, 32 simulated Playwright tests and one live
     Chromium test passed.
   - `review_m2_driver` checked the foreground library. My initial
     proof passed 312 tests and 20 more runs of all 16 driver loopback
     cases. This covers lost replies, a full event spool, cancellation
     and revocation under an exclusive lock. `m2_driver` is fixing
     cancellation observed during Sync, an inconsistent Running status
     on a run stopped before launch, and replay fairness when one
     request repeatedly drops the connection. I reproduced all four
     failures before the fix and saw all five focused checks pass after
     the first change. A slow-link test found starvation beyond a
     single batch. The fix retains the regular scan position while
     handling a failed request. Re-review found two remaining cases.
     Persist cancellations before reporting any missing runs on the
     page. After a lost tool reply, serve a peer that arrived during
     the failed attempt before retrying the same ID.
   - `review_m2_driver` cleared the fixes in `94ff72f`. My final
     branch check passed 319 Rust tests. All 23 driver cases passed,
     including a 10-run replay with a consistently busy event at
     position 3 or 9 and a lost reply before a late launch. I ran
     the updated two-caller check 24 more times. Integration passed
     all 335 Rust tests and the locked build.
   - Next `m2_full` will test the combined library with two owner
     accounts, a disposable Git fixture and the fake. In parallel
     `m2_cli` will wire up foreground execution and negative checks.
     Positive CLI cases and their acceptance still depend on Q3.
   - At `acd5604` I ran `./scripts/check` on main. Passed all 335 Rust
     tests, 32 simulated browser tests and one live Chromium test.
     Both worktrees were then based on this commit. For the CLI
     I built `cargo build --locked -p akaito-daemon --bin akaito`
     and verified bilingual help, rejection of an unsafe storage
     directory by pair, repo add and run, and invalid JSON handling
     without disclosing a path or writing the database. Running the
     earlier four CLI cases plus
     `run_rejects_invalid_script_settings_before_opening_storage`
     passed all five. Three positive tests were filtered.
   - `review_m2_full` cleared `m2_full` in `21e5ed6`. I ran the
     locked Rust workspace checks and build with 336 tests passing.
     `cargo test --locked -p akaito-server --test daemon_link -- full::`
     passed and I repeated its final binary 14 more times. Two owner
     sessions, paired server and driver, local MCP, approval, queued
     Korean follow-up, review request, continuation, history loss,
     completion notices and joined shutdown on revocation all worked.
     The fake made no edits. The test wrote separate unstaged edits
     to the disposable checkout and the retained worktree, then
     verified the contents and branch of both.
   - I also exercised `akaito pair` against a live loopback server
     with a real test code and five unsafe directory choices. No
     machine was created and no checkout files changed. A scripted
     peer could still redeem the same code exactly once. Revocation
     took effect on its live link. This proves CLI rejection only.
   - `review_m2_run` found output writes could panic on a closed pipe.
     I reproduced exit 101 on both help and a usage error. `m2_cli`
     corrected this and added recovery guidance if the server issues
     a credential but local persistence fails. The reviewer cleared
     both changes. I verified exit 0 for help and 1 for bad arguments
     with no backtrace even under `RUST_BACKTRACE=1`. I repeated the
     five unsafe-directory checks against the server after this fix.
4. Test the actual binaries in disposable repositories, including
   registration, isolation, journal replay, progress, human approval,
   continued work on a retained checkout and revocation. Only start
   M3 after the complete gate passes on main.

### M2 decisions

- The machine binds one data directory to one server and workspace.
  `akaito pair CODE` redeems a short-lived single-use code. Use TLS
  except on loopback. An authenticated link receives a new connection
  ID. Recheck generation and revocation in the same transaction as all
  effects, including tool calls. Reject stale link cleanup.
- `akaito repo add .` registers a local Git root. Keep paths local.
  A private data directory and exclusive process lock protect the
  daemon. Pin the checkout and base before creating a worktree.
  Preserve edits and unmerged commits. No automatic deletion.
- The local relay authenticates a private Unix socket per runtime
  session. `akaito mcp` uses stdio and a short-lived local capability
  in the child environment. The model never receives the daemon or
  run credential. The server still reauthorizes every tool call.
- Save commands before acknowledging, then require launch confirmation.
  Send stops first, including for never-admitted attempts. A saved
  stop prevents a late start. Commit the next contiguous event and
  effects together, acknowledge the stored cursor on gaps and replay.
  Preserve uncertain ownership and never automatically relaunch.
- The existing message and approval IDs are durable command IDs for
  follow-ups and responses. Confirm delivery only on runtime acceptance.
  On successful completion with queued human input, prompt again within
  the same attempt. Stop, crash and agent notices never auto-continue.
  Deny expired approvals even offline. User approval always comes from
  the verified owner.

## Gate history

**M3 passed on main at `b4d4d5b` on 2026-12-26 06:50 UTC.**
I ran `./scripts/check` in the same private test environment. Formatting,
Clippy, frozen install, lint, TypeScript, both builds, all 346 Rust
tests, 140 browser and client tests and three live Chromium integrations
passed without skips. The live story used the actual server, daemon and
scripted runtime. The account restart and M2 workflow passed again.
The build no longer reports a large chunk. All 84 reference images
matched the reviewed matrix. The only visible application difference was
the origin's test port in the pairing command. See `test-results/web-layout/`
after running the gate for the individual and side-by-side screenshots.

**M2 passed on main at `e360b06` on 2026-12-26 04:32 UTC.**
I ran `./scripts/check` with a private `TMPDIR` outside Git. Formatting,
Clippy, frozen Bun install, lint, TypeScript, builds, 346 Rust tests,
32 simulated browser tests and two live Chromium tests passed. No
skips. The daemon test covers pairing, rejecting replay, registration,
workspace isolation, scripted MCP actions, progress, approval, results,
notices, continuation on a retained worktree, revocation and rejected
reconnection. It writes the retained edit itself between attempts.
The fake cannot edit files. Vite still reports a large chunk.

**M1 passed on main at `d7c1fc6` on 2026-12-25 20:22 UTC.**
I ran `./scripts/check` and verified 86 Rust tests, 32 simulated browser
tests and one live account isolation and restart test. No skips.
Formatting, lint, builds and the frozen install passed. The Vite chunk
size warning remains for M3.

I also ran the disposable `m1_probe` Node script in sandboxed Chromium
on the built server three times in its worktree and once after merging.
The probe used two real Pyratite sessions and only seeded synthetic
machine and repository IDs. Eleven workers received distinct names,
simultaneous starts and a mention shared one command and the separate
chat remained available. Identical receipts survived restart and an
account switch blocked a stale write. No runtime was launched for M1.

**M0 passed on main at `30fedd5` on 2026-12-25 19:14 UTC.**
I ran `CARGO_BUILD_TARGET_DIR="$PWD/test-results/m0 custom target" ./scripts/check`.
Rust formatting, Clippy, tests and build, Bun frozen install, Prettier,
lint, TypeScript, Vite and both Playwright suites passed. All 17 Rust
tests, 32 simulated browser tests and one real Chromium integration
test passed. No tests skipped. The gate logged the exact custom binary.
The live test registered two users in English and Korean, checked
isolation, stopped the process, started another with the same SQLite
files, checked persistence, signed out and signed in with passwords.

## M1 product model

### Plan and decisions

1. Commit the schema, typed requests and authorization transaction before
   parallel work. Then build departments, reads and runs separately.
   Integrate them before implementing the issue operations, followed by
   the HTTP and agent entry points. Use test-only machine IDs until M2.
2. Verify owner or live run, target and request before replay. Remember
   every accepted key, including an additional request for an active
   attempt. A delayed retry must never start a second run. Use SQLx
   `BEGIN IMMEDIATE` to serialize authorization, limits, effects and
   receipt writes. Keep all non-database I/O outside the transaction.
3. Resolve mentions once by workspace, department and issue. Store
   original text, Unicode scalar ranges and actor IDs. Resolve current
   display names on read. ICU NFKC, full case folding and collapsed
   whitespace define uniqueness. Reserve the department name even with
   an override so it remains mentionable and can be restored.
4. One shared Start operation accepts a human request, a human mention
   or a coordinator tool. A child's actor is the worker and its parent
   is the coordinator run if applicable. Preserve the initiating human.
   SPEC §5 limits a worker to its issue and precludes opening one.
   Test the rejection as well as attribution. Home chat has a separate
   session so busy issue workers cannot block the coordinator.

### Implementation and verification

Substantial changes were independently reviewed. I checked the diffs
and ran the following Rust checks, adding the build on integration.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
```

- `m1_schema` delivered `6ba813e` with 24 passing tests. All 15 business
  tables and their references have workspace scope. The upgrade passed
  integrity and foreign key checks. Tests cover immutable identities,
  mismatched run attribution and duplicate starts. `server/build.rs`
  watches the directory for added SQLx migrations.
- `m1_contract` delivered `49eefe6` with 32 tests. See docs/product.md.
  Strict JSON objects reject duplicate fields and forged authority.
  Settings replacements require all fields to prevent an unintended
  reset of a coordinator override or run limit.
- `m1_scope` delivered `098296f`. Require the verified workspace, daemon,
  run and credential before allowing a tool, even during replay.
  Only its hash is stored. At `0fc6415`, `./scripts/check` passed all
  40 Rust and 33 browser tests.
- `m1_runs` delivered `c1cb900` with 52 tests. Admission records
  `started_at`. A stop before admission keeps the issue locked without
  taking a department slot. I reproduced this with two machines.
  Delayed acknowledgements cannot restore authority during approval.
  Unknown ownership holds the slot and checkout. A proven interruption
  requires a new human request. Neither state restarts automatically.
- `m1_departments` delivered `ec7ede5` and merged at `2e7b5b9` with
  67 tests. Repeated the concurrent worker naming test five times.
  Regressions cover Unicode marks, joiners, Arabic punctuation, quoted
  emails and prose. Results have at most 64 resolved mentions. Excess
  tokens remain text. The completion transaction distinguishes a clipped
  domain from a literal ellipsis, including replay.
- `m1_views` delivered `dada4dc`, merged at `049fd41`. UUID cursors
  are checked within their exact stream before seeking a page of 50.
  Mixed-session and sibling-issue cases pass. In local SQL probes,
  a deep page in 500,000 messages took about 0.13 ms with a range
  seek. Partial indexes reduced the admission query from about 300 ms
  to 0.1 ms with 100 queued attempts among 25,000 runs. A live Chromium
  M0 upgrade preserved the session, workspace and actor across all
  three migrations. At `80ff0cd` all 74 Rust and 33 browser tests passed
  with `./scripts/check`.
- `review_m1_integration` found an invalid outcome after a stop before
  admission. `m1_runs` fixed it at `de16242`. Only cancellation can
  be confirmed in this state. All 75 tests passed, including a check
  for zero SQLite changes before rollback of an invalid report.
- `m1_issues` delivered `32c0e3a`, merged at `5b5ab8c`.
  I ran `cargo test --locked --test product_issues -- concurrent_`
  eight times. The Start race and coordinator quota race passed each
  time. The fifth issue remains replayable. A new run of the same
  coordinator receives a new quota. Forced failures on both command
  insertion and receipt insertion leave no partial start. Separate home
  chat is admitted even when both issue slots are full. Human follow-ups
  remain queued until the runtime can confirm delivery.
- `m1_api` mounted the product routes under the authenticated workspace.
  The dispatcher uses the same typed operation for authorization and
  execution. Agent tools are internal and decode the original bytes so
  duplicate JSON fields remain detectable. I ran formatting, Clippy,
  all 86 Rust tests and the build in the worktree. The integration
  tests cover real Pyratite accounts, identity changes, cursor scope,
  role checks, replay, actor renames and credentials after a run ends.
  `review_m1_api` cleared this change before the merge.

## M0 foundation

Started at `bbfeac9` on `main`. The owner answered
Q1 and Q2 in QUESTIONS.md at 18:44 UTC. The reviewed contract and sign-in
shell are committed. The server, workspace browser and full gate are merged.

### Preflight

- Read SPEC.md, AGENTS.md, PROMPT.md and design/DESIGN.md. Opened
  design/layout.html in sandboxed Chromium at 1440 × 900.
- Three subagents completed independent probes. Their scratch directories
  under `test-results/preflight/` are ignored. I inspected the probes and
  reran the checks. These are environment checks, not milestone gates.
- `rustc --version`, `cargo --version`, `bun --version` and `node --version`
  found Rust 1.101 nightly, Cargo 1.101 nightly, Bun 1.4.3 and Node 26.15.1.
  A Python socket bound, listened, connected and accepted on 127.0.0.1.
- `git worktree add -b akaito/m0-contract .worktrees/m0-contract HEAD`
  failed on the read-only Git mount. No branch was created. Staging
  these notes failed on `.git/index.lock`. Automatic approval review
  rejected the Git write. The owner then explicitly authorized local
  Git operations with the limits in Q1.
- In a disposable fixture under `test-results/preflight/git-local`,
  `git init -b main`, a local fixture commit, `git worktree add -b akaito/probe ../issue HEAD`
  and `git worktree remove ../issue` succeeded. This verifies that a daemon
  test can exercise Git in a new repository. Akaito's own Git metadata
  remains read-only.
- `check_auth` downloaded published Pyratite 0.1.0, with defaults off and
  `sqlite`, `embedded`, `router` on. In `test-results/preflight/rust`,
  `CARGO_HOME="$PWD/cargo" TMPDIR="$PWD" CARGO_PROFILE_DEV_DEBUG=0 cargo run -j 4 --locked`
  passed with Axum 0.8.9 and SQLx 0.8.6. Registration, password login,
  session extraction, logout and rejection of revoked cookies all worked.
- `check_web` verified Bun downloads, including React 19, Charlotte Labs
  0.1.5, Framer Motion 12, Pyratite client 0.4.1 and auth-react 0.3.0.
  In `test-results/preflight/web`, `bun run vite build` and
  `bun run tsc --noEmit --strict --target es2022 --moduleResolution bundler --module esnext --types vite/client check.ts`
  passed. `TMPDIR="$PWD/tmp" HOME="$PWD/home" XDG_CONFIG_HOME="$PWD/config" node browser.mjs`
  captured all seven reference screens using sandboxed system Chromium.
- `check_codex` and I each used a new disposable repository. Codex 0.180.0
  passed `codex app-server generate-json-schema --out schema` and the
  `initialize` / `initialized` exchange over `codex app-server --stdio`.
  The separate workspace-write sandbox probe failed twice before launching
  `true`. See Q2. No external model check before M5.

### Plan and decisions

1. Settle the M0 workspace schema, HTTP contract and migration tests first.
   Use one Axum server, embedded Pyratite with SQLite and a separate
   application SQLite file so the two migration histories stay independent.
   Use the verified Pyratite identity to select the owner of each workspace.
   Scope actor references by workspace and enforce them with foreign keys.
   `cargo tree --locked --workspace -e features -i pyratite` confirms
   exactly the three required features. `cargo tree --locked --workspace -i libsqlite3-sys`
   shows both database clients use version 0.30.1.
2. Mount the published browser router at `/auth` on the same origin as
   `/api` and the built web app. Test registration, logout, password sign-in,
   session expiry or revocation, CSRF checks and two-account isolation using
   real embedded SQLite. Reject foreign workspace IDs as missing.
3. Build the bilingual sign-in and workspace entry with React 19, Vite,
   Tailwind 4, Charlotte and the Pyratite packages using Bun. Check an actual
   browser login against the server and compare the UI with the reference.
4. Get independent reviews of each substantial diff, verify fixes and run
   all format, lint, test, build and browser commands before closing M0.

### Change status

- `foundation_contract` prepared the schema, API types, migration tests
  and docs/api.md. The two workspace actor references are deferred until
  commit, so a single transaction must create both the owner and system
  actors in the right roles. `review_contract` found two problems. I
  reproduced both and the author fixed them. The reviewer cleared the
  changes. The extractor now rejects arrays, duplicate and unknown
  fields with 422. The SQL tests check exact identity trigger failures
  even when a transaction updates the parent reference first.
- I ran `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`
  and `prettier --check PROGRESS.md QUESTIONS.md docs/api.md`. All passed,
  including six tests. The tests cover reopening a migrated file, two
  pooled connections, invalid workspace and role references, immutable
  identities, request validation and response serialization. They do not
  yet prove HTTP isolation.
- The local documentation commit `c3ebbdd` and contract commit `821970c`
  succeeded with the owner's Git authorization.
- `auth_web` prepared sign-in in `2fb4c19` with the published Pyratite browser
  interface. I ran `cd web && bun install --frozen-lockfile && bun run format:check && bun run lint && bun run build && bun run test`.
  All 14 browser tests passed with simulated responses. This is separate
  from the pending server integration test.
- `review_auth_web` compared 24 sign-in and registration screenshots
  with the reference forms. The two new screens extend the settings
  form because the supplied layout starts after sign-in. The author fixed
  the false logout confirmation, changed identity after sign-in and lost
  caret during validation. Tests now also check the exact registration and
  password endpoints. My two independent browser probes confirmed that an
  active session after failed logout offers a retry and a different account
  after sign-in is not displayed. The reviewer rechecked subsequent fixes
  for a changed identity during logout and missing identity fields in
  successful responses.

### Server and workspace browser

The M0 worktrees under `.worktrees/` use branches named `akaito/<worktree>`.
Both sides follow docs/api.md, updated in `67edd1f`.

- `m0_http` in `m0-http` delivered `e296c3e` on main with the Axum
  server, published Pyratite router, workspace
  handlers and two-identity integration tests. Run `akaito-server` from
  the repository root. Use `AKAITO_BIND` (default `127.0.0.1:3210`),
  `AKAITO_ORIGIN` (default `http://localhost:3210`), `AKAITO_DATA_DIR`
  (default `.akaito`), `AKAITO_WEB_DIR` (default `web/dist`) and
  `AKAITO_PEPPER` (required, private and stable across restarts).
- `m0_workspace` in `m0-workspace` delivered `4628437`, merged in
  `334fa79`. The signed-in workspace entry screen checks the verified
  identity before rendering workspace data. Both worktrees are removed.
- `review_m0_http` flagged symlinks in the static web tree and a test
  with a nonexistent traversal target. The author now checks the static
  build at startup and tests against a harmless real file. Keep the
  build immutable while serving. I ran the Rust checks above plus
  `cargo build --workspace --locked` and all 17 Rust tests passed.
  Reopening a router alone does not prove a full process restart because
  Pyratite may still have a background task. Check that separately.
- `review_m0_workspace` compared the 24 workspace screenshots in both
  languages and checked the identity flows. I tested the two worktree
  builds together in Chromium at 390 px against fresh SQLite files. Two
  accounts each created a workspace, received 404 for the other account's
  workspace and received 401 after logout.
- The workspace creation request had an account-switch race. The
  cookie could change after the last session read but before the write.
  The contract now requires `X-Akaito-Expected-Identity` for that POST,
  checked against the verified identity on the server. A mismatch returns
  HTTP 412. I verified this in Chromium and in the Rust tests, which also
  check that neither table changed. I also paused a real form POST in
  Chromium, signed out and registered a second account in a second tab
  of that context, then released the POST. The browser cleared the old
  account and draft, sent only one POST and the second account still
  owned zero workspaces.
- A same-account focus check could lose the result of a successful
  creation. The author now preserves a confirmed creation until it matches
  the user's membership and warns about ambiguous writes without repeating
  them. The reviewer cleared the fix. I ran the web checks above,
  including all 32 simulated browser tests. I repeated the real two-user
  check on the merged build, and repeated the 17 Rust tests successfully.
  Vite reports a chunk above 500 kB. Revisit where to split the web
  bundle when adding full screens in M3.

### Reproducible gate

`m0_gate` delivered `30fedd5`, the gate script and a real browser test against the
built server with a fresh data directory, including a server process
restart. My initial `./scripts/check` passed in the worktree. I confirmed
a review finding from `review_m0_gate`. A configured Cargo output
directory could cause the browser to run a stale binary. The author
updated the test to use Cargo's reported executable. The reviewer
cleared the change. I verified the path with spaces and ran
`./scripts/check` in the worktree. All checks passed.
