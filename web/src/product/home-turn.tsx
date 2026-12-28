import {
  AgentChatTurn,
  AgentReply,
  AgentUserMessage,
} from "@charlotte-ui/labs/agent-chat";
import { useState } from "react";
import { language } from "../text";
import { useRun, useWorkspace } from "./data";
import {
  endedDelivery,
  issueCardState,
  roleLabel,
  runState,
  statusLabel,
} from "./labels";
import type {
  Department,
  Issue,
  Message,
  Run,
  RunEvent,
  Thread,
} from "./model";
import { href } from "./routes";
import { RunProgress } from "./run";
import { IssueCard, MentionText } from "./shared";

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
  if (message.delivery === "missed") return endedDelivery(message.delivery);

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

// Owner run views omit native_stop_reason. Match only the exact terminal
// results written by builtin/turn.rs, never arbitrary assistant prose.
const failures = new Map([
  [
    "API key rejected. API 키가 거부되었습니다.",
    {
      code: "key_rejected",
      message: ko
        ? "제공업체가 API 키를 거부했습니다. 설정에서 키를 교체하세요."
        : "The provider rejected the API key. Replace it in settings.",
      settings: true,
    },
  ],
  [
    "Limit reached. 사용 한도에 도달했습니다.",
    {
      code: "limit_reached",
      message: ko
        ? "사용 한도에 도달했습니다. 잠시 후 더 짧은 요청으로 다시 시도하세요."
        : "The usage limit was reached. Wait a bit and try a shorter request.",
      settings: false,
    },
  ],
  [
    "Model unavailable. 모델을 사용할 수 없습니다.",
    {
      code: "model_unavailable",
      message: ko
        ? "이 모델을 사용할 수 없습니다. 설정에서 다른 모델을 선택하세요."
        : "This model is unavailable. Choose another model in settings.",
      settings: true,
    },
  ],
  [
    "Provider unreachable. 제공업체에 연결할 수 없습니다.",
    {
      code: "provider_unreachable",
      message: ko
        ? "제공업체에 연결할 수 없습니다. 잠시 후 다시 시도하세요."
        : "Couldn’t reach the provider. Try again in a few minutes.",
      settings: false,
    },
  ],
]);
function Turn({
  woke,
  run,
  result,
  issues,
  issueId,
  fresh,
}: {
  woke?: boolean;
  run?: Run;
  result?: Message;
  issues?: Issue[];
  issueId?: string;
  fresh: boolean;
}) {
  const index = useWorkspace();
  const live = !!run && isLive(run);
  const [loaded, setLoaded] = useState(live);
  const [expanded, setExpanded] = useState(live);
  const progress = useRun(run && (loaded || live) ? run : null);
  const streaming = run?.status === "running";
  const [animate] = useState(fresh || live);
  const failure =
    run?.status === "failed" && result?.kind === "result"
      ? failures.get(result.body)
      : undefined;

  return (
    <AgentChatTurn fresh={fresh}>
      {woke && (
        <span className="mut sm">
          {ko
            ? "머신이 다시 연결되어 작업을 이어갑니다."
            : "The machine reconnected and started this turn."}
        </span>
      )}
      {run && (
        <RunProgress
          run={run}
          progress={progress}
          primary={!issueId}
          onOpenChange={(open) => {
            setExpanded(open);
            if (open) setLoaded(true);
          }}
        />
      )}
      {result && (
        <span className="sr-only">
          {result.actor.name} · {roleLabel(result.actor.kind)}
        </span>
      )}
      {failure ? (
        <p data-failure={failure.code}>
          {failure.message}{" "}
          {failure.settings && run?.actor.department_id && (
            <a
              className="underline"
              href={href(index.workspace.id, {
                kind: "settings",
                departmentId: run.actor.department_id,
              })}
            >
              {ko ? "부서 설정" : "Department settings"}
            </a>
          )}
        </p>
      ) : (
        (result?.body || live) && (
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
        )
      )}
      {!!issues?.length && (
        <div className="answer-group">
          {issues.map((issue) => (
            <IssueCard
              key={issue.id}
              issue={issue}
              workspaceId={index.workspace.id}
              current={issue.id === issueId}
              {...issueCardState(issue, index)}
            />
          ))}
        </div>
      )}
    </AgentChatTurn>
  );
}

