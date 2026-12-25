# Scriptable fake runtime

Select the `fake` runtime for a test department. Leave `AKAITO_FAKE_SCRIPT`
unset for a read-only demo. Home replies in English and Korean in two
chunks over about one second. Workers show simulated progress, then stream
a bilingual result over about 2.5 seconds in total. Neither opens issues,
requests approval, runs programs or edits files.

Set `AKAITO_FAKE_SCRIPT` locally to a UTF-8 JSON file before starting the
daemon to script the demo. The daemon loads it once. Relative paths resolve
from the daemon's startup directory. A server job, prompt, issue or comment
cannot select a file or inject steps. Use a disposable test workspace.
**Tool steps really change Akaito data** through the authenticated
[local MCP server](mcp.md). No step executes shell commands.

This fixture asks the coordinator to open and start one issue. The worker
reads it, waits for a human decision and, if allowed, posts a comment and
requests review. A queued human follow-up gets a second turn. A new attempt
on the same worker skips the approval. A later home session replies directly.

```json
{
  "cancel_delay_ms": 500,
  "coordinator": [
    [
      { "type": "create_issue", "title": "Check the example", "body": "" },
      { "type": "start_issue" },
      { "type": "text", "text": "I started the issue." },
      { "type": "delay", "ms": 400 },
      { "type": "text", "text": " 이슈를 시작했습니다." },
      {
        "type": "finish",
        "outcome": "succeeded",
        "result": "I started the issue. 이슈를 시작했습니다."
      }
    ]
  ],
  "continued_coordinator": [
    [
      { "type": "echo" },
      {
        "type": "finish",
        "outcome": "succeeded",
        "result": "Received. 받았습니다."
      }
    ]
  ],
  "worker": [
    [
      { "type": "read_issue" },
      {
        "type": "progress",
        "summary": "Starting a simulation · 시뮬레이션 시작",
        "update": "Checking the example · 예시 확인 중",
        "result": "Checked the example · 예시 확인 완료"
      },
      {
        "type": "approval",
        "summary": "Continue the simulation? 시뮬레이션을 계속할까요?",
        "timeout_ms": 60000
      },
      { "type": "delay", "ms": 3000 },
      { "type": "comment", "body": "Check complete. 확인했습니다." },
      { "type": "request_review" },
      { "type": "usage", "input_tokens": 42, "output_tokens": 8 },
      {
        "type": "finish",
        "outcome": "succeeded",
        "result": "Ready for review. 검토를 요청했습니다."
      }
    ],
    [
      { "type": "echo" },
      {
        "type": "finish",
        "outcome": "succeeded",
        "result": "Follow-up received. 추가 요청을 받았습니다."
      }
    ]
  ],
  "continued_worker": [
    [
      { "type": "delay", "ms": 1000 },
      { "type": "request_review" },
      {
        "type": "finish",
        "outcome": "succeeded",
        "result": "Ready for review. 검토를 요청했습니다."
      }
    ]
  ]
}
```

## Selection and bounds

All five top-level fields are optional. Each role list contains 1–16 turns.
Each turn contains 1–128 steps and ends with exactly one `finish`. A failed
turn must be last. The first accepted prompt runs turn one. The daemon sends
the next prompt only after a successful turn and durable `turn_continues`.
A missing or exhausted list uses the read-only demo for every remaining
turn. Scripted steps never loop within a run.

A new run starts from turn one. When the local session was previously used,
a matching `continued_*` list overrides the ordinary role list. If omitted,
the ordinary list starts over, including its tool calls. The fake has no
native resume, history replay, steering or native session reference. A
fresh open after previous use reports history loss. Further turns of the
same run retain their live session.

| Step type                      | Required fields and behavior                                                                                                      |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------- |
| `text`                         | Nonempty `text`. Split at Unicode scalar boundaries into deltas of up to 16,384 scalars.                                          |
| `echo`                         | Emit the initial task or the current follow-up as text. Never echo instructions, history or relay settings.                       |
| `delay`                        | Wait `ms`, from 1 through 300,000.                                                                                                |
| `progress`                     | Nonblank `summary`, `update`, `result`. Emit one simulated tool start, update and finish with the same native ID.                 |
| `usage`                        | Report `input_tokens` and `output_tokens`, both nonnegative signed 64-bit integers.                                               |
| `approval`                     | Nonblank `summary`, `timeout_ms` from 1 through 1,800,000. Wait for one decision of kind `simulation`.                            |
| `create_issue`                 | Coordinator only. Single-line nonblank `title` of up to 240 scalars, and `body` which may be empty. Up to five creations per run. |
| `start_issue`                  | Coordinator only. Use the latest creation receipt from this turn, once.                                                           |
| `read_issue`, `request_review` | Worker only. Use the assigned issue ID.                                                                                           |
| `comment`                      | Worker only. Post a nonblank `body` to the assigned issue.                                                                        |
| `finish`                       | `outcome` is `succeeded` or `failed`. Supply the complete `result` independently of streamed text.                                |

The local regular file must fit in 256 KiB. Use JSON objects, string tags,
integer counts and integer milliseconds. Duplicate, unknown or missing
required fields, wrong types, invalid sequences and role violations reject
the entire file. Text fields other than titles and streaming `text` allow
up to 16,384 Unicode scalars. Only tab, CR and LF are allowed controls,
and titles also exclude those and U+2028/U+2029. File access errors return
`Io`. Invalid data returns `InvalidData`. Neither error echoes content or paths.

## Delivery and stopping

The [runtime contract](runtime.md) applies. One producer sends events in
order. At 16 buffered events it waits for the consumer before advancing.
A single control slot remains available for operations while a step is
blocked. The adapter rejects blank prompts, forbidden controls, initial
input over 2 MiB and follow-ups over 16,384 scalars. Only coordinator
follow-ups accept a separate list of up to 16 validated system notices.
The script never sees this context. An `echo` emits only the exact task,
and notices cannot select steps or advance the script. Attempted resume
returns `CannotResume` and steering returns `UnsupportedSteer`.

- Only `respond` for the current native ID can allow once. The journal
  owner must deliver a denial at expiry even offline. The fake waits for
  that call so the accepted outcome can be journaled. An allow at or past
  the deadline returns `false`. Wrong IDs and duplicate replies return
  `TooLate`. The tool finish records the accepted answer. Denial or expiry
  ends the turn with outcome `failed` and native reason `denied`.
- For Stop during approval, **interrupt first**. It closes the pending
  request, rejects a late allow and prevents subsequent steps. Sending an
  ordinary denial first would finish the turn as failed. Keep draining
  events until `canceled` with reason `interrupted` arrives, then close.
  `cancel_delay_ms` defaults to 500 and accepts 0 through 300,000.
  Interrupting again during this wait leaves the deadline unchanged.
- Each MCP step sends one invocation and verifies the relevant IDs in
  the reply. An error or unconfirmed result fails the turn with
  `tool_error`. No automatic retry. Interrupt, close, adapter drop or
  receiver loss releases the pending socket. This cannot undo an action
  already committed on the server. Closing the stream provides no
  terminal evidence.
