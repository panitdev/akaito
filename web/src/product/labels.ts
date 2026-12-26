import { language } from "../text";
import type { useWorkspace } from "./data";
import type {
  ActorKind,
  Issue,
  IssueStatus,
  Mention,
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

export function issueState(
  issue: {
    status: IssueStatus;
    latest_run: { status: RunStatus; id?: string } | null;
  },
  index?: Pick<
    ReturnType<typeof useWorkspace>,
    "approvals" | "loading" | "error" | "partial"
  >,
): Status {
  const run = issue.latest_run;
  if (!run) return issue.status;
  switch (run.status) {
    case "waiting_approval":
      // A decision leaves the pending list before the machine acknowledges
      // it. Only a complete, successful list can establish that absence.
      return run.id &&
        index &&
        !index.loading &&
        !index.error &&
        !index.partial.approvals &&
        !index.approvals.some((a) => a.run_id === run.id)
        ? "waiting_machine"
        : run.status;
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
