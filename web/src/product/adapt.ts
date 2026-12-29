import { language } from "../text";
import type { useWorkspace } from "./data";
import {
  awaitingResponse,
  countdown,
  decisionText,
  deliveryLabel,
  issueState,
  issueCardState,
  roleLabel,
  matchesRequest,
  matchesRun,
  mentionParts,
  providerFailure,
  runState,
  statusLabel,
} from "./labels";
import type {
  AgentCall,
  Approval,
  DepartmentDetail,
  Issue,
  IssueDetail,
  MachineStatus,
  Message,
  Run,
} from "./model";
import type { Progress } from "./queries";
import { href, type Route } from "./routes";
import {
  delivery,
  isLive,
  issueTimeline,
  preview,
  transcript,
  type Change,
} from "./timeline";
import type {
  FrameProps,
  Group,
  IssueItem,
  IssuesPageProps,
  IssueState,
  LoadedIssuePageProps,
  LoadedQuickIssueProps,
  Status,
  Notice,
  Person,
  Reply,
  RoomProps,
  TextPart,
  TimelineItem,
} from "./view/types";

type Lang = typeof language;
type Index = Pick<
  ReturnType<typeof useWorkspace>,
  | "workspace"
  | "departments"
  | "issues"
  | "approvals"
  | "machines"
  | "loading"
  | "error"
  | "partial"
>;
type Waiting = IssuesPageProps["waiting"][number];
type Bubble = Extract<TimelineItem, { type: "message" }>;
type Exchange = Extract<TimelineItem, { type: "exchange" }>;
type Event = Extract<TimelineItem, { type: "event" }>;

// The caller owns the clock and the independently loaded histories.
type Options = {
  now: number;
  receipts?: ReadonlyMap<string, Approval>;
  history?: ReadonlyMap<string, Approval[]>;
  lang?: Lang;
  progress?: ReadonlyMap<
    string,
    Pick<Progress, "events" | "approvals" | "canSteer" | "historyLost">
  >;
  details?: ReadonlyMap<string, IssueDetail>;
  homes?: ReadonlyMap<string, DepartmentDetail>;
};

function person({ id, name, kind }: Person): Person {
  return { id, name, kind };
}

function body(message: Message | AgentCall): TextPart[] {
  return mentionParts(message.body, message.mentions).map((part) =>
    typeof part === "string"
      ? part
      : {
          mention: { id: part.actor_id, name: part.name, kind: part.kind },
        },
  );
}

const groups: Record<IssueState, Group> = {
  waiting_approval: "needs_you",
  in_review: "needs_you",
  failed: "needs_you",
  interrupted: "needs_you",
  unknown: "needs_you",
  succeeded: "needs_you",
  starting: "working",
  running: "working",
  waiting_machine: "working",
  canceling: "working",
  queued: "next",
  open: "next",
  stopped: "next",
  in_progress: "next",
  done: "done",
  canceled: "done",
};

function stateText(status: IssueState, worker: Person | null, lang: Lang) {
  const ko = lang === "ko";
  const name = worker?.name;
  if (status === "in_review")
    return ko ? "내가 보면 끝나요" : "Ready for your review";
  if (status === "succeeded")
    return ko
      ? "작업을 마쳤어요. 확인해 주세요"
      : "Work finished. Please check the result.";
  if (status === "unknown")
    return ko
      ? "아직 작업 중일 수 있어요. 머신을 확인해 주세요"
      : "Work may still be running. Check the machine.";
  if (status === "done") return ko ? "마무리했어요" : "Finished";
  if (name) {
    if (status === "waiting_approval")
      return ko
        ? `${name}님이 허용을 기다려요`
        : `${name} is waiting for permission`;
    if (status === "running")
      return ko ? `${name}님이 일하는 중` : `${name} is working`;
    if (status === "failed")
      return ko
        ? `${name}님이 막혀서 멈췄어요`
        : `${name} got stuck and stopped`;
    if (status === "interrupted")
      return ko
        ? `${name}님의 작업이 중단됐어요`
        : `${name}’s work was interrupted`;
  }
  return statusLabel(status, lang);
}

function issueItem(
  index: Index,
  issue: Issue,
  lang: Lang,
  quick = false,
  currentId?: string,
): IssueItem {
  const departmentId = issue.department_id;
  const department = index.departments.find((d) => d.id === departmentId);
  const worker = issue.worker && person(issue.worker);
  const { status, hint } = issueCardState(issue, index, department, lang);
  return {
    id: issue.id,
    number: issue.number,
    title: issue.title,
    href: href(index.workspace.id, {
      kind: "issue",
      departmentId,
      issueId: issue.id,
      view: quick ? "quick" : undefined,
    }),
    departmentId,
    departmentName: department?.name ?? issue.department_name,
    worker,
    status,
    group: groups[status],
    state:
      (status === "queued" ||
        status === "waiting_approval" ||
        status === "open") &&
      hint
        ? hint
        : stateText(status, worker, lang),
    openedBy: person(
      department?.coordinator.id === issue.opened_by.id
        ? department.coordinator
        : issue.opened_by,
    ),
    initiatedBy: person(issue.initiated_by),
    updatedAt: issue.updated_at,
    current: issue.id === currentId,
  };
}

