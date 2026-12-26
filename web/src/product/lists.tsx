import { Button } from "@charlotte-ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@charlotte-ui/dropdown-menu";
import { ChevronLeft, Inbox, Info, List } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { Loading, Problem } from "../feedback";
import { language, text } from "../text";
import {
  useAction,
  useDepartment,
  useIssue,
  useRun,
  useWorkspace,
} from "./data";
import {
  issueNumber,
  issueState,
  relativeTime,
  roleLabel,
  statusLabel,
  type Status,
} from "./labels";
import { NewIssue } from "./lists-create";
import type { Actor, Approval, Department, Issue, Run } from "./model";
import { href, type Route } from "./routes";
import { ApprovalCard } from "./run";
import { ActorMark, IssueCard, MentionText, Page, StatusGlyph } from "./shared";
import "./lists.css";

const ko = language === "ko";
const needsYou = ko ? "확인 필요" : "Needs you";
const allDepartments = ko ? "모든 부서" : "All departments";
const noWorker = ko ? "작업자 없음" : "No worker";
const openIssue = ko ? "이슈 열기" : "Open issue";

const boardGroups: { heading: string; states: Status[] }[] = [
  { heading: needsYou, states: ["waiting_approval", "in_review"] },
  {
    heading: ko ? "작업 중" : "Working",
    states: ["running", "starting", "queued", "waiting_machine", "canceling"],
  },
];
const otherStates: Status[] = [
  "unknown",
  "failed",
  "interrupted",
  "stopped",
  "in_progress",
  "open",
  "succeeded",
  "done",
  "canceled",
];
for (const status of otherStates)
  boardGroups.push({ heading: statusLabel(status), states: [status] });

function byStatus(
  index: ReturnType<typeof useWorkspace>,
  departmentId?: string,
) {
  const grouped = new Map<Status, Issue[]>();
  for (const issue of index.issues) {
    if (departmentId && issue.department_id !== departmentId) continue;
    const status = issueState(issue, index);
    const rows = grouped.get(status) ?? [];
    rows.push(issue);
    grouped.set(status, rows);
  }
  return grouped;
}

function issueLink(workspaceId: string, issue: Issue) {
  return href(workspaceId, {
    kind: "issue",
    departmentId: issue.department_id,
    issueId: issue.id,
  });
}

function matchesRequest(issue: Issue, approval: Approval) {
  const run = issue.latest_run;
  return (
    issue.id === approval.issue_id &&
    issue.department_id === approval.department_id &&
    issue.worker?.id === approval.actor_id &&
    run?.actor.id === approval.actor_id &&
    run.id === approval.run_id &&
    run.status === "waiting_approval" &&
    run.ended_at === null
  );
}

function RunningCard({ issue, run }: { issue: Issue; run: Run }) {
  const { workspace } = useWorkspace();
  const { events, error } = useRun(run);
  const latest = events.at(-1)?.event;
  const hint =
    !error &&
    (latest?.type === "tool_started" || latest?.type === "tool_updated")
      ? latest.summary.split(/\r?\n/, 1)[0]
      : undefined;
  return <IssueCard workspaceId={workspace.id} issue={issue} hint={hint} />;
}

function EmptyIssues() {
  const { partial, error } = useWorkspace();
  if (error)
    return (
      <p className="row mut" role="status">
        <Info size={16} aria-hidden />
        {ko
          ? "현재 이슈 목록을 불러올 수 없습니다."
          : "The issue list is unavailable."}
      </p>
    );
  return (
    <p className="row mut">
      <List size={16} aria-hidden />
      {partial.issues
        ? ko
          ? "최근 이슈가 없습니다."
          : "No recent issues."
        : ko
          ? "아직 이슈가 없습니다."
          : "No issues yet."}
    </p>
  );
}

