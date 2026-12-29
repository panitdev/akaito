import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  useAction,
  useDecisions,
  useEarlierApprovals,
  useRun,
  useWorkspace,
} from "./data";
import { approvalState, awaitingResponse, matchesRun } from "./labels";
import type { Approval, Page, Run, Thread } from "./model";
import { threadLimit } from "./queries";
import { t } from "./view/parts";
import type { Load, Reply } from "./view/types";

export function earlier<K extends keyof Thread | "calls">(
  detail: { loadingOlder: string | null; older: (key: K) => void },
  thread: Record<K, Page<unknown> | null>,
  keys: K[],
  comments = false,
): NonNullable<Load["earlier"]> {
  return keys.flatMap((id) => {
    const page = thread[id];
    if (!page?.next_before) return [];
    const full = page.items.length >= threadLimit;
    const label = {
      messages: comments
        ? t("Earlier comments", "이전 댓글")
        : t("Earlier messages", "이전 메시지"),
      attempts: t("Earlier runs", "이전 실행"),
      activity: t("Earlier activity", "이전 활동"),
      calls: t("Earlier calls", "이전 호출"),
    }[id];
    return [
      {
        id,
        label: full
          ? label + t(" · Limit reached", " · 표시 한도 도달")
          : label,
        busy: !!detail.loadingOlder,
        onLoad: full ? undefined : () => detail.older(id),
      },
    ];
  });
}

export function tooLong(value: string) {
  return value.length > 32768 ||
    (value.length > 16384 && Array.from(value).length > 16384)
    ? t(
        "Shorten your message to 16,384 characters.",
        "메시지를 16,384자 이내로 줄여 주세요.",
      )
    : undefined;
}

export function useDeadline(requests: Approval[]) {
  const [now, tick] = useState(Date.now);
  const until = Math.min(
    ...requests
      .filter((a) => !a.decision && a.expires_at > now)
      .map((a) => a.expires_at),
  );
  useEffect(() => {
    if (!Number.isFinite(until)) return;
    function update() {
      const time = Date.now();
      tick(time);
      if (time < until)
        timer = setTimeout(update, Math.min(1000, until - time));
    }
    let timer = setTimeout(update, 0);
    return () => clearTimeout(timer);
  }, [until]);
  return now;
}

export function useConversationRun(
  run: Run | null,
  issueId: string | null,
  actorId: string | undefined,
  attempts: Run[] = [],
) {
  const index = useWorkspace();
  const progress = useRun(run);
  const receipts = useDecisions();
  const requests = progress.approvals.filter(
    (a) => run && matchesRun(run, issueId, a),
  );
  const conflict = requests.some((a) =>
    index.approvals.some(
      (b) =>
        a.id === b.id &&
        (!run ||
          !matchesRun(run, issueId, b) ||
          a.summary !== b.summary ||
          a.kind !== b.kind ||
          a.expires_at !== b.expires_at),
    ),
  );
  const mismatch =
    run?.status === "waiting_approval" && run.actor.id !== actorId;
  const problem =
    mismatch || conflict || requests.length !== progress.approvals.length
      ? t(
          "Couldn’t verify an approval request for this run.",
          "이 실행의 승인 요청을 확인할 수 없습니다.",
        )
      : progress.error;
  const approvals = requests.map((a) =>
    a.decision ? a : (receipts.get(a.id) ?? a),
  );
  const now = useDeadline([...approvals, ...index.approvals]);
  const older = useEarlierApprovals(attempts, run, progress.approvals);
  const current = {
    ...progress,
    refresh() {
      progress.refresh();
      if (older.error) older.load?.();
    },
    approvals,
    canSteer: problem ? null : progress.canSteer,
  };
  const status: "waiting_machine" | "waiting_approval" | null | undefined =
    run && approvalState(run, issueId, current, index, now);
  const pages = older.load
    ? [
        {
          id: "approvals",
          label: older.error
            ? t("Retry earlier approvals", "이전 승인 다시 불러오기")
            : t("Earlier approvals", "이전 승인"),
          busy: older.busy,
          onLoad: older.load,
        },
      ]
    : [];
  const options = {
    now,
    receipts,
    history: older.history,
    progress: new Map(run ? [[run.id, current]] : []),
  };
  return {
    options,
    status,
    current,
    problem,
    pages,
    historyError: older.error,
  };
}

// Keep the decision tied to exactly the request rendered by the adapter.
// Do not rely on a countdown repaint to guard the deadline.
export function useReplies(requests: Approval[], scope: string) {
  const index = useWorkspace();
  const action = useAction(scope);
  const receipts = useDecisions();
  const [target, setTarget] = useState("");
  const [checking, setChecking] = useState<typeof index.issues>();
  const latest = useRef(index.issues);
  useLayoutEffect(() => {
    latest.current = index.issues;
  }, [index.issues]);
  function bind(
    item: { id: string; replies?: Reply[]; problem?: string },
    blocked = false,
  ) {
    if (!item.replies?.length) return;
    if (target === item.id && action.error) item.problem = action.error;
    for (const button of item.replies) {
      if (button.id === "open") continue;
      button.disabled ||= blocked || action.busy || checking === index.issues;
    }
  }
  async function reply(
    item: { id: string; replies?: Reply[] },
    id: string,
    link?: string,
  ) {
    const button = item.replies?.find((b) => b.id === id);
    if (!button || button.disabled || button.busy) return;
    if (id === "open" && link) {
      location.hash = link;
      return;
    }
    if (action.busy || index.error) return;
    setTarget(item.id);
    if (id === "allow_once" || id === "deny") {
      const a = requests.find((a) => a.id === item.id);
      if (
        !a ||
        receipts.has(a.id) ||
        a.decision ||
        !awaitingResponse(a) ||
        Date.now() >= a.expires_at
      )
        return;
      await action.decide(a, id);
      return;
    }
    const issue = index.issues.find((i) => i.id === item.id);
    if (!issue) return;
    const issue_id = issue.id;
    if (id === "mark_done" && issue.status === "in_review") {
      if (
        await action.submit({
          action: "mark_done",
          issue_id,
          reviewed_run_id: issue.latest_run?.id ?? null,
        })
      )
        setChecking(latest.current);
    }
    if (
      id === "continue" &&
      issue.worker &&
      ["failed", "interrupted"].includes(issue.latest_run?.status ?? "")
    ) {
      const name = issue.worker.name;
      const mention = /^[\p{L}\p{M}\p{N}]+$/u.test(name)
        ? name
        : '"' + name.replace(/["\\]/g, "\\$&") + '"';
      if (
        await action.submit({
          action: "comment",
          issue_id,
          stream: "log",
          body: "@" + mention + t(" Continue.", " 이어서 해 주세요."),
        })
      )
        setChecking(latest.current);
    }
  }
  return { bind, reply };
}