export function groupIssues(
  index: Index,
  {
    route,
    groupBy = "state",
    lang = language,
  }: {
    route?: Route;
    groupBy?: IssuesPageProps["groupBy"];
    lang?: Lang;
  } = {},
) {
  const ko = lang === "ko";
  const currentId = route?.kind === "issue" ? route.issueId : undefined;
  const items = index.issues.map((i) =>
    issueItem(index, i, lang, false, currentId),
  );
  const labels: Record<Group, string> = {
    needs_you: ko ? "확인 필요" : "Needs you",
    working: ko ? "작업 중" : "Working",
    next: ko ? "다음" : "Next",
    done: ko ? "완료" : "Done",
  };
  const grouped: IssuesPageProps["groups"] = [];
  if (groupBy === "state") {
    for (const id of Object.keys(labels) as Group[])
      grouped.push({
        id,
        label: labels[id],
        items: items.filter((i) => i.group === id),
      });
  } else {
    // A partial department index must not hide an issue.
    const byRoom = new Map<string, IssuesPageProps["groups"][number]>();
    for (const item of items) {
      const id = item.departmentId;
      const group = byRoom.get(id) ?? {
        id,
        label: item.departmentName,
        items: [],
      };
      group.items.push(item);
      byRoom.set(id, group);
    }
    grouped.push(...byRoom.values());
  }

  // Count a waiting issue once, even with several requests. A coordinator
  // request has no issue, and a partial index can omit the requesting issue.
  const needs = new Map<string, string>();
  const indexed = new Set(items.map((i) => i.id));
  for (const item of items)
    if (item.group === "needs_you") needs.set(item.id, item.departmentId);
  for (const a of index.approvals)
    if (
      a.decision === null &&
      awaitingResponse(a) &&
      (!a.issue_id || !indexed.has(a.issue_id))
    )
      needs.set(a.issue_id ?? a.id, a.department_id);
  const rooms: FrameProps["rooms"] = index.departments.map(
    ({ id, name, coordinator }) => {
      const own = items.filter((i) => i.departmentId === id);
      const latest = own.reduce<IssueItem | undefined>(
        (last, i) => (!last || i.updatedAt > last.updatedAt ? i : last),
        undefined,
      );
      return {
        id,
        name,
        person: person(coordinator),
        href: href(index.workspace.id, { kind: "home", departmentId: id }),
        current:
          !!route && "departmentId" in route && route.departmentId === id,
        preview: latest?.state ?? null,
        at: latest?.updatedAt ?? null,
        needsYou: [...needs.values()].filter((d) => d === id).length,
        issues: own
          .filter((i) => i.group === "needs_you" || i.group === "working")
          .map((i) => ({
            ...i,
            href: href(index.workspace.id, {
              kind: "issue",
              departmentId: id,
              issueId: i.id,
              view: "quick",
            }),
          })),
      };
    },
  );
  const partial = index.partial.issues || index.partial.approvals;
  return {
    groups: grouped,
    rooms,
    needsYou: needs.size,
    needsYouPartial: partial,
    issuesPartial: index.partial.issues,
    waitingPartial: partial,
  };
}

function markDone(lang: Lang): Reply {
  return {
    id: "mark_done",
    label: lang === "ko" ? "마무리하기" : "Mark done",
    primary: true,
  };
}

function replies(item: IssueItem, lang: Lang, revoked: boolean): Reply[] {
  const ko = lang === "ko";
  const open = { id: "open", label: ko ? "이슈 열기" : "Open issue" };
  if (item.status === "in_review") return [markDone(lang), open];
  if (
    item.worker &&
    !revoked &&
    (item.status === "failed" || item.status === "interrupted")
  )
    return [
      { id: "continue", label: ko ? "이어서 하기" : "Continue", primary: true },
      open,
    ];
  return [open];
}

function actions(issue: Issue, revoked: boolean, lang: Lang): Reply[] {
  const ko = lang === "ko";
  const run = issue.latest_run;
  if (run?.status === "unknown") return [];
  if (run && isLive(run))
    return [
      {
        id: "stop",
        label:
          run.status === "canceling"
            ? statusLabel("canceling", lang)
            : ko
              ? "중지"
              : "Stop",
        disabled: run.status === "canceling",
      },
    ];
  if (issue.status === "done" || issue.status === "canceled")
    return [{ id: "reopen", label: ko ? "다시 열기" : "Reopen" }];
  const result: Reply[] = issue.status === "in_review" ? [markDone(lang)] : [];
  const worker = issue.worker;
  if (!revoked) {
    result.push({
      id: "start",
      label: worker ? (ko ? "이어서 하기" : "Continue") : ko ? "시작" : "Start",
    });
    if (worker)
      result.push({
        id: "start_fresh",
        label: ko ? "새로 시작" : "Start fresh",
        confirm: {
          title: ko ? "새로 시작할까요?" : "Start fresh?",
          body: ko
            ? `${worker.name}님의 배정을 종료하고 새 작업자를 배정합니다. 기존 작업 트리는 유지합니다.`
            : `This retires ${worker.name} and assigns a new worker. The existing worktree stays in place.`,
        },
      });
  }
  return result;
}