export function Board({
  departmentId,
  department,
}: {
  departmentId: string;
  department: Department | undefined;
}) {
  const index = useWorkspace();
  const { workspace, approvals, loading, departments } = index;
  const current =
    department?.id === departmentId
      ? department
      : departments.find((d) => d.id === departmentId);
  const groups = byStatus(index, departmentId);
  const title = ko ? "이슈" : "Issues";
  // Only the first two working cards read progress. A department may have
  // hundreds of running workers and the summary index already polls all of them.
  const live = groups.get("running")?.slice(0, 2);
  function card(issue: Issue) {
    const run = issue.latest_run;
    if (run && live?.includes(issue) && run.actor.id === issue.worker?.id)
      return <RunningCard key={issue.id} issue={issue} run={run} />;
    let hint: string | undefined;
    const status = issueState(issue, index);
    switch (status) {
      case "waiting_approval":
        if (
          approvals.some(
            (a) => matchesRequest(issue, a) && a.kind === "command",
          )
        )
          hint = ko ? "명령 실행 요청" : "Wants to run a command";
        break;
      case "in_review":
        hint = ko ? "검토 준비 완료" : "Ready to review";
        break;
      case "queued":
        if (current && current.active_runs >= current.run_limit)
          hint = ko ? "실행 자리가 나면 시작" : "Starts when a slot is free";
        break;
      case "open":
        if (!run) hint = ko ? "시작 전" : "Not started";
    }
    return (
      <IssueCard
        key={issue.id}
        workspaceId={workspace.id}
        issue={issue}
        status={status}
        hint={hint}
      />
    );
  }
  return (
    <aside
      className="pane issues"
      aria-label={current ? current.name + (ko ? " 이슈" : " issues") : title}
    >
      <header className="bar">
        <Button variant="ghost" size="icon" className="only-small" asChild>
          <a
            href={href(workspace.id, { kind: "home", departmentId })}
            aria-label={ko ? "채팅으로 돌아가기" : "Back to chat"}
          >
            <ChevronLeft aria-hidden />
          </a>
        </Button>
        <h1 className="grow">{title}</h1>
        <NewIssue key={departmentId} department={current} board />
      </header>
      <div className="scroll">
        <div className="board">
          {loading ? (
            <Loading>{ko ? "이슈 불러오는 중…" : "Loading issues…"}</Loading>
          ) : (
            !groups.size && <EmptyIssues />
          )}
          {boardGroups.map(({ heading, states }) => {
            const rows = states.flatMap((s) => groups.get(s) ?? []);
            return (
              rows.length > 0 && (
                <section key={states[0]} className="group">
                  <h3>{heading}</h3>
                  {rows.map(card)}
                </section>
              )
            );
          })}
        </div>
      </div>
    </aside>
  );
}

function Opener({ issue }: { issue: Issue }) {
  const { opened_by, initiated_by } = issue;
  return (
    <span className="sr-only">
      {ko ? "작성자 " : "Opened by "}
      <bdi>{opened_by.name}</bdi> ·{" "}
      {roleLabel(opened_by.kind, issue.department_name)}
      {initiated_by.id !== opened_by.id && (
        <>
          {ko ? " · 요청자 " : " for "}
          <bdi>{initiated_by.name}</bdi>
        </>
      )}
    </span>
  );
}

function IssueRow({
  issue,
  state,
  duplicate,
}: {
  issue: Issue;
  state: Status;
  duplicate: boolean;
}) {
  const { workspace, approvals, error } = useWorkspace();
  const { worker, department_name } = issue;
  const number = issueNumber(issue);
  const approval =
    state === "waiting_approval"
      ? approvals.find((a) => matchesRequest(issue, a))
      : null;
  const age =
    !error && state === "running"
      ? ko
        ? "지금"
        : "now"
      : relativeTime(approval?.created_at ?? issue.updated_at, true);
  return (
    <a className="li" href={issueLink(workspace.id, issue)}>
      <StatusGlyph status={state} />
      <bdi className="mut sm num k" aria-hidden>
        {number}
      </bdi>
      <span className="issue-row-title">
        <span className="sr-only">
          <bdi>{number}</bdi> · <bdi>{department_name}</bdi>
        </span>
        <bdi className="cut">{issue.title}</bdi>
        {duplicate && (
          <span className="mut sm" aria-hidden>
            <span className="only-small">
              <bdi>{number}</bdi> ·{" "}
            </span>
            <bdi>{department_name}</bdi>
          </span>
        )}
        <span className="sr-only">
          {worker ? (
            <>
              <bdi>{worker.name}</bdi> · {roleLabel(worker.kind)}
            </>
          ) : (
            noWorker
          )}
        </span>
        <Opener issue={issue} />
      </span>
      <span className="row sm d" aria-hidden>
        {worker ? (
          <>
            <ActorMark actor={worker} small />
            <bdi>{worker.name}</bdi>
          </>
        ) : (
          <span className="mut">{noWorker}</span>
        )}
      </span>
      <span className="mut sm num">{age}</span>
    </a>
  );
}

