import { useEffect } from "react";
import { tooLong } from "./conversation";
import { useAction, useDraft, useWorkspace } from "./data";
import type { Issue, MachineStatus, MessageStream } from "./model";
import { t } from "./view/parts";
import type { ComposerProps, MentionTarget } from "./view/types";

// Use whole, delimited tokens, including the quoted forms the menu inserts.
// Never name a recipient for a prefix of an email address or a longer name.
export function mentioned(body: string, names: string[]) {
  const key = (value: string) =>
    value.normalize("NFKC").toLowerCase().trim().replace(/\s+/gu, " ");
  const tokens =
    /(?:^|[\s,;，、；،؛([{<“‘「『【（《]|(?:^|\s)["'])@(?:"((?:[^"\\\r\n]|\\["\\])*)"|([\p{L}\p{M}\p{N}\u200c\u200d]+))(?=["'>…\p{Terminal_Punctuation}\p{Pe}\p{Pf}]*(?:\s|$)|[,;，、；،؛]@)/gu;
  // A quoted local part may itself contain a complete-looking mention.
  const prose = body.replace(/"(?:[^"\\\r\n]|\\.)*"@/gu, "_@");
  const found = new Set<string>();
  for (const match of prose.matchAll(tokens))
    found.add(key(match[2] ?? match[1].replace(/\\(["\\])/g, "$1")));
  return names.filter((name) => found.has(key(name)));
}

// The server sends a message to each agent it mentions, or to the coordinator.
export function recipients(
  body: string,
  coordinator: string,
  department: string,
  workers: string[],
) {
  const names = mentioned(body, [department, coordinator, ...workers]);
  const to = workers.filter((name) => names.includes(name));
  if (!to.length || names.some((name) => !workers.includes(name)))
    to.unshift(coordinator);
  return to.join(", ");
}

function hint(
  issue: Issue,
  machine: MachineStatus | undefined,
  canSteer: boolean | null,
) {
  const run = issue.latest_run;
  const name = issue.worker?.name;
  if (machine === "offline")
    return t(
      "Messages queue until the machine reconnects.",
      "머신이 다시 연결될 때까지 메시지는 대기합니다.",
    );
  if (!run || run.ended_at !== null)
    return name
      ? t(
          "Send to " + name + " to continue.",
          name + "님에게 보내면 작업을 계속합니다.",
        )
      : t(
          "Sending starts work with a new worker.",
          "보내면 새 작업자가 작업을 시작합니다.",
        );
  if (run.status === "waiting_approval")
    return t(
      "Messages queue until work resumes.",
      "작업이 재개될 때까지 메시지는 대기합니다.",
    );
  if (run.status === "queued" || run.status === "starting")
    return t(
      "Messages queue until " + name + " starts.",
      name + "님이 작업을 시작할 때까지 메시지는 대기합니다.",
    );
  if (canSteer === true)
    return t(
      name + " can receive this right away.",
      name + "님에게 바로 전달할 수 있습니다.",
    );
  if (canSteer === false)
    return t(
      "This will queue for " + name + "’s next turn.",
      name + "님의 현재 턴이 끝나면 전달을 시도합니다.",
    );
  return t(
    "This will queue for " + name + ".",
    name + "님에게 전달할 때까지 메시지는 대기합니다.",
  );
}

export function useIssueComposer(
  id: string,
  issue: Issue | undefined,
  stream: MessageStream,
  machine: MachineStatus | undefined,
  canSteer: boolean | null,
): ComposerProps | null {
  const { departments } = useWorkspace();
  const run = issue?.latest_run;
  const { draft, onDraft, held } = useDraft(id + "/" + stream);
  const action = useAction(id + "/" + stream);
  const log = stream === "log";
  const hold =
    machine === "revoked" ||
    run?.status === "canceling" ||
    run?.status === "unknown";
  // A draft begun while the worker was unavailable stays a note even if
  // the run ends during typing or an uncertain write is retried on return.
  useEffect(() => {
    if (hold && draft && !held) onDraft(draft, true);
  }, [hold, draft, held, onDraft]);
  if (!issue) return null;
  const { worker } = issue;
  const lengthProblem = tooLong(draft);
  const base = { issue_id: id, stream, body: draft };
  const retryNote =
    !lengthProblem && action.isRetry({ ...base, action: "thread_comment" });
  const retryWork =
    !lengthProblem && action.isRetry({ ...base, action: "comment" });
  const note = retryNote || (!retryWork && (held || hold));
  const blocked = !!lengthProblem || (hold && retryWork);
  const department = departments.find((d) => d.id === issue.department_id);
  const to =
    department &&
    recipients(
      draft,
      department.coordinator.name,
      issue.department_name,
      worker ? [worker.name] : [],
    );
  const mentions: MentionTarget[] = [];
  if (!hold) {
    if (department) mentions.push(department.coordinator);
    if (department?.coordinator.name !== issue.department_name)
      mentions.push({
        id: issue.department_id,
        name: issue.department_name,
        kind: "department",
      });
    if (worker) mentions.push(worker);
  }
  return {
    draft,
    onDraft: (value) => onDraft(value, hold),
    to: log ? worker : null,
    recipients: [],
    mentions,
    onTo: () => {},
    state: action.busy ? "sending" : blocked ? "blocked" : "ready",
    problem: lengthProblem ?? action.error ?? undefined,
    note:
      hold || held || retryNote
        ? t(
            "This comment won’t start work or be delivered now. Later runs may see it in the history.",
            "이 댓글은 작업을 시작하거나 바로 전달되지 않습니다. 이후 실행에서 기록을 볼 수 있습니다.",
          )
        : log
          ? hint(issue, machine, canSteer)
          : to &&
            t("To " + to + ".", to + "에게 전달됩니다.") +
              (worker && !mentioned(draft, [worker.name]).length
                ? t(
                    " Mention @" + worker.name + " to reach the worker.",
                    " 작업자에게 보내려면 @" + worker.name + "님을 멘션하세요.",
                  )
                : ""),
    async onSend(body) {
      if (blocked || action.busy || tooLong(body)) return false;
      const receipt = await action.submit({
        ...base,
        body,
        action: note ? "thread_comment" : "comment",
      });
      if (!receipt?.message_id) return false;
      return {
        animate: !retryNote && !retryWork,
        prompt: receipt.delivery === "prompt",
      };
    },
  };
}