function approval(
  request: Approval,
  run: Run,
  now: number,
  lang: Lang,
  blocked: boolean,
) {
  const ko = lang === "ko";
  const remaining = request.expires_at - now;
  const pending =
    request.decision === null &&
    awaitingResponse(request) &&
    remaining > 0 &&
    run.status === "waiting_approval" &&
    run.ended_at === null;
  const command = request.kind === "command";
  return {
    id: request.id,
    from: person(run.actor),
    at: request.created_at,
    says: command
      ? [ko ? "이 명령을 실행해도 될까요?" : "May I run this command?"]
      : [request.summary],
    code: command ? request.summary : undefined,
    feedback: pending
      ? countdown(remaining, lang)
      : decisionText(request, remaining, lang),
    replies: pending
      ? [
          {
            id: "allow_once",
            label: ko ? "이번만 허용" : "Allow once",
            primary: true,
            disabled: blocked,
          },
          { id: "deny", label: ko ? "거절" : "Deny", disabled: blocked },
        ]
      : [],
  };
}

export function adaptWaiting(
  index: Index,
  { now, lang = language, details, homes, progress, receipts }: Options,
): Waiting[] {
  const waiting: Waiting[] = [];
  for (const request of index.approvals) {
    const { department_id: departmentId, issue_id: issueId } = request;
    const snapshot = issueId ? details?.get(issueId)?.issue : undefined;
    const issue = issueId
      ? (index.issues.find((i) => i.id === issueId) ?? snapshot)
      : undefined;
    const home = homes?.get(departmentId);
    const run = issueId
      ? issue?.latest_run
      : home?.thread.attempts.items.find((r) => r.id === request.run_id);
    const coordinator = index.departments.find(
      (d) => d.id === departmentId,
    )?.coordinator;
    const row: Waiting = {
      id: request.id,
      at: request.created_at,
      issue: issue ? issueItem(index, issue, lang) : null,
      href: href(
        index.workspace.id,
        issueId
          ? { kind: "issue", departmentId, issueId, view: "log" }
          : { kind: "home", departmentId },
      ),
      says: [],
      replies: [],
    };
    if (issueId ? !issue : !home) row.loading = true;
    else if (
      !run ||
      !matchesRun(run, issueId, request) ||
      (snapshot && !matchesRequest(snapshot, request)) ||
      run.status !== "waiting_approval" ||
      run.ended_at !== null ||
      (issue
        ? !matchesRequest(issue, request)
        : home?.department.coordinator.id !== request.actor_id ||
          (coordinator && coordinator.id !== request.actor_id))
    )
      row.problem =
        lang === "ko"
          ? "승인 요청자를 확인할 수 없습니다."
          : "Couldn’t verify who made this request.";
    else {
      const receipt = progress
        ?.get(run.id)
        ?.approvals.find(
          (a) =>
            a.id === request.id &&
            a.decision !== null &&
            matchesRun(run, issueId, a),
        );
      Object.assign(
        row,
        approval(
          receipt ?? receipts?.get(request.id) ?? request,
          run,
          now,
          lang,
          !!index.error,
        ),
      );
    }
    waiting.push(row);
  }
  for (const issue of index.issues) {
    const item = issueItem(index, issue, lang);
    if (
      item.group !== "needs_you" ||
      (item.status === "waiting_approval" &&
        index.approvals.some((a) => a.issue_id === issue.id))
    )
      continue;
    const detail = details?.get(issue.id);
    const run = issue.latest_run;
    const current = detail?.issue;
    const matches =
      current &&
      current.id === issue.id &&
      current.department_id === issue.department_id &&
      current.worker?.id === issue.worker?.id &&
      current.latest_run?.id === run?.id &&
      current.latest_run?.actor.id === run?.actor.id &&
      issueState(current, index) === item.status &&
      (!run || run.actor.id === issue.worker?.id);
    const result =
      matches &&
      run &&
      detail.thread.messages.items
        .slice()
        .reverse()
        .find(
          (m) =>
            m.kind === "result" &&
            m.run_id === run.id &&
            m.actor.id === run.actor.id &&
            m.actor.kind === "worker",
        );
    const revoked = index.machines.some(
      (m) => m.id === detail?.repository.daemon_id && m.status === "revoked",
    );
    const buttons = replies(item, lang, revoked);
    const department = index.departments.find(
      (d) => d.id === issue.department_id,
    );
    const preview =
      result && department
        ? {
            ...result,
            mentions: result.mentions.map((m) =>
              m.kind === "worker" || m.actor_id !== department.coordinator.id
                ? m
                : {
                    ...m,
                    name:
                      m.kind === "department"
                        ? department.name
                        : department.coordinator.name,
                  },
            ),
          }
        : result;
    if (!result && matches && run && detail.thread.messages.next_before)
      buttons.unshift({
        id: "older",
        label: lang === "ko" ? "이전 결과 불러오기" : "Load earlier result",
      });
    for (const button of buttons) {
      if (
        button.id !== "open" &&
        button.id !== "older" &&
        (!matches || index.error)
      )
        button.disabled = true;
    }
    waiting.push({
      id: item.id,
      issue: item,
      from: item.worker ?? undefined,
      href: item.href,
      at: item.updatedAt,
      says: preview && preview.body ? body(preview) : [item.state],
      replies: buttons,
      problem:
        detail && !matches
          ? lang === "ko"
            ? "이슈가 변경되었습니다. 최신 상태를 확인하세요."
            : "The issue changed. Check its current status."
          : undefined,
    });
  }
  return waiting;
}

