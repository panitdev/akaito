# Native clients

Build the independent GPUI Cargo package in `desktop/` and Android Gradle
project in `android/`. Both are clients of the existing server. Use the
[session](api.md), [product](product.md), [machine](daemon-api.md) and
[ownership](browser.md) contracts. See web/src/product/model.ts for wire
fields. No native service, embedded daemon or privileged token.

## Sign in

Accept a single HTTPS origin (HTTP only for loopback development), without
userinfo, path, query or fragment. Disable redirects. Use JSON Accept and
send Origin matching the server and X-Pyratite-CSRF: 1 with JSON POSTs.

1. GET /auth/v1/login. Use its flow_id and csrf_token.
2. POST /auth/v1/flows/{flow_id}/identify with identifier and csrf_token.
3. POST /auth/v1/flows/{flow_id}/password with password and csrf_token.
   Expect 200 and a pyratite_session cookie. Use an existing account.
4. Keep the cookie in memory for that origin only. Drop the password.
   GET /api/session and select an owned workspace. Send its session's
   identity_id as X-Akaito-Expected-Identity on API writes.
5. POST /auth/v1/logout with {} on sign-out. Clear local state even if
   unreachable. Clear on 401/412 or lost workspace access. Cancel outstanding
   work and ignore stale results on account, origin or workspace changes.
   Never log secrets or save them in preferences.

## Updates

Poll visible threads, index and approvals in the foreground (about one
second), active run events by next_after (about half a second). Serialize
refreshes, bound buffers, back off on errors and refresh on receipts.
Use [browser data](browser-data.md) for paging and retry semantics. Never
auto-retry a write. Only explicit human input can decide an approval.

## Live test contract

From repository root run `scripts/native-flow COMMAND [ARGS...]` once per
client. The fixture supplies AKAITO_NATIVE_URL, AKAITO_NATIVE_USER and
AKAITO_NATIVE_PASSWORD for an existing disposable account with one workspace
and one department. Sign in, send chat, wait for the coordinator to open and
start one issue, read worker events, allow the fake request once, wait for
running, stop, await canceled, start again and await succeeded. Check actor
attribution. The fixture owns cleanup. Use only the fake runtime.

Build the web app and both CLI binaries using the clean clone commands
in the README. The harness uses web/dist, target/debug/akaito-server
and target/debug/akaito by default. Override these with AKAITO_WEB_DIR,
AKAITO_TEST_SERVER and AKAITO_TEST_DAEMON if needed. The client command
runs in the caller's directory. Use `scripts/native-flow --self-test`
to check the fixture alone, including invalid credentials and access from
a second account. Every invocation checks the resulting server records
after the client exits, including both attempts and the approving actor.
