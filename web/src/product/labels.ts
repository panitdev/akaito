import { language } from "../text";
import type { useRun, useWorkspace } from "./data";
import type {
  ActorKind,
  Approval,
  Department,
  Issue,
  IssueStatus,
  Mention,
  Message,
  Run,
  RunStatus,
  Runtime,
} from "./model";

const hues = [265, 165, 60, 305, 195, 235, 330, 130];

export function departmentHue(id: string) {
  return hues[Number.parseInt(id.slice(-8), 16) % hues.length];
}

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });

export function initial(name: string) {
  return graphemes.segment(name).containing(0)?.segment;
}

export function issueNumber(issue: Pick<Issue, "department_name" | "number">) {
  const name = issue.department_name;
  const short = /^\p{Script=Latin}{1,3}$/u.test(name);
  const letters = Array.from(
    graphemes.segment(name),
    ({ segment }) => segment,
  ).filter((char) => /[\p{L}\p{N}]/u.test(char));
  const prefix = short ? name : letters.slice(0, 2).join("") || initial(name);
  return `${prefix?.toUpperCase() ?? ""}-${issue.number}`;
}

export function roleLabel(
  kind: ActorKind,
  departmentName?: string,
  lang = language,
) {
  const ko = lang === "ko";
  if (kind === "worker" && departmentName)
    return ko ? `${departmentName} 작업자` : `worker in ${departmentName}`;
  return {
    coordinator: ko ? "코디네이터" : "coordinator",
    worker: ko ? "작업자" : "worker",
    human: ko ? "사용자" : "human",
    system: ko ? "시스템" : "system",
  }[kind];
}

export function endedDelivery(
  delivery: "missed" | "included",
  lang = language,
) {
  if (delivery === "included")
    return lang === "ko"
      ? "다음 작업에 함께 전달됨"
      : "Passed on with the next run";
  return lang === "ko"
    ? "전달되지 않았습니다. 작업을 계속하면 함께 전달됩니다."
    : "Not delivered. Continue the work to pass it on.";
}

export function runtimeLabel(runtime: Runtime, lang = language) {
  return {
    codex: "Codex",
    opencode: "OpenCode",
    fake: lang === "ko" ? "시뮬레이션" : "Simulation",
  }[runtime];
}

export type Status = IssueStatus | RunStatus | "stopped" | "waiting_machine";

// Both are "canceled" on the wire. Stopping a run leaves its issue open.
export function runState(status: RunStatus) {
  return status === "canceled" ? "stopped" : status;
}

type PendingIndex = Pick<
  ReturnType<typeof useWorkspace>,
  "approvals" | "loading" | "error" | "partial"
>;

// A decision leaves the pending list before the machine acknowledges
// it. Only a complete, successful list can establish that absence.
function pendingState(
  runId: string | undefined,
  index?: PendingIndex,
  closed?: Set<string>,
) {
  return runId &&
    index &&
    !index.loading &&
    !index.error &&
    !index.partial.approvals &&
    !index.approvals.some((a) => a.run_id === runId && !closed?.has(a.id))
    ? "waiting_machine"
    : "waiting_approval";
}

export function matchesRun(
  run: Run,
  issueId: string | null,
  request: Approval,
) {
  return (
    request.run_id === run.id &&
    request.actor_id === run.actor.id &&
    request.department_id === run.actor.department_id &&
    request.issue_id === issueId
  );
}

export function awaitingResponse(request: Approval) {
  return request.responded_at === null && request.withdrawn_at === null;
}

// A receipt settles exactly one request. A newer request on the same
// run can reach the index before its history refresh succeeds.
export function approvalState(
  run: Run,
  issueId: string | null,
  progress: Pick<ReturnType<typeof useRun>, "approvals" | "error">,
  index: PendingIndex,
  now = Date.now(),
) {
  if (run.status !== "waiting_approval") return;
  const closed = new Set<string>();
  let waiting = false;
  for (const request of progress.approvals) {
    if (!matchesRun(run, issueId, request)) continue;
    if (request.decision === null && request.expires_at > now)
      return progress.error ? pendingState(run.id, index) : "waiting_approval";
    closed.add(request.id);
    waiting ||= awaitingResponse(request);
  }
  if (
    !index.error &&
    !index.loading &&
    index.approvals.some(
      (a) =>
        matchesRun(run, issueId, a) && a.expires_at > now && !closed.has(a.id),
    )
  )
    return "waiting_approval";
  if (waiting) return "waiting_machine";
  return pendingState(run.id, index, closed);
}

