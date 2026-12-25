# Akaito progress

## Current milestone · M1 product model

**M0 passed on main at `30fedd5` on 2026-12-25 19:14 UTC.**
I ran `CARGO_BUILD_TARGET_DIR="$PWD/test-results/m0 custom target" ./scripts/check`.
Rust formatting, Clippy, tests and build, Bun frozen install, Prettier,
lint, TypeScript, Vite and both Playwright suites passed. All 17 Rust
tests, 32 simulated browser tests and one real Chromium integration
test passed. No tests skipped. The gate logged the exact custom binary.
The live test registered two users in English and Korean, checked
isolation, stopped the process, started another with the same SQLite
files, checked persistence, signed out and signed in with passwords.

### M1 plan and decisions

1. `m1_schema` owns the migration and constraint tests in
   `.worktrees/m1-schema`. Preserve M0 data. Scope every relation by
   workspace, keep actor identities immutable and reserve retired names.
   Keep a single active worker per issue and a single active attempt per
   session and worktree. Unknown ownership must still block another start.
2. Review and commit the schema. Settle, test and commit the Rust and
   HTTP contracts before parallel implementation. Use typed browser
   actions scoped to a verified owner. Agent tools enter separately
   through the server's run-credential check. They never select an actor.
   Use direct database fixtures for machine and repository IDs at M1.
   Pairing, real delivery, approvals and execution belong to M2 or later.
3. Build department settings and names, conversation and issue operations,
   and scoped reads. A department has a repository and a runtime as in
   the supplied settings. The issue concurrency limit defaults to two.
   Home chat has its own session so busy workers cannot block it.
4. Use one transactional Start path for explicit starts, human mentions
   and coordinator tools. Persist the attempt, the command and replay
   evidence in the same transaction. Attribute every operation and keep
   history by IDs. Check role limits and retired names under contention.
5. Integrate with Axum, test real two-account access and all identity
   cases in SPEC §8. Have each substantial change independently reviewed,
   rerun affected checks and then `./scripts/check` on main. M2 through
   M7 and the stretch goals have not started. No owner questions are open.

### M1 contract decisions

- `m1_identity_plan` checked settings, chat and issue mentions against
  the spec. Reuse ICU NFKC and full case folding from M0. Reserve the
  department name as a mention even while the coordinator has another
  name. Otherwise a worker could take it and prevent clearing an override.
  Save the two settings atomically. Only a blank override restores
  automatic naming.
- Match bare whole tokens such as `@Backend` and `@한별`. Quote names
  containing spaces or punctuation as `@"Juniper 2"`. Resolve in the
  conversation once, store scalar offsets and scoped actor IDs, then
  display current names. Preserve original message text. An agent mention
  creates no work. Only the current worker is eligible to be mentioned
  as the worker of an issue.
- `m1_authority_plan` checked run authority and duplicate delivery.
  Verify actor and target before reading a replay receipt in the same
  short SQLite write transaction. Use a workspace, actor, optional calling
  run and request ID, bound to the request content. Remember every
  accepted key, including when a different key reaches an active run.
  Otherwise a delayed retry could create another run after completion.
- A human uses the workspace owner actor. A coordinator starts a child
  run under the worker actor, preserving the human initiator and the
  parent coordinator run. The corresponding activity records the caller.
  Agent tools are separate from browser routes and require a live running
  attempt with a verified credential. Retain only its hash. Workers may
  comment and request review on their issue. SPEC §5 forbids worker
  issue creation, so the §8 attribution tests must verify that rejection.
- Browser mutations use a tagged JSON action at
  `POST /api/workspaces/{workspace_id}/actions`. Require the M0 CSRF
  and expected identity headers plus a UUID `Idempotency-Key`. Provide
  scoped department and issue lists and detail reads, including the
  conversation, attempts and activity. Bound reads and use cursors for
  older records. No agent credential is accepted as browser auth.
- Use SQLx `pool.begin_with("BEGIN IMMEDIATE")` for writes. It is available
  in the locked version. Take the SQLite writer lock before checking
  identity, target state, limits, replay and names. Keep the transaction
  local to the database. A canceled operation must not commit a partial
  start.

### M1 work in progress

- `m1_schema` drafted the product migration and the upgrade, constraint
  and identity tests. SQLx needs a Cargo build script to detect new
  embedded migration files on incremental builds. `server/build.rs`
  now watches the migrations directory.
- My in-memory populated upgrade passed SQLite's integrity and foreign
  key checks. I checked each of the 15 business tables and every foreign
  key for workspace scope. The author also added a regression test.
- In a separate Chromium probe I used the saved M0 executable to register
  and create a Korean-named workspace. The new binary reopened the same
  directory. Both migrations were successful, the session, actor and
  workspace IDs were unchanged and the same person created another
  workspace and signed out.
- `review_m1_schema` and I identified missing tests for issue opener
  and run mismatch, agent activity without a run and duplicate Start
  commands. The author added those cases and the reviewer cleared them.
  I ran `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo build --workspace --locked`.
  All 24 Rust tests passed in the worktree and on main at `6ba813e`.
  The M0 to M1 browser upgrade probe also passed on main. The schema
  worktree has been removed.
- `m1_contract` delivered product request and response types, docs/product.md
  and contract tests at `49eefe6`. Human requests
  use an `action` tag, agent calls a separate `tool` tag. Limit lists to
  50 records per page. Resolve a UUID cursor within its authorized scope
  to avoid revealing global sequence numbers.
