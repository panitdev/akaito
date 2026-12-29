import { useLayoutEffect, useRef, useState } from "react";
import { adaptCandidates, adaptIssue } from "./adapt";
import { earlier, useConversationRun, useReplies } from "./conversation";
import { useAction, useIssue, useIssueCandidates, useWorkspace } from "./data";
import { useIssueComposer } from "./issue-composer";
import { statusLabel } from "./labels";
import type { Issue, IssueStatus, HumanAction } from "./model";
import { href, type Route } from "./routes";
import { RunDetails } from "./run";
import { IssuePage, QuickIssue } from "./view/issue";

type Props = { route: Extract<Route, { kind: "issue" }>; from?: Route };

export function IssuePane({ route, from }: Props) {
  const index = useWorkspace();
  const { issueId: issue_id, departmentId, view } = route;
  const detail = useIssue(departmentId, issue_id, true, "log");
  const comments = useIssue(
    departmentId,
    view === "quick" ? null : issue_id,
    true,
    "comments",
  );
  const data = detail.data;
  const issue = data?.issue;
  const latest = issue?.latest_run ?? null;
  const [stopping, setStopping] = useState<string>();
  const [checking, setChecking] = useState<Issue>();
  const [opener, setOpener] = useState<HTMLElement | null>(null);
  if (view !== "log" && opener) setOpener(null);
  const snapshot = useRef(issue);
  useLayoutEffect(() => {
    snapshot.current = issue;
  }, [issue]);
  const run =
    latest &&
    latest.id === stopping &&
    latest.ended_at === null &&
    latest.status !== "unknown"
      ? { ...latest, status: "canceling" as const }
      : latest;
  const current = issue && { ...issue, latest_run: run };
  const progress = useConversationRun(
    run,
    issue_id,
    issue?.worker?.id,
    data?.thread.attempts.items,
  );
  const replies = useReplies(
    [...progress.current.approvals, ...index.approvals],
    issue_id,
  );
  const action = useAction(issue_id);
  const titleEdit = useAction(issue_id);
  const bodyEdit = useAction(issue_id);
  const priorityEdit = useAction(issue_id);
  const labelEdit = useAction(issue_id);
  const link = useAction(issue_id);
  const unlink = useAction(issue_id);
  const candidates = useIssueCandidates(issue_id);
  const machine = index.machines.find(
    (m) => m.id === data?.repository.daemon_id,
  )?.status;
  const logComposer = useIssueComposer(
    issue_id,
    current,
    "log",
    machine,
    progress.current.canSteer,
  );
  const activityComposer = useIssueComposer(
    issue_id,
    current,
    "comments",
    machine,
    progress.current.canSteer,
  );
  if (!data || !issue || !current || !logComposer || !activityComposer) {
    const props = {
      issue: null,
      closeHref: href(
        index.workspace.id,
        from ?? { kind: "home", departmentId },
      ),
      loading: detail.loading,
      problem: detail.error ?? undefined,
      onRetry: detail.refresh,
    };
    return view === "quick" ? (
      <QuickIssue {...props} />
    ) : (
      <IssuePage {...props} />
    );
  }
  const { worker, status: issueStatus } = issue;
  const editable =
    issueStatus !== "done" && issueStatus !== "canceled" && !index.paused;
  const { thread } = data;
  const log = route.view === "log";
  const page = adaptIssue(
    index,
    {
      ...data,
      issue: current,
      thread: {
        ...thread,
        messages: {
          ...thread.messages,
          items: [
            ...thread.messages.items,
            ...(comments.data?.thread.messages.items ?? []),
          ],
        },
      },
    },
    { ...progress.options, tab: log ? "log" : "activity", from },
  );
  if (progress.status) {
    page.issue.state = statusLabel(progress.status);
    page.issue.status = progress.status;
    page.log.live = page.issue.state;
  }
  for (const item of page.log.items)
    if (item.type === "message") {
      if (progress.problem) item.replies = undefined;
      replies.bind(item, progress.current.loading);
    }
  const busy = action.busy || checking === issue;
  for (const button of page.actions) {
    if (button.id === "start_fresh") button.id = "start_fresh/" + worker?.id;
    button.busy = busy;
    if (button.confirm) button.confirm.problem = action.error ?? undefined;
  }
  async function submit(input: HumanAction) {
    if (busy) return false;
    const receipt = await action.submit(input);
    if (!receipt) return false;
    if (input.action === "stop_run") setStopping(input.target_run_id);
    else setChecking(snapshot.current);
    return true;
  }
  function status(value: IssueStatus) {
    return submit(
      value === "done" && issueStatus === "in_review"
        ? { action: "mark_done", issue_id, reviewed_run_id: latest?.id ?? null }
        : { action: "set_status", issue_id, status: value },
    );
  }
  async function changeLabels(next: string[]) {
    // The menu toggles one name. Diff against the list that rendered it,
    // so a concurrent refresh cannot turn an unseen label into a removal.
    const { value } = page.properties.labels;
    const added = next.find((name) => !value.includes(name));
    const label = added ?? value.find((name) => !next.includes(name));
    if (!label) return true;
    return !!(await labelEdit.submit({
      action: added ? "add_label" : "remove_label",
      issue_id,
      label,
    }));
  }
  async function onAction(id: string) {
    if (!page.actions.some((b) => b.id === id && !b.disabled)) return false;
    if (id === "stop" && run)
      return submit({ action: "stop_run", target_run_id: run.id });
    if (id === "start") return submit({ action: "start_issue", issue_id });
    if (worker && id === "start_fresh/" + worker.id)
      return submit({
        action: "start_fresh",
        issue_id,
        expected_worker_id: worker.id,
      });
    if (id === "mark_done") return status("done");
    if (id === "reopen") return status("open");
    return false;
  }
  function onReply(itemId: string, id: string) {
    const item = page.log.items.find((i) => i.id === itemId);
    if (item?.type === "message") void replies.reply(item, id);
  }
  const problem = detail.error ?? progress.problem ?? action.error ?? undefined;
  const onRetry = () => {
    detail.refresh();
    progress.current.refresh();
    comments.refresh();
  };
  const work = {
    ...page.log,
    earlier: [
      ...(earlier(detail, thread, ["messages", "attempts", "activity"]) ?? []),
      ...progress.pages,
    ],
    composer: logComposer,
    onReply,
    problem: problem ?? progress.historyError ?? undefined,
    onRetry,
  };
  if (route.view === "quick")
    return <QuickIssue {...page.quick} {...work} onAction={onAction} />;
  const notices = [...work.notices];
  if (run?.status === "unknown" || run?.status === "canceling")
    notices.push({ id: "run", text: page.issue.state });
  const runs = [...thread.attempts.items];
  if (run && !runs.some((r) => r.id === run.id)) runs.push(run);
  return (
    <>
      <IssuePage
        {...page}
        key={issue_id}
        title={{
          ...page.title,
          problem: titleEdit.error ?? undefined,
          onChange: editable
            ? async (title) =>
                !!(await titleEdit.submit({
                  action: "update_issue",
                  issue_id,
                  title,
                }))
            : undefined,
        }}
        description={{
          ...page.description,
          problem: bodyEdit.error ?? undefined,
          onChange: editable
            ? async (body) =>
                !!(await bodyEdit.submit({
                  action: "update_issue",
                  issue_id,
                  body,
                }))
            : undefined,
        }}
        commentsPartial={!!comments.data?.thread.messages.next_before}
        onAction={onAction}
        properties={{
          ...page.properties,
          priority: {
            ...page.properties.priority,
            problem: priorityEdit.error ?? undefined,
            onChange: editable
              ? async (priority) =>
                  !!(await priorityEdit.submit({
                    action: "set_priority",
                    issue_id,
                    priority,
                  }))
              : undefined,
          },
          labels: {
            ...page.properties.labels,
            problem: labelEdit.error ?? undefined,
            onChange: editable ? changeLabels : undefined,
          },
          related: {
            ...page.properties.related,
            problem: unlink.error ?? undefined,
            onRemove:
              editable && !unlink.busy
                ? (related_id) =>
                    void unlink.submit({
                      action: "remove_relation",
                      issue_id,
                      related_id,
                    })
                : undefined,
            add: editable
              ? {
                  query: candidates.query,
                  onQuery: (query) => {
                    link.clearError();
                    candidates.onQuery(query);
                  },
                  ...adaptCandidates(
                    index,
                    data,
                    candidates.items,
                    candidates.partial,
                  ),
                  loading: candidates.loading,
                  problem: link.error ?? candidates.problem,
                  onRetry: candidates.problem ? candidates.onRetry : undefined,
                  onAdd: async (related_id) =>
                    !!(await link.submit({
                      action: "add_relation",
                      issue_id,
                      related_id,
                    })),
                }
              : undefined,
          },
          status: { value: issue.status, onChange: status },
        }}
        activity={{
          ...page.activity,
          composer: activityComposer,
          onReply,
          loading: comments.loading,
          notices,
          earlier: [
            ...(comments.data
              ? (earlier(comments, comments.data.thread, ["messages"], true) ??
                [])
              : []),
            ...(earlier(detail, thread, ["attempts", "activity"]) ?? []),
          ],
          problem: comments.error ?? problem,
          onRetry,
        }}
        log={{
          ...work,
          onRunDetails: runs.length
            ? () => {
                setOpener(document.activeElement as HTMLElement);
              }
            : undefined,
        }}
      />
      {log && opener && (
        <RunDetails
          runs={runs}
          onClose={() => setOpener(null)}
          opener={opener}
        />
      )}
    </>
  );
}