type Menu = { onMenu: () => void };

function AllIssues({ onMenu }: Menu) {
  const index = useWorkspace();
  const { workspace, issues, departments } = index;
  const [filter, setFilter] = useState("all");
  const department = departments.find((d) => d.id === filter);
  const groups = byStatus(index, department?.id);
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const issue of issues) {
    const number = issueNumber(issue);
    if (seen.has(number)) duplicates.add(number);
    seen.add(number);
  }
  return (
    <Page
      title={ko ? "모든 이슈" : "All issues"}
      onMenu={onMenu}
      actions={
        departments.length > 0 ? (
          <>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  type="button"
                  variant="outline"
                  className="issue-filter"
                >
                  <bdi className="cut">
                    {department?.name ?? allDepartments}
                  </bdi>
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                className="product issue-filters"
                align="end"
                onCloseAutoFocus={(event) => {
                  // New issue may have opened while the filter was closing.
                  if (document.activeElement?.closest('[role="dialog"]'))
                    event.preventDefault();
                }}
              >
                <DropdownMenuRadioGroup
                  value={department?.id ?? "all"}
                  onValueChange={setFilter}
                >
                  <DropdownMenuRadioItem value="all">
                    {allDepartments}
                  </DropdownMenuRadioItem>
                  {departments.map((d) => (
                    <DropdownMenuRadioItem key={d.id} value={d.id}>
                      <bdi>{d.name}</bdi>
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
            <NewIssue department={department} />
          </>
        ) : (
          <Button asChild>
            <a href={href(workspace.id, { kind: "new" })}>
              {ko ? "새 부서" : "New department"}
            </a>
          </Button>
        )
      }
    >
      {!groups.size && <EmptyIssues />}
      {boardGroups
        .flatMap((group) => group.states)
        .map((state) => {
          const rows = groups.get(state);
          return (
            rows && (
              <section className="group issue-group" key={state}>
                <h3>{statusLabel(state)}</h3>
                <div className="list">
                  {rows.map((issue) => (
                    <IssueRow
                      key={issue.id}
                      issue={issue}
                      state={state}
                      duplicate={duplicates.has(issueNumber(issue))}
                    />
                  ))}
                </div>
              </section>
            )
          );
        })}
    </Page>
  );
}

// Inbox previews and requests can outlive a rename. Resolve names by ID
// against the current index without polling every conversation.
function currentNames(issue: Issue, department?: Department): Issue {
  if (!department || department.id !== issue.department_id) return issue;
  const opener = issue.opened_by;
  return {
    ...issue,
    department_name: department.name,
    opened_by:
      opener.kind === "coordinator" && opener.id === department.coordinator.id
        ? department.coordinator
        : opener,
  };
}

function InboxLink({
  id,
  to,
  actor,
  departmentName,
  timestamp,
  issue,
}: {
  id: string;
  to: string;
  actor: Actor;
  departmentName: string;
  timestamp: number;
  issue?: Issue;
}) {
  return (
    <a className="row inbox-link" id={id} href={to}>
      <ActorMark actor={actor} />
      <span className="grow">
        <b>
          <bdi>{issue?.title ?? departmentName}</bdi>
        </b>
        <br />
        <span className="mut sm">
          {issue && (
            <>
              <bdi>{issueNumber(issue)}</bdi> ·{" "}
            </>
          )}
          {issue && !issue.worker && (
            <>
              {noWorker} · {ko ? "작성자 " : "Opened by "}
            </>
          )}
          <bdi>{actor.name}</bdi>, {roleLabel(actor.kind, departmentName)}
          {actor.kind !== "worker" && issue && (
            <>
              {" "}
              · <bdi>{departmentName}</bdi>
            </>
          )}
          {" · "}
          {relativeTime(timestamp)}
        </span>
        {issue?.worker && <Opener issue={issue} />}
      </span>
    </a>
  );
}

function RequestRow({
  approval,
  primary,
}: {
  approval: Approval;
  primary: boolean;
}) {
  const { workspace, departments, issues, partial, refresh } = useWorkspace();
  const heading = useId();
  const { department_id: departmentId, issue_id: issueId } = approval;
  const indexed = issues.find((i) => i.id === issueId);
  // Issue summaries have a latest attempt. The home conversation and any
  // issue outside the bounded index need their own verified details.
  const current = departments.find((d) => d.id === departmentId);
  const detail = useIssue(
    departmentId,
    indexed ? null : issueId,
    partial.departments && !current,
  );
  const home = useDepartment(issueId ? null : departmentId);
  const snapshot = indexed ?? detail.data?.issue;
  const issue = snapshot && currentNames(snapshot, current);
  const department = home.data?.department;
  const run =
    issue?.latest_run ??
    home.data?.thread.attempts.items.find((r) => r.id === approval.run_id);
  const actor = issue?.worker ?? department?.coordinator;
  const name = issue?.department_name ?? department?.name;
  const source = issueId ? detail : home;
  const to = href(
    workspace.id,
    issueId
      ? { kind: "issue", departmentId, issueId }
      : { kind: "home", departmentId },
  );
  const coordinator = current?.coordinator;
  if (source.loading)
    return (
      <Loading>{ko ? "승인 요청 불러오는 중…" : "Loading approval…"}</Loading>
    );
  if (
    !actor ||
    !run ||
    !name ||
    source.error ||
    (issue
      ? !matchesRequest(issue, approval)
      : (coordinator && coordinator.id !== approval.actor_id) ||
        actor.id !== approval.actor_id ||
        run.actor.id !== actor.id ||
        run.status !== "waiting_approval" ||
        run.ended_at !== null)
  )
    return (
      <section className="stack">
        <Problem>
          {source.error ??
            (ko
              ? "승인 요청자를 확인할 수 없습니다."
              : "Couldn’t verify who made this request.")}
        </Problem>
        <div className="row">
          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              source.refresh();
              refresh();
            }}
          >
            {text.retry}
          </Button>
          <Button variant="outline" size="sm" asChild>
            <a href={to}>
              {issueId ? openIssue : ko ? "채팅 열기" : "Open chat"}
            </a>
          </Button>
        </div>
      </section>
    );
  return (
    <section aria-labelledby={heading}>
      <InboxLink
        id={heading}
        to={to}
        issue={issue}
        actor={actor}
        departmentName={name}
        timestamp={approval.created_at}
      />
      <ApprovalCard
        approval={approval}
        actor={actor}
        run={run}
        primary={primary}
      />
    </section>
  );
}

