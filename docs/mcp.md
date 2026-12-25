# Local agent tools

Use `mcp::socket_path(store.dir())` when building the [runtime context](runtime.md).
It chooses a random name under the verified owner-only directory. An overlong
Unix socket path fails before launch. Keep the data directory short enough
for another slash and 17 ASCII bytes.

Start `mcp::Server::start(&context, calls)` before opening the adapter. Keep
the handle for that run and await `server.close()` on every exit, including
lost authority. This drops pending reply receivers and unlinks the socket
if its device and inode still match. The server also closes on a `revoked`
tool response or loss of its queue receiver. An individual `unauthorized`
call can occur during a pending approval. Reject it and let the link owner
decide when the run has ended.

## Local transport

For stdio runtimes use the executable at `context.mcp().executable` with
one argument, `mcp`. Supply `AKAITO_MCP_SOCKET` from `context.mcp().socket`
and `AKAITO_MCP_SECRET` from `mcp::secret_hex(context.mcp())` to **that
relay child only**. Keep both out of prompts, command arguments, logs,
the daemon link and other children. Neither the runtime nor the relay
receives the workspace or run credential. The scriptable fake uses
`mcp::call` over the same Unix socket.

The relay sends the 64 hexadecimal bytes of the local capability and
expects byte 1 in return before relaying stdio. Close on handshake
failure. The private socket has mode 0600. As elsewhere, agents share
the daemon's OS user and departments provide no OS-level isolation.

Send one JSON-RPC 2.0 object per UTF-8 line. Initialize with a protocol
version, capabilities and client name and version. The server supports
2024-11-05, 2025-03-26, 2025-06-18 and 2025-11-25, suggesting the last
for unknown versions. Check the reply and send `notifications/initialized`
before `tools/list` or `tools/call`. Ping is available during negotiation.
Only [tools for the run's role](product.md#agent-tools) are listed or
dispatched. Duplicate keys anywhere in a request are invalid.

## Delivery and limits

Use a bounded queue for `ToolCall` separate from runtime commands. Before
forwarding an unsent call, skip it if `reply.is_closed()`. Check that the
run remains authorized. Supply the run secret when building the
[link request](protocol.md#recovery-and-acknowledgements). Keep the
same request UUID and payload across transport retries of that invocation.
Return the server's JSON object text or stable error through `reply`.

- Each run accepts four local connections. Excess connections close.
  Authenticate within five seconds and complete initialization within
  30 seconds. Close after an hour without a complete request. Writes
  time out after five seconds. Stdio uses 8 KiB in each direction and
  stops on either EOF.
- Request lines allow 256 KiB plus 4 KiB for the envelope. Close on overflow.
  Limit JSON to 1,024 values, 32 levels and string IDs of at most 256
  bytes. Integer IDs are also supported. Tool payloads allow 256 KiB.
- Each connection has one outstanding tool call. Return `busy` for a
  second call or full queue. A dropped reply or a 30-second timeout
  returns `internal`. The outcome may be unknown. Never start another
  invocation automatically. A matching `notifications/cancelled` drops
  the waiter. It cannot undo an already committed action.
- Tool results contain JSON text in one MCP text item. Set `isError`
  for execution errors. Return `too_large` for a tool reply above 6 MiB
  or an encoded response above 8 MiB. Never truncate JSON.
- The fake client decodes the JSON text inside an MCP result separately.
  It allows up to 32,768 values and 32 levels to accommodate three full
  thread pages with up to 64 mentions per message. It returns `internal`
  for duplicate keys, invalid JSON or excess values or depth.
