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
4. Drop the password. Save only the exact server origin, pyratite_session
   value and absolute expiry from Max-Age or Expires (Max-Age wins) in
   secure storage. Never send the cookie to another origin. Without an
   expiry keep it in memory only. If secure storage is missing, locked
   or fails, allow sign-in and explain once, without blocking, that it
   lasts only until the app closes.
   Confirm with GET /api/session. On startup with an unexpired session,
   show normal loading until confirmation, without showing sign-in.
   Reopen the last owned workspace if available, otherwise select the
   sole workspace or show the picker. Send the confirmed identity_id
   as X-Akaito-Expected-Identity on API writes. On network failure or
   5xx during confirmation at startup, keep the session, explain that
   the server cannot be reached and offer Try again and Sign out.
5. Delete the local session on sign-out even if POST /auth/v1/logout
   with {} cannot reach the server. Also delete it on API 401 or 412,
   lost workspace access, expiry, unreadable storage or before signing
   in to another account or origin. Cancel outstanding work and ignore
   stale results across account, origin and workspace changes. A late
   response must never restore a signed-out session.
   Keep secrets out of logs, errors, debug output, crash reports,
   accessibility values and preferences. Preferences may remember the
   server address and last workspace ID.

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
