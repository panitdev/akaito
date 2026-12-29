import {
  AgentChatTurn,
  AgentReply,
  AgentUserMessage,
} from "@charlotte-ui/labs/agent-chat";
import { useState } from "react";
import { language } from "../text";
import { useRun, useWorkspace } from "./data";
import {
  issueCardState,
  providerFailure,
  roleLabel,
  runState,
  statusLabel,
} from "./labels";
import type { Department, Issue, Message, Run, Thread } from "./model";
import { href } from "./routes";
import { RunProgress } from "./run";
import { IssueCard, MentionText } from "./shared";
import { delivery, isLive, preview, transcript } from "./timeline";
export { isLive } from "./timeline";

const ko = language === "ko";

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
      ? providerFailure(result.body)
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
  const rows = [];
  for (const row of transcript(department, thread, index.issues, wakeRunId)) {
    if (row.type === "turn") {
      const { key, run, result, issues, woke } = row;
      rows.push(
        <Turn
          key={key}
          woke={woke}
          run={run}
          result={result}
          issues={issues}
          issueId={issueId}
          fresh={
            key === freshRunId &&
            (!!result || (!!run && (isLive(run) || run.status === "unknown")))
          }
        />,
      );
      continue;
    }
    const { message } = row;
    if (row.type === "notice") {
      const { issue } = row;
      const id = message.linked_issue_id!;
      if (issue && row.card) {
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
    } else {
      const { target, key, issues } = row;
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
      if (issues)
        rows.push(
          <Turn
            key={"cards-" + key}
            issues={issues}
            issueId={issueId}
            fresh={false}
          />,
        );
    }
  }
  return rows;
}