export function issueState(
  issue: {
    status: IssueStatus;
    latest_run: { status: RunStatus; id?: string } | null;
  },
  index?: PendingIndex,
): Status {
  const run = issue.latest_run;
  if (!run) return issue.status;
  switch (run.status) {
    case "waiting_approval":
      return pendingState(run.id, index);
    case "succeeded":
    case "failed":
    case "canceled":
    case "interrupted":
      return issue.status === "in_progress"
        ? runState(run.status)
        : issue.status;
    default:
      return run.status;
  }
}

export function matchesRequest(issue: Issue, approval: Approval) {
  const run = issue.latest_run;
  return (
    issue.department_id === approval.department_id &&
    issue.worker?.id === approval.actor_id &&
    run?.status === "waiting_approval" &&
    matchesRun(run, issue.id, approval) &&
    run.ended_at === null
  );
}

export function issueCardState(
  issue: Issue,
  index: PendingIndex & { departments: Department[] },
  department?: Department,
  lang = language,
) {
  const ko = lang === "ko";
  const status = issueState(issue, index);
  let hint: string | undefined;
  switch (status) {
    case "waiting_approval":
      if (
        !index.error &&
        !index.loading &&
        index.approvals.some(
          (a) => matchesRequest(issue, a) && a.kind === "command",
        )
      )
        hint = ko ? "명령 실행 요청" : "Wants to run a command";
      break;
    case "in_review":
      hint = ko ? "검토 준비 완료" : "Ready to review";
      break;
    case "queued": {
      const current =
        department?.id === issue.department_id
          ? department
          : index.departments.find((d) => d.id === issue.department_id);
      if (current && current.active_runs >= current.run_limit)
        hint = ko ? "실행 자리가 나면 시작" : "Starts when a slot is free";
      break;
    }
    case "open":
      if (!issue.latest_run) hint = ko ? "시작 전" : "Not started";
  }
  return { status, hint };
}

export function statusLabel(status: Status, lang = language) {
  const ko = lang === "ko";
  return {
    open: ko ? "열림" : "Open",
    in_progress: ko ? "진행 중" : "In progress",
    in_review: ko ? "검토 중" : "In review",
    done: ko ? "완료" : "Done",
    canceled: ko ? "취소됨" : "Canceled",
    queued: ko ? "대기 중" : "Queued",
    starting: ko ? "시작 중" : "Starting",
    running: ko ? "실행 중" : "Running",
    waiting_approval: ko ? "승인 필요" : "Needs approval",
    waiting_machine: ko ? "머신 응답 대기 중" : "Waiting for the machine",
    canceling: ko ? "중지 중" : "Stopping",
    succeeded: ko ? "성공" : "Succeeded",
    failed: ko ? "실패" : "Failed",
    stopped: ko ? "중지됨" : "Stopped",
    interrupted: ko ? "중단됨" : "Interrupted",
    unknown: ko ? "상태 불명" : "Unknown",
  }[status];
}

// Compare local calendar dates independently of daylight saving offsets.
function localDay(timestamp: number) {
  const date = new Date(timestamp);
  return (
    Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000
  );
}

export function relativeTime(
  timestamp: number,
  compact = false,
  now = Date.now(),
  lang = language,
) {
  const ko = lang === "ko";
  const minutes = Math.floor((now - timestamp) / 60_000);
  if (minutes < 1) return ko ? "방금" : "now";
  const hours = Math.floor(minutes / 60);
  const days = hours < 24 ? 0 : localDay(now) - localDay(timestamp);
  if (days === 1) return ko ? "어제" : "Yesterday";
  const [daysUnit, hoursUnit, minutesUnit] = ko
    ? ["일", "시간", "분"]
    : [" d", " h", " min"];
  const span = days
    ? days + daysUnit
    : hours
      ? hours + hoursUnit
      : minutes + minutesUnit;
  return compact ? span : span + (ko ? " 전" : " ago");
}

export function mentionParts(body: string, mentions: Mention[]) {
  if (mentions.length === 0) return [body];
  // Server ranges are ordered and count Unicode scalars, not UTF-16 units.
  const chars = Array.from(body);
  const parts: (string | Mention)[] = [];
  let cursor = 0;
  for (const mention of mentions.slice(0, 64)) {
    const { start, end } = mention;
    if (
      !Number.isInteger(start) ||
      !Number.isInteger(end) ||
      start < cursor ||
      end <= start + 1 ||
      end > chars.length ||
      chars[start] !== "@"
    )
      continue;
    if (cursor < start) parts.push(chars.slice(cursor, start).join(""));
    parts.push(mention);
    cursor = end;
  }
  if (cursor < chars.length) parts.push(chars.slice(cursor).join(""));
  return parts;
}

