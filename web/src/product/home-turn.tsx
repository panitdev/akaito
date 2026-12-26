import {
  AgentChatTurn,
  AgentNotice,
  AgentReply,
  AgentUserMessage,
} from "@charlotte-ui/labs/agent-chat";
import { Info } from "lucide-react";
import {
  useLayoutEffect,
  useRef,
  useState,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from "react";
import { language } from "../text";
import { useIssue, useRun, useWorkspace } from "./data";
import { issueCardState, roleLabel, runState, statusLabel } from "./labels";
import type {
  Department,
  Issue,
  IssueDetail,
  Message,
  Run,
  RunEvent,
  Thread,
} from "./model";
import { href } from "./routes";
import { RunProgress } from "./run";
import { ActorMark, IssueCard, MentionText, StatusGlyph } from "./shared";

const ko = language === "ko";

export function isLive(run: Run) {
  return [
    "queued",
    "starting",
    "running",
    "waiting_approval",
    "canceling",
  ].includes(run.status);
}

function delivery(message: Message, target?: Run) {
  if (message.delivery === "delivered") return ko ? "전달됨" : "Delivered";
  if (message.delivery === "none")
    return ko ? "기록만 됨" : "Saved without delivery";
  if (!target || !isLive(target) || target.status === "canceling")
    return ko ? "전달 미확인" : "Delivery unconfirmed";
  if (message.delivery === "queued")
    return ko ? "전달 대기 중" : "Queued for delivery";
  if (message.delivery === "steer")
    return ko ? "현재 턴에 전달 중" : "Sending to the current turn";
  return ko ? "전달 확인 대기 중" : "Awaiting delivery confirmation";
}

type Histories = Map<string, IssueDetail>;

// Interleaved notices share a single snapshot per issue. A later
// completion can postdate that snapshot and require another read.
function NoticeHistory({
  departmentId,
  issueId,
  source,
  update,
}: {
  departmentId: string;
  issueId: string;
  source: string;
  update: Dispatch<SetStateAction<Histories>>;
}) {
  const { data, refresh } = useIssue(departmentId, issueId, false);
  const requested = useRef(source);
  useLayoutEffect(() => {
    if (requested.current === source) return;
    requested.current = source;
    if (
      !data?.thread.attempts.items.some(
        (r) => r.id === source && r.ended_at !== null,
      )
    )
      refresh();
  }, [data, refresh, source]);
  useLayoutEffect(() => {
    if (!data) return;
    update((history) => new Map(history).set(issueId, data));
    return () =>
      update((history) => {
        const next = new Map(history);
        next.delete(issueId);
        return next;
      });
  }, [data, issueId, update]);
  return null;
}

function Notice({
  message,
  department,
  issue,
  history,
}: {
  message: Message;
  department: Department;
  issue?: Issue;
  history?: IssueDetail;
}) {
  const { workspace } = useWorkspace();
  const { linked_issue_id: id, source_run_id: source } = message;
  const run =
    issue?.latest_run?.id === source
      ? issue.latest_run
      : history?.thread.attempts.items.find((r) => r.id === source);
  const worker = run?.ended_at != null ? run.actor : null;
  const title = issue?.title ?? history?.issue.title;
  const status = run && worker && runState(run.status);
  const review =
    status === "succeeded" &&
    issue?.latest_run?.id === source &&
    issue.status === "in_review";
  const note = (
    <AgentNotice
      icon={
        status ? (
          <StatusGlyph status={review ? "in_review" : status} decorative />
        ) : (
          <Info size={16} />
        )
      }
    >
      <span className="sr-only">
        {message.actor.name} · {roleLabel(message.actor.kind)}{" "}
      </span>
      {message.body && (
        <span className="whitespace-pre-wrap">{message.body} </span>
      )}
      {worker && status ? (
        <>
          <ActorMark actor={worker} small /> <bdi>{worker.name}</bdi>
          {status === "succeeded"
            ? ko
              ? "님이 완료함"
              : " finished"
            : " · " + statusLabel(status) + " ·"}
        </>
      ) : ko ? (
        "이슈 업데이트"
      ) : (
        "Issue updated"
      )}
      {id && (
        <>
          {" "}
          <bdi className="home-notice-link">
            {title ?? (ko ? "이슈 열기" : "Open issue")}
          </bdi>
        </>
      )}
      {worker && (
        <span className="sr-only">
          {" "}
          · {roleLabel(worker.kind, department.name)}
          {review && " · " + statusLabel("in_review")}
        </span>
      )}
    </AgentNotice>
  );
  return id ? (
    <a
      className="home-notice"
      href={href(workspace.id, {
        kind: "issue",
        departmentId: department.id,
        issueId: id,
      })}
    >
      {note}
    </a>
  ) : (
    note
  );
}

// A follow-up can begin a new turn without changing the run. Never join
// partial prose across the boundary or substitute it for a recorded result.
function preview(events: RunEvent[]) {
  let text = "";
  for (const { event } of events) {
    if (event.type === "turn_started" || event.type === "turn_finished")
      text = "";
    if (event.type === "text_delta") text += event.text;
  }
  return text || undefined;
}

function Turn({
  run,
  result,
  issues,
  issueId,
  fresh,
  delivered,
}: {
  run?: Run;
  result?: Message;
  issues?: Issue[];
  issueId?: string;
  fresh: boolean;
  delivered?: ReactNode;
}) {
  const index = useWorkspace();
  const live = !!run && isLive(run);
  const [loaded, setLoaded] = useState(live);
  const [expanded, setExpanded] = useState(live);
  const progress = useRun(run && (loaded || live) ? run : null);
  const streaming = run?.status === "running";
  const [animate] = useState(fresh || live);

  return (
    <AgentChatTurn
      fresh={fresh}
      className={delivered ? "home-delivered" : undefined}
    >
      {run && (
        <div className="home-progress">
          {delivered}
          <RunProgress
            run={run}
            progress={progress}
            primary={!issueId}
            onOpenChange={(open) => {
              setExpanded(open);
              if (open) setLoaded(true);
            }}
          />
        </div>
      )}
      {(result?.body || live) && (
        <AgentReply
          className={live && (expanded || !streaming) ? "hidden" : undefined}
          text={
            result?.body ??
            (streaming && !expanded ? preview(progress.events) : undefined)
          }
          streaming={streaming}
          fresh={animate}
          labels={{
            thinking: ko ? "생각 중" : "Thinking",
            responding: ko ? "답변 중" : "Responding",
          }}
          render={
            result?.mentions.length
              ? (text) => (
                  <span className="whitespace-pre-wrap">
                    <MentionText body={text} mentions={result.mentions} />
                  </span>
                )
              : undefined
          }
        />
      )}
      {issues?.map((issue) => (
        <IssueCard
          key={issue.id}
          issue={issue}
          workspaceId={index.workspace.id}
          current={issue.id === issueId}
          {...issueCardState(issue, index)}
        />
      ))}
    </AgentChatTurn>
  );
}

export function useTranscript(
  department: Department,
  thread: Thread,
  index: ReturnType<typeof useWorkspace>,
  issueId?: string,
  freshRunId?: string | null,
) {
  const messages = thread.messages.items;
  const attempts = thread.attempts.items;
  const runs = new Map(attempts.map((run) => [run.id, run]));
  const origins = new Map<string, string>();
  const replies = new Map<string, Message>();
  for (const run of attempts)
    if (run.origin_message_id) origins.set(run.origin_message_id, run.id);

  // Several human messages can share one attempt. Associate its cards and
  // progress once, with the result or the last visible input while running.
  for (const message of messages) {
    if (message.run_id && message.actor.kind === "coordinator")
      replies.set(message.run_id, message);
    origins.set(
      message.id,
      message.run_id ??
        message.delivery_run_id ??
        origins.get(message.id) ??
        message.id,
    );
  }
  const issues = new Map<string, Issue>();
  const cards = new Map<string, Issue[]>();
  for (const issue of [...index.issues].reverse()) {
    if (issue.department_id !== department.id) continue;
    issues.set(issue.id, issue);
    const key =
      issue.run_id ??
      (issue.origin_message_id && origins.get(issue.origin_message_id));
    if (key) {
      const group = cards.get(key) ?? [];
      group.push(issue);
      cards.set(key, group);
    }
  }
  // Prefer the eight most recently mentioned distinct historical issues.
  // Unresolved notices still link through without borrowing a later worker.
  const [history, updateHistory] = useState<Histories>(() => new Map());
  const lookups = new Map<string, string>();
  if (!index.loading) {
    for (let i = messages.length - 1; i >= 0 && lookups.size < 8; i--) {
      const { kind, linked_issue_id: id, source_run_id: source } = messages[i];
      if (
        kind === "notice" &&
        id &&
        source &&
        !lookups.has(id) &&
        issues.get(id)?.latest_run?.id !== source
      )
        lookups.set(id, source);
    }
  }
  const rows = [];
  for (const [id, source] of lookups)
    rows.push(
      <NoticeHistory
        key={"history-" + id}
        departmentId={department.id}
        issueId={id}
        source={source}
        update={updateHistory}
      />,
    );

  // Every completed run posts a result, even when its body is empty.
  // Unmatched completed attempts precede the retained message page.
  // Keep the run key when loading its result to preserve disclosure focus.
  for (const run of attempts) {
    if (!replies.has(run.id) && !isLive(run) && run.status !== "unknown")
      rows.push(
        <Turn
          key={run.id}
          run={run}
          issues={cards.get(run.id)}
          issueId={issueId}
          fresh={false}
        />,
      );
  }
  const delivered = new Map<string, ReactNode>();
  const firstHuman = messages.find((m) => m.actor.kind === "human");
  const shown = new Set<string>();
  for (const [position, message] of messages.entries()) {
    const key = origins.get(message.id)!;
    const target = runs.get(key);
    if (message.kind === "notice") {
      rows.push(
        <Notice
          key={message.id}
          message={message}
          department={department}
          issue={issues.get(message.linked_issue_id ?? "")}
          history={history.get(message.linked_issue_id ?? "")}
        />,
      );
    } else if (message.actor.kind === "human") {
      const label = (
        <div className="home-delivery mut sm">
          {message === firstHuman && (
            <>
              <bdi>{message.actor.name}</bdi> · {roleLabel(message.actor.kind)}{" "}
              ·{" "}
            </>
          )}
          {delivery(message, target)}
        </div>
      );
      // A confirmed input immediately followed by its result can share
      // the compact status row. Other receipts stay beside their message.
      if (
        target &&
        message.delivery === "delivered" &&
        replies.get(key) === messages[position + 1] &&
        replies.has(key)
      )
        delivered.set(key, label);
      rows.push(
        <div className="home-user" key={message.id}>
          <AgentUserMessage
            queued={
              message.delivery === "queued" &&
              !!target &&
              isLive(target) &&
              target.status !== "canceling"
            }
          >
            <MentionText body={message.body} mentions={message.mentions} />
          </AgentUserMessage>
          {!delivered.has(key) && label}
        </div>,
      );
      if (!replies.has(key) && !target && cards.has(key) && !shown.has(key)) {
        rows.push(
          <Turn
            key={"cards-" + key}
            issues={cards.get(key)}
            issueId={issueId}
            fresh={false}
          />,
        );
        shown.add(key);
      }
    } else {
      const last = replies.get(key) === message;
      const run = last ? target : undefined;
      const linked = last ? cards.get(key) : undefined;
      // A stopped result can arrive before its independent attempt page.
      if (!run && !message.body && !linked?.length) continue;
      rows.push(
        <Turn
          key={last ? key : message.id}
          result={message}
          run={run}
          issues={linked}
          issueId={issueId}
          fresh={last && key === freshRunId}
          delivered={last && delivered.get(key)}
        />,
      );
      if (last) shown.add(key);
    }
  }
  for (const run of attempts) {
    if (shown.has(run.id) || (!isLive(run) && run.status !== "unknown"))
      continue;
    rows.push(
      <Turn
        key={run.id}
        run={run}
        issues={cards.get(run.id)}
        issueId={issueId}
        fresh={run.id === freshRunId}
      />,
    );
  }
  return rows;
}