function bubble(message: Message): Bubble {
  const from = person(message.actor);
  return {
    type: "message",
    id: message.id,
    at: message.created_at,
    from,
    to: [],
    body: body(message),
    initiatedBy:
      message.initiated_by.id === from.id
        ? undefined
        : person(message.initiated_by),
  };
}

function runItems(
  index: Index,
  options: Options,
  run: Run,
  issueId: string | null,
  result?: Message,
): Bubble[] {
  const { now, lang = language } = options;
  const progress = options.progress?.get(run.id);
  const items: Bubble[] = [];
  // Run history includes decisions that have already left the pending index.
  const requests = new Map<string, Approval>();
  for (const a of [
    ...index.approvals,
    ...(progress?.approvals ?? options.history?.get(run.id) ?? []),
  ])
    if (matchesRun(run, issueId, a))
      requests.set(a.id, a.decision ? a : (options.receipts?.get(a.id) ?? a));
  for (const request of requests.values()) {
    const { says, ...data } = approval(request, run, now, lang, !!index.error);
    items.push({
      type: "message",
      ...data,
      to: [],
      body: says,
      initiatedBy: person(run.initiated_by),
    });
  }
  const streaming =
    (run.status === "running" || run.status === "waiting_approval") && !result;
  const text = streaming && progress ? preview(progress.events) : undefined;
  const status = runState(run.status);
  const problem = ["unknown", "interrupted", "failed", "stopped"].includes(
    status,
  );
  if (result?.body || text || problem) {
    const item: Bubble = result
      ? bubble(result)
      : {
          type: "message",
          id: run.id,
          from: person(run.actor),
          initiatedBy: person(run.initiated_by),
          to: [],
          at: run.ended_at ?? run.started_at ?? run.created_at,
          body: text ? [text] : [],
        };
    item.key = run.id;
    if (streaming) item.streaming = true;
    if (problem) item.feedback = stateText(status, item.from, lang);
    if (!issueId && run.status === "failed" && result?.kind === "result") {
      const failure = providerFailure(result.body, lang);
      if (failure) {
        item.body = [failure.message];
        if (failure.settings && run.actor.department_id)
          item.link = {
            label: lang === "ko" ? "부서 설정" : "Department settings",
            href: href(index.workspace.id, {
              kind: "settings",
              departmentId: run.actor.department_id,
            }),
          };
      }
    }
    items.push(item);
  }
  return items;
}

function notices(
  index: Index,
  machine: MachineStatus | undefined,
  run: Run | undefined,
  options: Options,
): Notice[] {
  const ko = (options.lang ?? language) === "ko";
  const rows: Notice[] = [];
  if (machine === "offline" || machine === "revoked")
    rows.push({
      id: machine,
      text:
        machine === "offline"
          ? ko
            ? "머신이 오프라인이에요."
            : "The machine is offline."
          : ko
            ? "머신 연결이 해제됐어요."
            : "Machine access was revoked.",
      link: {
        label: ko ? "머신" : "Machines",
        href: href(index.workspace.id, { kind: "machines" }),
      },
    });
  if (run && options.progress?.get(run.id)?.historyLost)
    rows.push({
      id: run.id,
      text: ko
        ? "이전 세션을 이어갈 수 없어 새로 시작했어요."
        : "The previous session couldn’t resume. A new one started.",
    });
  return rows;
}

function liveText(run: Run | null | undefined, index: Index, lang: Lang) {
  if (!run || !isLive(run)) return null;
  return stateText(
    issueState({ status: "in_progress", latest_run: run }, index),
    run.actor,
    lang,
  );
}

function callStatus(state: AgentCall["state"], lang: Lang) {
  if (state === "missed") return lang === "ko" ? "미전달" : "Missed call";
  if (state === "pending")
    return lang === "ko" ? "전달 대기 중" : "Pending delivery";
}