- `review_m1_contract` found that applying creation defaults to updates
  could reset a custom coordinator name and run limit during a rename.
  The author made both keys mandatory on updates and tested null, blank
  and explicit values. I confirmed that malformations, duplicate keys,
  out-of-scope agent fields and forged identity inputs fail parsing.
  Rust formatting, Clippy, all 32 tests and `prettier --check docs/*.md`
  passed. The SQLx round-trip tests include `opencode`, `in_progress`
  and `waiting_approval`.
- `m1_scope` delivered `098296f`, the common transaction
  layer for authorization, replay and activity. Verify the authenticated
  workspace, daemon and run, role, target, actor retirement, end state and
  credential before replay. Keep raw credentials out of logs, browser
  responses and storage. No public tool route.
- The shared module API is `Scope::owner_read`, `Scope::human` and
  `Scope::agent`. Write requests return `Authorized::Execute` or a saved
  receipt. The same transaction writes activity and commits the receipt.
  Only a new coordinator creation counts toward the five-issue cap.
  `review_m1_scope` checked the production layer and the tests. I ran
  the Rust formatting, Clippy and test commands above. All 40 tests
  passed. Reuse test-only fixtures in `server/tests/support` for the next
  modules. The quota test stages a fifth issue separately. Test real
  concurrent attempts, replay of the fifth and a new run by the same
  coordinator when issue creation lands.

### Parallel M1 work

Each writer has its own worktree and branch under `.worktrees/` and
`akaito/` with the same name. The schema, DTOs and scope are committed.
At their common base `0fc6415` I ran `./scripts/check`. All 40 Rust
tests and 33 browser tests passed, including the M0 live restart. M1
remains in progress.

- `m1_departments` in `m1-departments` owns department operations, worker
  naming, retirement and scoped mention resolution in `departments.rs`.
- `m1_views` in `m1-views` owns scoped department, issue and conversation
  reads in `views.rs`. Verify every page anchor against its exact stream.
- `m1_runs` in `m1-runs` owns queued attempts, admission, credential
  binding, stop, results and linked notices in `runs.rs`. Server-side
  transitions only. No daemon transport until M2.
- During integration, call `departments::store_result_mentions` in the
  `finish_run` transaction after inserting the worker or coordinator
  result. Agent results should render mentions without triggering work.
  Resolve up to 64 mentions per message. Keep excess mentions in a
  terminal result as ordinary text so a result cannot block completion.
- I read all three initial implementation diffs. A bare mention such
  as `@İpek` gets a combining mark on case folding. The department
  author is adding coverage for this and the decomposed spelling.
  The runs author is bounding long results without rejecting the terminal
  transition. An unknown run must keep the ownership lock and lose
  its tool credential. An interrupted run with proven termination can
  accept a new human request. Neither state restarts automatically.
- `review_m1_departments` found a Thai combining mark with a zero
  combining class, quoted email and prose boundaries and a possible
  partial token at a result boundary. The author fixed these, added
  Arabic punctuation and tested exact Persian and Devanagari joiners.
  Use ICU mark categories and the normalized name. I repeated the
  concurrent worker assignment test five times successfully.
  Review cleared and 54 Rust tests passed at `ec7ede5`. During the
  merge, `review_m1_runs` found one more case where a truncated result
  could produce a partial mention before the added ellipsis.
  `m1_departments` passed the truncation flag into mention resolution.
  The same stored text can now correctly distinguish a literal ellipsis
  from a clipped domain. The reviewer cleared the fix. I ran the Rust
  checks, all 67 tests and a build for the merge at `2e7b5b9`.
- `review_m1_runs` found that a stop for a never-admitted issue on an
  offline machine could hold the department's only slot. I reproduced
  that case with a second machine. Retain the issue lock until the
  daemon confirms but count only admitted cancellations against the
  department limit. Also accept identical delayed acknowledgements
  during an approval without reactivating tool authority. The author
  records `started_at` at admission and preserves it on acknowledgement.
  The reviewer cleared both fixes. Merged at `c1cb900` after formatting,
  Clippy and all 52 Rust tests. Repeated them on main with a successful
  `cargo build --workspace --locked`. The runs worktree was removed.
- `review_m1_views` cleared scoped reads. In a local in-memory
  SQLite fixture with 5,000 issues, 25,000 attempts and 25,000 messages,
  ordering indexes and selecting the page before joins cut a chat page
  from about 20 ms to 0.12 ms. A direct index range keeps a deep
  page at 0.13 ms even in a 500,000-message fixture. New cases cover
  sibling-issue cursors and paging attempts across runtime sessions.
  I also checked the query plan for admission with 100 queued attempts
  in a 25,000-run fixture. Two partial indexes keep that transaction
  short, taking about 0.1 ms in place of 300 ms for its candidate query.
  These are local SQL timings. All 47 Rust tests, formatting and Clippy
  passed at `dada4dc` in the views branch. I ran the same checks and
  a build on main for `049fd41`. All 74 Rust tests passed. My Chromium
  M0 upgrade probe also passed with migrations 1, 2 and 3. All three
  worktrees were removed.

### M1 issue and API work

1. `m1_issues` in `m1-issues` owns `issues.rs` and the issue tests.
   Use one Start transaction for a human button, a human issue mention
   and a coordinator tool. Persist the conversation, assigned worker,
   attempt, command, activity and receipt as applicable. Repeated
   requests cannot change the status again. A worker requesting review
   must not reopen a closed issue. Include rollback, concurrent starts,
   the five-issue quota and retry cases. M1 queues follow-up human
   input and makes no claim of actual runtime delivery.
2. Review, verify and merge. Then `m1_api` in `m1-api` wires the product
   routes and trusted tool dispatch to the same operations. Test two
   real Pyratite accounts, strict input and authority, all three actor
   roles, credential revocation, linked notices and isolation. No public
   tool endpoint. Verify and merge before `./scripts/check` for M1.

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