function Review({ issue, primary }: { issue: Issue; primary: boolean }) {
  const { workspace, error, departments, partial } = useWorkspace();
  const department = departments.find((d) => d.id === issue.department_id);
  const pollNames = partial.departments && !department;
  const action = useAction();
  // A receipt can replay the earlier decision for an issue since reopened.
  // Block until the first new index snapshot after this reply, even if a
  // background poll also completed while the write was in flight.
  const snapshot = useRef(issue);
  useLayoutEffect(() => {
    snapshot.current = issue;
  }, [issue]);
  const [waitingForRefresh, setWaitingForRefresh] = useState<Issue | null>(
    null,
  );
  const checking = waitingForRefresh === issue;
  const heading = useId();
  const to = issueLink(workspace.id, issue);
  const detail = useIssue(issue.department_id, issue.id, pollNames);
  const latest = detail.data?.issue;
  const run = issue.latest_run;
  const current =
    latest &&
    issueState(latest) === "in_review" &&
    latest.latest_run?.id === run?.id &&
    latest.latest_run?.actor.id === run?.actor.id &&
    latest.worker?.id === issue.worker?.id &&
    (!run || run.actor.id === issue.worker?.id);
  const display =
    pollNames && current ? latest : currentNames(issue, department);
  const messages = detail.data?.thread.messages;
  const result =
    current &&
    run &&
    messages?.items
      .slice()
      .reverse()
      .find(
        (m) =>
          m.kind === "result" &&
          m.run_id === run.id &&
          m.actor.kind === "worker" &&
          m.actor.id === run.actor.id,
      );
  const blocked =
    action.busy || !!error || !!detail.error || !current || checking;

  async function done() {
    if (blocked) return;
    const receipt = await action.submit({
      action: "set_status",
      issue_id: issue.id,
      status: "done",
    });
    if (receipt) setWaitingForRefresh(snapshot.current);
  }

  return (
    <section aria-labelledby={heading}>
      <InboxLink
        id={heading}
        to={to}
        issue={display}
        actor={display.worker ?? display.opened_by}
        departmentName={display.department_name}
        timestamp={issue.updated_at}
      />
      <div className="review-result">
        {detail.loading ? (
          <Loading>{ko ? "결과 불러오는 중…" : "Loading result…"}</Loading>
        ) : detail.error || !current ? (
          <div className="row">
            <Problem>
              {detail.error ??
                (ko
                  ? "이슈가 변경되었습니다. 최신 상태를 확인하세요."
                  : "The issue changed. Check its current status.")}
            </Problem>
            <Button variant="outline" size="sm" onClick={detail.refresh}>
              {text.retry}
            </Button>
          </div>
        ) : result && result.body.trim() ? (
          <p dir="auto">
            <MentionText
              body={result.body}
              mentions={result.mentions.map((mention) => {
                if (
                  mention.kind === "worker" ||
                  department?.coordinator.id !== mention.actor_id
                )
                  return mention;
                return {
                  ...mention,
                  name:
                    mention.kind === "department"
                      ? department.name
                      : department.coordinator.name,
                };
              })}
            />
          </p>
        ) : run && messages?.next_before ? (
          <Button
            variant="outline"
            size="sm"
            disabled={!!detail.loadingOlder}
            onClick={() => detail.older("messages")}
          >
            {ko ? "이전 결과 불러오기" : "Load earlier result"}
          </Button>
        ) : (
          <p className="mut sm">
            {ko
              ? "작업자가 남긴 결과가 없습니다."
              : "No worker result available."}
          </p>
        )}
      </div>
      {action.error && <Problem>{action.error}</Problem>}
      <div className="row">
        <Button
          variant={primary ? "default" : "outline"}
          size="sm"
          disabled={blocked}
          onClick={done}
        >
          {checking
            ? ko
              ? "상태 확인 중…"
              : "Checking status…"
            : ko
              ? "완료 처리"
              : "Mark done"}
        </Button>
        <Button variant="outline" size="sm" asChild>
          <a href={to}>{openIssue}</a>
        </Button>
      </div>
    </section>
  );
}

