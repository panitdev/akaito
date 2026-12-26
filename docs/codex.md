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