// Owner run views omit native_stop_reason. Match only the exact terminal
// results written by builtin/turn.rs, never arbitrary assistant prose.
export function providerFailure(body: string, lang = language) {
  const ko = lang === "ko";
  switch (body) {
    case "API key rejected. API 키가 거부되었습니다.":
      return {
        code: "key_rejected",
        message: ko
          ? "제공업체가 API 키를 거부했습니다. 설정에서 키를 교체하세요."
          : "The provider rejected the API key. Replace it in settings.",
        settings: true,
      };
    case "Limit reached. 사용 한도에 도달했습니다.":
      return {
        code: "limit_reached",
        message: ko
          ? "사용 한도에 도달했습니다. 잠시 후 더 짧은 요청으로 다시 시도하세요."
          : "The usage limit was reached. Wait a bit and try a shorter request.",
        settings: false,
      };
    case "Model unavailable. 모델을 사용할 수 없습니다.":
      return {
        code: "model_unavailable",
        message: ko
          ? "이 모델을 사용할 수 없습니다. 설정에서 다른 모델을 선택하세요."
          : "This model is unavailable. Choose another model in settings.",
        settings: true,
      };
    case "Provider unreachable. 제공업체에 연결할 수 없습니다.":
      return {
        code: "provider_unreachable",
        message: ko
          ? "제공업체에 연결할 수 없습니다. 잠시 후 다시 시도하세요."
          : "Couldn’t reach the provider. Try again in a few minutes.",
        settings: false,
      };
  }
}

export function deliveryLabel(
  message: Message,
  current: Run | null,
  canSteer: boolean | null,
  lang = language,
) {
  const t = (en: string, ko: string) => (lang === "ko" ? ko : en);
  if (message.actor.kind !== "human") return null;
  if (message.delivery === "none") return t("Comment only", "댓글로만 저장됨");
  if (message.delivery === "included" || message.delivery === "missed")
    return endedDelivery(message.delivery, lang);
  if (message.delivery === "delivered") return t("Delivered", "전달됨");
  if (
    !current ||
    current.id !== message.delivery_run_id ||
    current.ended_at !== null ||
    current.status === "unknown" ||
    current.status === "canceling"
  ) {
    return t("Delivery unconfirmed", "전달 여부 미확인");
  }
  switch (message.delivery) {
    case "steer":
      return t("Sending now · unconfirmed", "지금 전달 중 · 미확인");
    case "prompt":
      return t("Prompt · unconfirmed", "요청 · 전달 미확인");
    case "queued":
      return canSteer === false
        ? t("Queued for the next turn", "다음 턴에 전달 대기 중")
        : t("Queued for delivery", "전달 대기 중");
  }
}

export function decisionText(
  request: Approval,
  remaining: number,
  lang = language,
) {
  const ko = lang === "ko";
  if (request.decision === null) {
    if (remaining <= 0)
      return ko
        ? "승인 기한이 지났습니다. 기록된 결정을 확인해 주세요."
        : "The approval deadline passed. Check the recorded decision.";
    return ko
      ? "현재 이 요청에 응답할 수 없습니다."
      : "This request isn’t available for a decision.";
  }
  const choice = {
    allow_once: ko ? "한 번 허용하셨습니다." : "You allowed this once.",
    deny: ko ? "거부하셨습니다." : "You denied this request.",
    expired: ko
      ? "요청이 만료되어 자동으로 거부되었습니다."
      : "The request expired and was denied automatically.",
    canceled: ko ? "요청이 취소되었습니다." : "The request was canceled.",
  }[request.decision];
  let result: string;
  if (request.withdrawn_at !== null) {
    result = ko
      ? "런타임에서 요청을 철회했습니다."
      : "The runtime withdrew the request.";
    if (request.decision === "canceled") return result;
  } else if (request.responded_at === null) {
    result = ko
      ? "머신의 응답이 아직 없습니다."
      : "No response from the machine yet.";
  } else if (request.allowed === null) {
    result = ko
      ? "머신이 응답했지만 결과는 알 수 없습니다."
      : "The machine responded without reporting the outcome.";
  } else if (request.allowed) {
    result = ko ? "머신에서 허용했습니다." : "The machine allowed it.";
  } else {
    result = ko ? "머신에서 거부했습니다." : "The machine denied it.";
  }
  return choice + " " + result;
}

export function countdown(ms: number, lang = language) {
  const ko = lang === "ko";
  const minutes = ms >= 60_000;
  const n = Math.ceil(ms / (minutes ? 60_000 : 1000));
  return ko
    ? `${n}${minutes ? "분" : "초"} 후 자동 거부`
    : `Denied automatically in ${n} ${minutes ? "min" : "sec"}`;
}