function exchangeSummary(calls: AgentCall[], people: Person[], lang: Lang) {
  const ko = lang === "ko";
  const [first, second, last] = calls;
  const missed = calls.filter((c) => c.state === "missed");
  if (missed.length) {
    return missed
      .map(
        ({ sender, target, issue }) =>
          `${callStatus("missed", lang)} · ${sender.name} → ${target?.name ?? (ko ? "배정된 작업자 없음" : "No worker assigned")} #${issue.number}`,
      )
      .join(" · ");
  }
  const names = people.map((p) => p.name).join(" · ");
  if (calls.some((c) => c.state === "pending"))
    return `${callStatus("pending", lang)} · ${names}`;

  // The server links runs, not individual forwards. Use the sample wording
  // only for a single question, a forward and optionally a reply to its asker.
  const from = first.sender.name;
  const to = first.target!.name;
  if (!second)
    return first.sender.kind === "worker"
      ? ko
        ? `${from}가 ${to}에게 물어봤어요`
        : `${from} asked ${to}`
      : ko
        ? `${from}가 ${to}에게 메시지를 보냈어요`
        : `${from} messaged ${to}`;
  if (first.sender.kind === "worker" && second.sender.id === first.target!.id) {
    if (calls.length === 2 && second.target?.id === first.sender.id)
      return ko ? `${to}가 ${from}에게 답했어요` : `${to} answered ${from}`;
    if (
      second.target &&
      second.target.id !== first.sender.id &&
      (calls.length === 2 ||
        (calls.length === 3 &&
          last.sender.id === second.sender.id &&
          last.target?.id === first.sender.id))
    )
      return ko
        ? `${from}가 물어본 것을 ${to}가 ${second.target.name}에게 전했어요`
        : `${to} passed ${from}’s question to ${second.target.name}`;
  }
  return names;
}

function roomTimeline(
  items: (Bubble | Event)[],
  calls: AgentCall[],
  workspaceId: string,
  departmentId: string,
  lang: Lang,
): TimelineItem[] {
  if (!calls.length) return items;
  const grouped = new Map<string, AgentCall[]>();
  const messages = new Set<string>();
  for (const call of calls) {
    messages.add(call.message_id);
    const group = grouped.get(call.exchange_id) ?? [];
    group.push(call);
    grouped.set(call.exchange_id, group);
  }
  const folds = [];
  for (const [id, group] of grouped) {
    const at = group[0].created_at;
    const people = new Map<string, Person>();
    const lines: Exchange["lines"] = [];
    for (const call of group.reverse()) {
      const { sender, target, issue } = call;
      people.set(sender.id, person(sender));
      if (target) people.set(target.id, person(target));
      lines.push({
        id: call.id,
        from: person(sender),
        to: target && person(target),
        issue: {
          id: issue.id,
          number: issue.number,
          title: issue.title,
          href: href(workspaceId, {
            kind: "issue",
            departmentId,
            issueId: issue.id,
            view: "quick",
          }),
        },
        body: body(call),
      });
    }
    const participants = [...people.values()];
    const item: Exchange = {
      type: "exchange",
      id: "exchange-" + id,
      people: participants,
      summary: exchangeSummary(group, participants, lang),
      lines,
    };
    folds.push({ at, item });
  }
  // Keep insertion order within each fold and the existing transcript order.
  folds.sort((a, b) => b.at - a.at);
  const result: TimelineItem[] = [];
  for (const item of items) {
    if (item.type === "message" && messages.has(item.id)) continue;
    while (folds.length && folds.at(-1)!.at < item.at)
      result.push(folds.pop()!.item);
    result.push(item);
  }
  return result.concat(folds.reverse().map((f) => f.item));
}