export function useTranscript(
  department: Department,
  thread: Thread,
  index: ReturnType<typeof useWorkspace>,
  issueId?: string,
  freshRunId?: string | null,
  wakeRunId?: string | null,
) {
  const messages = thread.messages.items;
  const attempts = thread.attempts.items;
  // A newer wake-up can replace last_wakeup while older turns are still visible.
  const fired = new Set(
    thread.activity.items
      .filter((a) => a.action === "wakeup_fired" && a.actor.kind === "system")
      .map((a) => a.after),
  );
  if (wakeRunId) fired.add(wakeRunId);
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
  // A card may be anchored by an attempt or its input/result on a separate page.
  const visibleTurns = new Set([...runs.keys(), ...origins.values()]);
  const mentioned = new Set<string>();
  const issues = new Map<string, Issue>();
  const cards = new Map<string, Issue[]>();
  for (const issue of [...index.issues].reverse()) {
    if (issue.department_id !== department.id) continue;
    issues.set(issue.id, issue);
    const key =
      issue.run_id ??
      (issue.origin_message_id && origins.get(issue.origin_message_id));
    if (key && visibleTurns.has(key)) {
      mentioned.add(issue.id);
      const group = cards.get(key) ?? [];
      group.push(issue);
      cards.set(key, group);
    }
  }
  const rows = [];

  // Every completed run posts a result, even when its body is empty.
  // Unmatched completed attempts precede the retained message page.
  // Keep the run key when loading its result to preserve disclosure focus.
  for (const run of attempts) {
    if (!replies.has(run.id) && !isLive(run) && run.status !== "unknown")
      rows.push(
        <Turn
          key={run.id}
          woke={fired.has(run.id)}
          run={run}
          issues={cards.get(run.id)}
          issueId={issueId}
          fresh={false}
        />,
      );
  }

  const shown = new Set<string>();
  for (const message of messages) {
    const key = origins.get(message.id)!;
    const target = runs.get(key);
    if (message.kind === "notice") {
      const id = message.linked_issue_id;
      if (!id) continue;
      const issue = issues.get(id);
      if (issue && !mentioned.has(id)) {
        mentioned.add(id);
        rows.push(
          <div className="answer-group" key={message.id}>
            <IssueCard
              issue={issue}
              workspaceId={index.workspace.id}
              current={id === issueId}
              {...issueCardState(issue, index)}
            />
          </div>,
        );
        continue;
      }
      const source =
        issue?.latest_run?.id === message.source_run_id
          ? issue.latest_run
          : null;
      const worker = message.source_worker_name ?? source?.actor.name;
      const status = message.source_status ?? source?.status;
      rows.push(
        <a
          key={message.id}
          className="home-notice mut sm"
          href={href(index.workspace.id, {
            kind: "issue",
            departmentId: department.id,
            issueId: id,
          })}
        >
          <span className="sr-only">
            {message.actor.name} · {roleLabel(message.actor.kind)}{" "}
          </span>
          {issue && `#${issue.number} · `}
          {worker && (
            <>
              <bdi>{worker}</bdi>
              {" · "}
            </>
          )}
          {status
            ? statusLabel(runState(status))
            : ko
              ? "이슈 업데이트"
              : "Issue updated"}
          <span className="sr-only"> {issue?.title}</span>
        </a>,
      );
    } else if (message.actor.kind === "human") {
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
          <span className="sr-only">
            {message.actor.name} · {roleLabel(message.actor.kind)}
          </span>
          {!["delivered", "included"].includes(message.delivery) && (
            <div className="mut sm">{delivery(message, target)}</div>
          )}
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
          woke={last && fired.has(key)}
          result={message}
          run={run}
          issues={linked}
          issueId={issueId}
          fresh={last && key === freshRunId}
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
        woke={fired.has(run.id)}
        run={run}
        issues={cards.get(run.id)}
        issueId={issueId}
        fresh={run.id === freshRunId}
      />,
    );
  }
  return rows;
}
