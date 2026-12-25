# Akaito progress

## Current milestone · M0 foundation

Started at `bbfeac9` on `main`. No gate has passed. The owner answered
Q1 and Q2 in QUESTIONS.md at 18:44 UTC. The reviewed contract and sign-in
shell are committed. Parallel M0 work is in separate local worktrees.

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

### In progress

The following worktrees under `.worktrees/` start at `2fb4c19` and use
branches named `akaito/<worktree>`. Both sides follow docs/api.md unchanged.

- `m0_http` in `m0-http` owns the Axum server, published Pyratite router, workspace
  handlers and two-identity integration tests. Run `akaito-server` from
  the repository root. Use `AKAITO_BIND` (default `127.0.0.1:3210`),
  `AKAITO_ORIGIN` (default `http://localhost:3210`), `AKAITO_DATA_DIR`
  (default `.akaito`), `AKAITO_WEB_DIR` (default `web/dist`) and
  `AKAITO_PEPPER` (required, private and stable across restarts).
- `m0_workspace` in `m0-workspace` owns the signed-in workspace entry screen and browser
  tests against the same HTTP contract. Check the verified identity
  before rendering workspace data.
- `review_m0_http` flagged symlinks in the static web tree and a test
  with a nonexistent traversal target. The author now checks the static
  build at startup and tests against a harmless real file. Keep the
  build immutable while serving. I ran the Rust checks above plus
  `cargo build --workspace --locked` and all 16 Rust tests passed.
  Reopening a router alone does not prove a full process restart because
  Pyratite may still have a background task. Check that separately.
- `review_m0_workspace` is comparing the workspace screenshots and
  checking the workspace and identity flows. I tested the two worktree
  builds together in Chromium at 390 px against fresh SQLite files. Two
  accounts each created a workspace, received 404 for the other account's
  workspace and received 401 after logout.
- The workspace creation request had an account-switch race. The
  cookie could change after the last session read but before the write.
  The contract now requires `X-Akaito-Expected-Identity` for that POST,
  checked against the verified identity on the server. A mismatch returns 412. The browser must discard a stale response after a focus change.

Next, verify the review fixes and merge both branches. Add a repeatable
real browser test against the built app in a fresh data directory, then
run all checks from main. M1 through M7 and the stretch goals have not
started.