export function adaptRoom(
  index: Index,
  detail: DepartmentDetail,
  options: Options & { currentId?: string; calls?: AgentCall[] },
) {
  const {
    department,
    thread,
    pending_wakeup: pending,
    last_wakeup: last,
  } = detail;
  const { lang = language, currentId } = options;
  const ko = lang === "ko";
  const { id: departmentId, repository } = department;
  const workspaceId = index.workspace.id;
  const coordinator = person(department.coordinator);
  const machine = index.machines.find(
    (m) => m.id === repository.daemon_id,
  )?.status;
  const place =
    repository.daemon_name +
    (machine
      ? {
          online: ko ? " · 켜짐" : " · on",
          offline: ko ? " · 꺼짐" : " · off",
          revoked: ko ? " · 연결 해제" : " · revoked",
        }[machine]
      : "");
  const own = index.issues.filter((i) => i.department_id === departmentId);
  const card = (issue: Issue) => issueItem(index, issue, lang, true, currentId);
  const issues = own.map(card);
  const active = thread.attempts.items.find(isLive);
  const warnings = notices(
    index,
    machine,
    thread.attempts.items.at(-1),
    options,
  );
  if (pending) {
    const name =
      index.machines.find((m) => m.id === pending.daemon_id)?.name ??
      (ko ? "머신" : "the machine");
    warnings.push({
      id: pending.request_id,
      text: ko
        ? `${name} 연결이 돌아오면 이어서 해요.`
        : `Will resume when ${name} reconnects.`,
      action: { id: "cancel_wakeup", label: ko ? "취소" : "Cancel" },
    });
  } else if (
    last?.ended_at != null &&
    last.ended_at >= (thread.messages.items.at(-1)?.created_at ?? 0) &&
    (last.outcome === "expired" || last.outcome === "revoked")
  ) {
    warnings.push({
      id: last.request_id,
      text:
        last.outcome === "expired"
          ? ko
            ? "머신 연결 대기 시간이 지났어요."
            : "Wake-up expired before the machine reconnected."
          : ko
            ? "머신 연결이 해제되어 대기를 끝냈어요."
            : "Wake-up canceled because machine access was revoked.",
    });
  }

  const requests = adaptWaiting(
    {
      ...index,
      issues: own,
      approvals: index.approvals.filter(
        (a) => a.department_id === departmentId && a.issue_id,
      ),
    },
    options,
  );
  const updates = new Map<string, Bubble>();
  for (const row of requests) {
    if (!row.issue || !row.from || row.issue.departmentId !== departmentId)
      continue;
    const source = issues.find((i) => i.id === row.issue?.id) ?? {
      ...row.issue,
      href: href(workspaceId, {
        kind: "issue",
        departmentId,
        issueId: row.issue.id,
        view: "quick",
      }),
    };
    // A completion notice stays an event unless the worker is asking
    // for review. Approval messages are keyed by the verified request.
    if (
      row.id === source.id &&
      !["in_review", "failed", "interrupted", "unknown", "succeeded"].includes(
        source.status,
      )
    )
      continue;
    updates.set(row.id, {
      type: "message",
      id: row.id,
      from: row.from,
      to: [],
      at: row.at,
      source,
      body: row.says,
      code: row.code,
      feedback: row.feedback,
      replies: row.replies,
      problem: row.problem,
    });
  }
  const items: (Bubble | Event)[] = [];
  for (const row of transcript(
    department,
    thread,
    own,
    last?.outcome === "fired" ? last.run_id : null,
  )) {
    if (row.type === "human") {
      const { message, target } = row;
      const item = bubble(message);
      item.to = [coordinator];
      if (!["delivered", "included"].includes(message.delivery))
        item.delivery = delivery(message, target, lang);
      if (row.issues) item.issues = row.issues.map(card);
      if (
        !index.loading &&
        !index.partial.issues &&
        !index.error &&
        !own.some(
          (i) =>
            i.origin_message_id === message.id ||
            (i.run_id && i.run_id === row.key),
        )
      )
        item.replies = [
          { id: "create_issue", label: ko ? "이슈 만들기" : "Make an issue" },
        ];
      items.push(item);
    } else if (row.type === "notice") {
      const { message, issue } = row;
      const source =
        issue?.latest_run?.id === message.source_run_id
          ? issue.latest_run
          : null;
      const update = issue && source && updates.get(issue.id);
      if (update) {
        items.push(update);
        updates.delete(update.id);
        continue;
      }
      const status = message.source_status ?? source?.status;
      const worker = message.source_worker_name ?? source?.actor.name;
      const text = status
        ? statusLabel(runState(status), lang)
        : ko
          ? "이슈 업데이트"
          : "Issue updated";
      if (issue)
        items.push({
          type: "event",
          kind: "other",
          id: message.id,
          by: person(message.actor),
          at: message.created_at,
          issue: card(issue),
          text: worker ? `${worker} · ${text}` : text,
        });
      else
        items.push({
          ...bubble(message),
          body: [worker ? `${worker} · ${text}` : text],
          link: {
            label: ko ? "이슈 열기" : "Open issue",
            href: href(workspaceId, {
              kind: "issue",
              departmentId,
              issueId: message.linked_issue_id!,
              view: "quick",
            }),
          },
        });
    } else {
      const { run, result } = row;
      if (row.woke)
        items.push({
          type: "event",
          kind: "started",
          id: "wake-" + row.key,
          at: run?.created_at ?? result!.created_at,
          by: null,
          text: ko
            ? "머신이 다시 연결되어 작업을 이어가요."
            : "The machine reconnected and work resumed.",
        });
      const turn = run
        ? runItems(index, options, run, null, result)
        : result
          ? [bubble(result)]
          : [];
      if (row.issues) {
        let answer = turn.find((i) => i.id === (result?.id ?? run?.id));
        if (!answer) {
          answer = {
            type: "message",
            id: row.key,
            from: coordinator,
            to: [],
            at: run!.created_at,
            body: [],
          };
          turn.push(answer);
        }
        answer.issues = row.issues.map(card);
      }
      items.push(...turn);
    }
  }
  // Pending requests have no place in the home activity stream.
  items.push(...[...updates.values()].sort((a, b) => a.at - b.at));
  return {
    name: department.name,
    coordinator,
    members: [
      coordinator,
      ...issues.flatMap((i) => (i.worker ? [i.worker] : [])),
    ],
    place,
    settingsHref: href(workspaceId, { kind: "settings", departmentId }),
    backHref: href(workspaceId, { kind: "open" }),
    items: roomTimeline(
      items,
      options.calls ?? [],
      workspaceId,
      departmentId,
      lang,
    ),
    live:
      liveText(active, index, lang) ??
      issues.find((i) => i.status === "running")?.state ??
      null,
    issues,
    issuesPartial: index.partial.issues,
    notices: warnings,
  } satisfies Partial<RoomProps>;
}

