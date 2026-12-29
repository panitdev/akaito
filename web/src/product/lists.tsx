import { useLayoutEffect, useState } from "react";
import { adaptWaiting, groupIssues } from "./adapt";
import { useDeadline, useReplies } from "./conversation";
import { useDecisions, useDepartment, useIssue, useWorkspace } from "./data";
import { useNewIssue } from "./lists-create";
import { threadLimit } from "./queries";
import { t } from "./view/parts";
import { IssuesPage } from "./view/issues";
import type { IssuesPageProps } from "./view/types";

type Waiting = IssuesPageProps["waiting"][number];
type Snapshot = {
  detail: ReturnType<typeof useIssue>["data"];
  home: ReturnType<typeof useDepartment>["data"];
  error: string | null;
  refresh: () => void;
  older: () => void;
  busy: boolean;
};

// A waiting page contains at most eight independent lookups. A slow or
// missing result must not delay anyone else's approval.
function Lookup({
  id,
  departmentId,
  issueId,
  poll,
  update,
}: {
  id: string;
  departmentId: string;
  issueId: string | null;
  poll: boolean;
  update: React.Dispatch<React.SetStateAction<Map<string, Snapshot>>>;
}) {
  const {
    data: detail,
    error,
    refresh,
    older,
    loadingOlder,
  } = useIssue(departmentId, issueId, poll, "log");
  const home = useDepartment(issueId ? null : departmentId);
  const data = home.data,
    problem = home.error,
    retry = home.refresh;
  useLayoutEffect(() => {
    update((old) =>
      new Map(old).set(id, {
        detail,
        home: data,
        error: error ?? problem,
        refresh: issueId ? refresh : retry,
        older: () => older("messages"),
        busy: !!loadingOlder,
      }),
    );
    return () =>
      update((old) => {
        const next = new Map(old);
        next.delete(id);
        return next;
      });
  }, [
    update,
    id,
    issueId,
    detail,
    data,
    error,
    problem,
    refresh,
    retry,
    older,
    loadingOlder,
  ]);
  return null;
}

const pageSize = 8;
export function useWaiting(room?: string) {
  const workspace = useWorkspace();
  const receipts = useDecisions();
  const index = room
    ? {
        ...workspace,
        issues: workspace.issues.filter((i) => i.department_id === room),
        approvals: workspace.approvals.filter(
          (a) => a.department_id === room && a.issue_id,
        ),
      }
    : workspace;
  const now = useDeadline(index.approvals);
  const [page, setPage] = useState(1);
  const [snapshots, update] = useState(() => new Map<string, Snapshot>());
  const details = new Map<string, NonNullable<Snapshot["detail"]>>();
  const homes = new Map<string, NonNullable<Snapshot["home"]>>();
  for (const { detail, home, error } of snapshots.values()) {
    if (error) continue;
    if (detail) details.set(detail.issue.id, detail);
    if (home) homes.set(home.department.id, home);
  }
  const options = { details, homes, now, receipts };
  const rows = adaptWaiting(index, options);
  const total = Math.max(1, Math.ceil(rows.length / pageSize));
  const current = Math.min(page, total);
  if (current !== page) setPage(current);
  const waiting = rows.slice(
    room ? 0 : (current - 1) * pageSize,
    current * pageSize,
  );
  const more =
    room && current < total
      ? [
          {
            id: "reviews",
            busy: false,
            label: t("Load more results", "결과 더 불러오기"),
            onLoad: () => setPage(current + 1),
          },
        ]
      : [];
  const lookups = waiting.map((row) => {
    const request = index.approvals.find((a) => a.id === row.id);
    const issue = index.issues.find(
      (i) => i.id === (request?.issue_id ?? row.id),
    );
    if (request && issue) return null;
    const departmentId = request?.department_id ?? issue!.department_id;
    const issueId = request ? request.issue_id : row.id;
    const poll =
      index.partial.departments &&
      !index.departments.some((d) => d.id === departmentId);
    return (
      <Lookup
        key={[row.id, issue?.latest_run?.id, issue?.updated_at].join("/")}
        id={row.id}
        departmentId={departmentId}
        issueId={issueId}
        poll={poll}
        update={update}
      />
    );
  });
  function bind(row: {
    id: string;
    problem?: string;
    replies?: Waiting["replies"];
  }) {
    const query = snapshots.get(row.id);
    if (query?.error) row.problem = query.error;
    const older = row.replies?.find((r) => r.id === "older");
    if (older)
      older.disabled =
        !query ||
        query.busy ||
        (query.detail?.thread.messages.items.length ?? 0) >= threadLimit;
  }
  for (const row of waiting) {
    bind(row);
    const lookup = snapshots.get(row.id);
    if (row.problem) {
      row.loading = false;
      row.onRetry = () => {
        lookup?.refresh();
        index.refresh();
      };
    } else if (lookup && !lookup.detail && !lookup.home) row.loading = true;
  }
  return {
    waiting,
    more,
    lookups,
    options,
    bind,
    older: (id: string) => snapshots.get(id)?.older(),
    waitingPage: { current, total, onChange: setPage },
  };
}

export function Lists() {
  const index = useWorkspace();
  const [groupBy, onGroupBy] = useState<IssuesPageProps["groupBy"]>("state");
  const { groups, issuesPartial, waitingPartial } = groupIssues(index, {
    groupBy,
  });
  const { waiting, lookups, waitingPage, older } = useWaiting();
  const replies = useReplies(index.approvals, "list");
  const create = useNewIssue();
  for (const row of waiting) replies.bind(row);
  return (
    <>
      {lookups}
      <IssuesPage
        groups={groups}
        issuesPartial={issuesPartial}
        waitingPartial={waitingPartial}
        groupBy={groupBy}
        onGroupBy={onGroupBy}
        waiting={waiting}
        waitingPage={waitingPage}
        loading={index.loading}
        problem={index.error ?? undefined}
        onNew={create.onNew}
        onReply={(itemId, id) => {
          const item = waiting.find((r) => r.id === itemId);
          if (!item) return;
          if (id === "older") older(itemId);
          else void replies.reply(item, id, item.href);
        }}
      />
      {create.dialog}
    </>
  );
}
