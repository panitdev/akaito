# Codex app-server contract

Use the installed CLI's stdio protocol. For 0.180.0, generate the reference
with `codex app-server generate-json-schema --out schema` in a disposable
repository. The schemas are build references only. The shared
[adapter](runtime.md), [journal](journal.md), [relay](mcp.md) and
[link](protocol.md) contracts still apply.

## Local selection

By default [`akaito run`](daemon.md#run-in-the-foreground) offers only
`fake`. To add `codex`, set `AKAITO_CODEX_BIN` to an absolute path to a
trusted local executable. Installation symlinks are allowed. The CLI
checks the file and execute access before opening storage. The daemon
rechecks them on login and launch. Only a Codex job selects this adapter.
No remote executable, paths, environment, sandbox settings or model
switches. Unsupported runtime IDs stay unavailable.

Use `runtime::codex::Codex::new(executable: PathBuf)` once per run.
Implement `Adapter` with stdio MCP over Akaito's private Unix relay.
Start the child in the verified checkout. Keep normal installed login
handling inside Codex. Do not inspect credentials, pass Akaito secrets
to shell commands, inherit server settings or log raw native messages.

## Open and submit

- Initialize over bounded JSON lines. Use `thread/start` or `thread/resume`
  with a local UUID. Bind the returned thread to the same checkout. Only
  a definite resume rejection permits opening fresh with lost history.
- Request `workspace-write`, no additional writable roots, no network,
  exclude both temporary roots and require `on-request` with reviewer
  `user`. Check effective settings before prompting. Keep the same
  restrictions for every turn. Reject mismatches before any model work.
- Disable unrelated apps, plugins, hooks and delegation. Provide
  `mcp_servers.akaito` in the thread config with the executable, single
  `mcp` argument and [relay-only environment](mcp.md#local-transport).
  An empty config table can merge with installed servers. Check the
  thread's actual MCP inventory and role tools before submitting.
- Send the validated initial or continuation prompt. Match the thread,
  turn and request IDs. Confirm acceptance before returning from
  `turn/start` or `turn/steer`. Use `turn/interrupt` for Stop. Serialize
  event delivery.
  The adapter allows 35 seconds to open, including initial MCP inventory,
  and four seconds per active command. The [runner](runner.md#bounds)
  enforces outer limits of 40 and five seconds respectively.

## Evidence

Stream agent text, safe tool progress and usage. Preserve the final
answer and native stop reason. Keep raw tool output, local paths,
internal reasoning, credentials and native diagnostics private.
Route command and file approval requests to Akaito with enough detail
for the owner to decide. Codex 0.180.0 can also ask before an Akaito
MCP call. Only present a confirmation for a matching in-flight tool on
the same thread and turn. The approval kind is `mcp`. The summary has
three lines with a bilingual label, the tool name and a compact JSON
object of reviewable arguments. Exclude service metadata. Decline other
forms, URL prompts and requests that cannot be safely displayed.
Never grant missing, expired or unsupported
requests. A matching human grant applies once. Only confirm delivery
after native resolution. No rule, session or persistent grants.

A terminal notification ends the turn. Interrupt submission, closing
stdio or reaping the CLI cannot prove all work stopped. On ambiguous
loss retain the reservation and report unknown. Never relaunch on
reconnect. Close the local relay and reap owned children on shutdown.

## M5 proof

Run the opt-in check in a new disposable repository with an existing
Codex login. Exercise coordinator creation and Start, named worker
attribution, streamed edits, explicit Continue, approval and Stop.
Keep the original checkout unchanged. If Codex requests confirmation
for `create_issue` or `start_issue`, wait for a separate manual decision
on each specific action. No automatic grants. The normal
offline gate uses scripted peers and must never launch a signed-in agent.

Use two terminals at the repository root after building the debug
binaries and web app. The real check uses the installed login and may
consume model usage. In the first terminal, choose a short temporary
path with no Git ancestor and start the harness.

```sh
export TMPDIR="$(mktemp -d /var/tmp/ak.XXXXXXXX)"
export AKAITO_TEST_SERVER="$PWD/target/debug/akaito-server"
export AKAITO_TEST_DAEMON="$PWD/target/debug/akaito"
cd web
AKAITO_LIVE_CODEX=1 bun run playwright test --config playwright.codex.config.ts
```

Within two minutes, set `fixture` in the other terminal to the printed
absolute path ending in `m5-…`. Start the daemon in its new repository.

```sh
daemon="$PWD/target/debug/akaito"
codex_bin="$(command -v codex)"
(cd "$fixture/repo" && AKAITO_DAEMON_DIR="$fixture/d" AKAITO_CODEX_BIN="$codex_bin" "$daemon" run)
```

In the first terminal, check each requested operation on the disposable
issue. Enter its displayed code only to allow that one request. Any other
answer denies it. The worker's separate command test requires a denial
and the harness sends it. It checks for progress before the decision
and verifies that the denied command left no file. The final attempt
requires util-linux `flock` in the sandbox and on the test host. The
harness waits for the command to hold a lock, requests Stop and checks
that the same lock becomes available before the sleep could finish.
A cancellation record alone cannot pass this check.

After the daemon reports revocation and exits, confirm its exit from
the second terminal with `touch "$fixture/exited"` within two minutes.
The harness removes a successful fixture. On failure, keep the fixture
private until any remaining processes have stopped and it is safe to
remove. Never use an existing checkout or a live workspace for this test.