function event(
  { activity, worker, assigned, status }: Change,
  lang: Lang,
): Event {
  const ko = lang === "ko";
  const { actor, initiated_by } = activity;
  const who = actor.name;
  const name = worker?.name ?? (ko ? "작업자" : "a worker");
  const item: Event = {
    type: "event",
    id: activity.id,
    by: person(actor),
    at: activity.created_at,
    kind: "other",
    text: "",
  };
  switch (activity.action) {
    case "title_changed":
      item.kind = "edited";
      item.text = ko
        ? `${who}님이 제목을 바꿨어요 · ${activity.after}`
        : `${who} changed the title to “${activity.after}”`;
      break;
    case "relation_added":
      item.kind = "relation";
      item.text = ko
        ? `${who}님이 관련 이슈를 추가했어요 · ${activity.after}`
        : `${who} linked ${activity.after}`;
      break;
    case "relation_removed":
      item.kind = "relation";
      item.text = ko
        ? `${who}님이 관련 이슈를 뺐어요 · ${activity.before}`
        : `${who} unlinked ${activity.before}`;
      break;
    case "priority_changed": {
      item.kind = "priority";
      const names: Record<string, string[]> = {
        none: ["None", "없음"],
        urgent: ["Urgent", "긴급"],
        high: ["High", "높음"],
        medium: ["Medium", "보통"],
        low: ["Low", "낮음"],
      };
      const priority = names[activity.after ?? ""]?.[ko ? 1 : 0];
      item.text = ko
        ? `${who}님이 우선순위를 ${priority}으로 바꿨어요`
        : `${who} changed priority to ${priority}`;
      break;
    }
    case "label_added":
      item.kind = "label";
      item.text = ko
        ? `${who}님이 ‘${activity.after}’ 라벨을 추가했어요`
        : `${who} added the “${activity.after}” label`;
      break;
    case "label_removed":
      item.kind = "label";
      item.text = ko
        ? `${who}님이 ‘${activity.before}’ 라벨을 뺐어요`
        : `${who} removed the “${activity.before}” label`;
      break;
    case "body_changed":
      item.kind = "edited";
      item.text = ko
        ? `${who}님이 설명을 수정했어요`
        : `${who} edited the description`;
      break;
    case "issue_opened":
      item.kind = "created";
      item.text = ko
        ? `${who}님이 이슈를 만들었어요`
        : `${who} created this issue`;
      break;
    case "worker_assigned":
      item.kind = "worker";
      item.text = ko
        ? `${who}님이 ${name}님을 배정했어요`
        : `${who} assigned ${name}`;
      break;
    case "worker_retired":
      item.kind = "worker";
      item.text = ko
        ? `${who}님이 ${worker?.name ?? "이전 작업자"}의 배정을 종료했어요`
        : `${who} retired ${worker?.name ?? "the previous worker"}`;
      break;
    case "run_queued":
      item.kind = "started";
      if (assigned)
        item.text = ko
          ? `${who}님이 ${name}님에게 맡기고 ${status === "queued" ? "대기열에 추가했어요" : "시작했어요"}`
          : `${who} ${status === "queued" ? "queued" : "started"} this with ${name}`;
      else
        item.text = ko
          ? `${who}님이 ${name}님에게 작업을 요청했어요`
          : `${who} requested a run by ${name}`;
      break;
    case "status_changed":
      item.kind = "status";
      item.status = status as Status;
      item.text = ko
        ? `${who}님이 상태를 ${statusLabel(item.status, lang)}${status === "done" ? "로" : "으로"} 바꿨어요`
        : `${who} moved this to ${statusLabel(item.status, lang)}`;
      break;
    case "run_stopping":
      item.kind = "stopped";
      item.text = ko
        ? `${who}님이 ${worker ? name + "님의 " : ""}작업 중지를 요청했어요`
        : `${who} requested a stop${worker ? " for " + name : ""}`;
      break;
    case "machine_revoked":
      item.text = ko
        ? `${who}님이 머신 연결을 해제했어요`
        : `${who} revoked machine access`;
  }
  item.text = roleLabel(actor.kind, undefined, lang) + " · " + item.text;
  if (actor.id !== initiated_by.id)
    item.text += (ko ? " · 요청자 " : " · for ") + initiated_by.name;
  return item;
}