// Mount only the visible page of inbox queries. Issue details are one-shot
// unless a truncated department list cannot keep their names up to date.
const pageSize = 8;

function NeedsYou({ onMenu }: Menu) {
  const { issues, approvals, partial, error } = useWorkspace();
  const [page, setPage] = useState(0);
  const reviews = issues.filter((i) => issueState(i) === "in_review");
  const items = [...approvals, ...reviews];
  const lastPage = Math.max(0, Math.ceil(items.length / pageSize) - 1);
  const current = Math.min(page, lastPage);
  if (current !== page) setPage(current);
  const start = current * pageSize;
  return (
    <Page title={needsYou} onMenu={onMenu}>
      <div className="stack inbox">
        {!items.length && !error && (
          <p className="row mut">
            <Inbox size={16} aria-hidden />
            {partial.approvals || partial.issues
              ? ko
                ? "최근 항목 중 확인할 내용이 없습니다."
                : "No recent items need you."
              : ko
                ? "지금 확인할 내용이 없습니다."
                : "Nothing needs you right now."}
          </p>
        )}
        {items
          .slice(start, start + pageSize)
          .map((item, index) =>
            "actor_id" in item ? (
              <RequestRow key={item.id} approval={item} primary={index === 0} />
            ) : (
              <Review
                key={[item.id, item.updated_at, item.latest_run?.id].join("/")}
                issue={item}
                primary={index === 0}
              />
            ),
          )}
        {lastPage > 0 && (
          <div className="row">
            <Button
              size="sm"
              variant="outline"
              disabled={!current}
              onClick={() => setPage(current - 1)}
            >
              {ko ? "이전" : "Previous"}
            </Button>
            <span className="mut sm num">
              {current + 1} / {lastPage + 1}
            </span>
            <Button
              size="sm"
              variant="outline"
              disabled={current >= lastPage}
              onClick={() => setPage(current + 1)}
            >
              {ko ? "다음" : "Next"}
            </Button>
          </div>
        )}
      </div>
    </Page>
  );
}

export function Lists({
  route,
  onMenu,
}: Menu & {
  route: Extract<Route, { kind: "issues" | "inbox" }>;
}) {
  return route.kind === "issues" ? (
    <AllIssues onMenu={onMenu} />
  ) : (
    <NeedsYou onMenu={onMenu} />
  );
}