// Issue numbers are local to a room. Keep cross-room matches distinct
// even if both the number and title happen to be identical.
function relatedItem(index: Index, source: Issue, other: Issue, lang: Lang) {
  const item = issueItem(index, other, lang);
  if (source.department_id !== other.department_id)
    item.state = `${item.departmentName} · ${item.state}`;
  return item;
}

export function adaptCandidates(
  index: Index,
  detail: IssueDetail,
  matches: Issue[],
  partial: boolean,
  lang: Lang = language,
) {
  const exclude = new Set([
    detail.issue.id,
    ...(detail.related ?? []).map((issue) => issue.id),
  ]);
  const available = matches.filter((issue) => !exclude.has(issue.id));
  return {
    found: available
      .slice(0, 50)
      .map((issue) => relatedItem(index, detail.issue, issue, lang)),
    partial: partial || available.length > 50,
  };
}

export function adaptIssue(
  index: Index,
  detail: IssueDetail,
  options: Options & { tab?: "activity" | "log"; from?: Route },
) {
  const { lang = language, tab = "activity", from } = options;
  const ko = lang === "ko";
  const { issue, repository, branch, thread } = detail;
  const { id: issueId, department_id: departmentId, latest_run: run } = issue;
  const item = issueItem(index, issue, lang);
  const workspaceId = index.workspace.id;
  const machine = index.machines.find(
    (m) => m.id === repository.daemon_id,
  )?.status;
  const coordinator = index.departments.find(
    (d) => d.id === departmentId,
  )?.coordinator;
  const room = { kind: "home", departmentId } as const;
  const activity: TimelineItem[] = [];
  const log: TimelineItem[] = [];
  let comments = 0;
  for (const row of issueTimeline(issue, thread)) {
    if (row.type === "change") {
      const change = event(row, lang);
      const inLog = ["run_queued", "run_stopping", "machine_revoked"].includes(
        row.activity.action,
      );
      if (inLog) log.push(change);
      if (!inLog || row.assigned) activity.push(change);
    } else if (row.type === "attempt") {
      const entries = runItems(index, options, row.run, issueId, row.result);
      log.push(...entries);
    } else {
      const { message, target } = row;
      const entry = bubble(message);
      const recipients = message.addressed_to;
      if (recipients?.length) {
        const statuses = [];
        for (const { actor, state } of recipients) {
          if (actor) entry.to.push(person(actor));
          const label = callStatus(state, lang);
          if (label)
            statuses.push(
              actor && recipients.length > 1
                ? `${actor.name} · ${label}`
                : label,
            );
        }
        if (statuses.length) entry.delivery = statuses.join(" · ");
      } else if (message.actor.kind === "human") {
        const recipients = new Map<string, Person>();
        for (const part of entry.body) {
          if (typeof part === "string") continue;
          const { mention } = part;
          if (mention.kind !== "department")
            recipients.set(mention.id, mention);
        }
        if (!recipients.size && target)
          recipients.set(target.actor.id, person(target.actor));
        entry.to = [...recipients.values()];
        if (!["delivered", "included"].includes(message.delivery))
          entry.delivery =
            deliveryLabel(
              message,
              run,
              run ? (options.progress?.get(run.id)?.canSteer ?? null) : null,
              lang,
            ) ?? undefined;
      }
      if (message.stream === "comments" && message.kind === "comment") {
        activity.push(entry);
        comments++;
      } else log.push(entry);
    }
  }
  const facts = [
    { label: ko ? "저장소" : "Repository", value: repository.name },
    ...(branch ? [{ label: ko ? "브랜치" : "Branch", value: branch }] : []),
    { label: ko ? "머신" : "Machine", value: repository.daemon_name },
  ];
  const page = {
    issue: item,
    title: { value: issue.title },
    description: { value: detail.body },
    properties: {
      status: { value: issue.status },
      priority: { value: issue.priority ?? "none" },
      labels: { value: detail.labels ?? [], known: detail.known_labels ?? [] },
      related: {
        items: (detail.related ?? []).map((other) =>
          relatedItem(index, issue, other, lang),
        ),
      },
      worker: item.worker,
      room: { name: item.departmentName, href: href(workspaceId, room) },
      facts,
    },
    tab,
    comments,
    activityHref: item.href,
    logHref: href(workspaceId, {
      kind: "issue",
      departmentId,
      issueId,
      view: "log",
    }),
    actions: actions(issue, machine === "revoked", lang),
    closeHref: href(workspaceId, from ?? room),
  } satisfies Partial<LoadedIssuePageProps>;
  const people = [
    ...(item.worker ? [item.worker] : []),
    ...(coordinator ? [person(coordinator)] : []),
  ];
  const workLog = {
    items: log,
    live: liveText(run, index, lang),
    notices: notices(index, machine, run ?? undefined, options),
  };
  const quick = {
    ...workLog,
    issue: item,
    people,
    actions: page.actions,
    detailHref: item.href,
    closeHref: page.closeHref,
  } satisfies Partial<LoadedQuickIssueProps>;
  return { ...page, activity: { items: activity }, log: workLog, quick };
}
