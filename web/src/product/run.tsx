import { motion, useReducedMotion, AnimatePresence } from "framer-motion";
import { still, travel } from "./motion";
import { Loading } from "../feedback";
import { Button } from "@charlotte-ui/button";
import {
  AgentMessage,
  AgentRun,
  AgentStep,
} from "@charlotte-ui/labs/agent-run";
import { ChevronRight, CircleAlert, Info } from "lucide-react";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useState,
  type ReactNode,
} from "react";
import { language, text } from "../text";
import { useAction, useWorkspace, type useRun } from "./data";
import {
  approvalState,
  awaitingResponse,
  matchesRun,
  runState,
  statusLabel,
} from "./labels";
import type { Actor, Approval, Decision, Run, RunEvent } from "./model";
import { StatusGlyph } from "./shared";
import "./run.css";

const ko = language === "ko";

function Problem({ children }: { children: ReactNode }) {
  return (
    <p className="run-problem sm" role="alert">
      <CircleAlert size={16} aria-hidden /> {children}
    </p>
  );
}

function decisionText(request: Approval, remaining: number) {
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

function useClock(until: number | null) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (until === null) return;
    const deadline = until;
    function update() {
      const time = Date.now();
      setNow(time);
      if (time < deadline)
        timer = window.setTimeout(update, Math.min(1000, deadline - time));
    }
    let timer = window.setTimeout(update, 0);
    return () => window.clearTimeout(timer);
  }, [until]);
  return now;
}

function countdown(ms: number) {
  const minutes = ms >= 60_000;
  const n = Math.ceil(ms / (minutes ? 60_000 : 1000));
  return ko
    ? `${n}${minutes ? "분" : "초"} 후 자동 거부`
    : `Denied automatically in ${n} ${minutes ? "min" : "sec"}`;
}

type ApprovalProps = {
  approval: Approval;
  actor: Actor;
  primary?: boolean;
  run?: Run;
  disabled?: boolean;
};

// Labs always renders a solid action and has no slot beside the buttons
// for the countdown. Use Charlotte buttons for the shared and inset views.
export function ApprovalCard(props: ApprovalProps) {
  return <Request key={props.approval.id} {...props} />;
}

function Request({
  approval,
  actor,
  primary,
  run,
  disabled,
  onReceipt,
}: ApprovalProps & { onReceipt?: (receipt: Approval) => void }) {
  const index = useWorkspace();
  const action = useAction();
  const heading = useId();
  const reduce = useReducedMotion();
  const [receipt, setReceipt] = useState<Approval | null>(null);
  const request = receipt && approval.decision === null ? receipt : approval;
  const { decision, expires_at } = request;
  const remaining =
    expires_at - useClock(decision === null ? expires_at : null);

  if (
    actor.id !== request.actor_id ||
    actor.department_id !== request.department_id ||
    actor.kind !== (request.issue_id === null ? "coordinator" : "worker") ||
    (run && (run.id !== request.run_id || run.actor.id !== actor.id))
  )
    return (
      <Problem>
        {ko
          ? "요청자를 확인할 수 없습니다."
          : "Couldn’t verify who made this request."}
      </Problem>
    );

  // The inbox contains only current requests. A run also has closed history.
  const current = run
    ? run.status === "waiting_approval" && run.ended_at === null
    : index.approvals.some(
        (a) =>
          a.id === request.id &&
          a.run_id === request.run_id &&
          a.actor_id === actor.id &&
          a.department_id === request.department_id &&
          a.issue_id === request.issue_id &&
          a.kind === request.kind &&
          a.summary === request.summary &&
          a.expires_at === expires_at,
      );
  const pending = decision === null && remaining > 0 && current;
  const blocked = disabled || action.busy || !!index.error;
  const command = pending
    ? ko
      ? "님이 명령을 실행하려고 합니다"
      : " wants to run a command"
    : ko
      ? "님이 명령 실행을 요청했습니다"
      : " requested permission to run a command";
  async function decide(next: Decision) {
    if (!pending || blocked || Date.now() >= expires_at) return;
    // Only the workspace client knows which choice can be retried after
    // an uncertain response, including across inbox and run views.
    const saved = await action.decide(request, next);
    if (saved) (onReceipt ?? setReceipt)(saved);
  }

  const decisionRow = pending ? (
    <motion.div
      key="actions"
      className="decision"
      exit={{ opacity: 0, height: 0 }}
      transition={reduce ? still : travel}
    >
      <div className="row">
        <Button
          type="button"
          size="sm"
          variant={primary ? "default" : "outline"}
          disabled={blocked}
          onClick={() => void decide("allow_once")}
        >
          {ko ? "한 번 허용" : "Allow once"}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={blocked}
          onClick={() => void decide("deny")}
        >
          {ko ? "거부" : "Deny"}
        </Button>
        <span className="mut sm">
          {action.busy
            ? ko
              ? "결정 저장 중…"
              : "Saving decision…"
            : countdown(remaining)}
        </span>
      </div>
      {action.error && <Problem>{action.error}</Problem>}
    </motion.div>
  ) : (
    <motion.div
      key="result"
      initial={reduce ? false : { height: 0, y: 8, opacity: 0 }}
      animate={{ height: "auto", y: 0, opacity: 1 }}
      transition={reduce ? still : travel}
      role="status"
      className="sm"
    >
      {decisionText(request, remaining)}
    </motion.div>
  );
  return (
    <div
      className="run-approval"
      data-pending={pending || undefined}
      role="group"
      aria-labelledby={heading}
    >
      <p
        id={heading}
        className={request.kind === "command" ? "command-title" : undefined}
      >
        <strong>
          <bdi>{actor.name}</bdi>
          {request.kind === "command" ? (
            command
          ) : (
            <>
              {ko ? "님의 승인 요청" : " requested approval"} ·{" "}
              <bdi>{request.kind}</bdi>
            </>
          )}
        </strong>
      </p>
      <pre dir="auto">{request.summary}</pre>
      {reduce ? (
        decisionRow
      ) : (
        <div className="settle">
          <AnimatePresence initial={false}>{decisionRow}</AnimatePresence>
        </div>
      )}
    </div>
  );
}

function useTimeline(events: RunEvent[], running: boolean) {
  // Keep the original key for every retained text fragment. When a poll
  // evicts the first fragment, the remaining prose must not replay its entrance.
  const last = events.at(-1)?.seq;
  const [previous, setPrevious] = useState<{
    last?: number;
    starts: Map<number, number>;
  }>(() => ({ starts: new Map() }));
  const starts = last === previous.last ? null : new Map<number, number>();

  const rows: ReactNode[] = [];
  // Updates lack native tool IDs. Fold only consecutive events when we
  // have seen the whole turn and exactly one tool can own the update.
  let tools: number | null = null;
  for (let i = 0; i < events.length; i++) {
    const { event, seq } = events[i];
    let label: string;
    switch (event.type) {
      case "turn_started":
        tools = 0;
        if (!rows.length) continue;
        label = ko ? "새 턴 시작" : "Next turn started";
        break;
      case "text_delta": {
        const start = previous.starts.get(seq) ?? seq;
        starts?.set(seq, start);
        let body = event.text;
        let next = events[i + 1]?.event;
        while (next?.type === "text_delta") {
          body += next.text;
          i++;
          starts?.set(events[i].seq, start);
          next = events[i + 1]?.event;
        }
        rows.push(
          <AgentMessage
            key={start}
            stream
            streaming={running && i === events.length - 1}
          >
            {body}
          </AgentMessage>,
        );
        continue;
      }
      case "tool_started":
      case "tool_updated":
      case "tool_finished": {
        let latest = event;
        const previous: string[] = [];
        if (event.type === "tool_started" && tools !== null) {
          tools++;
          while (tools === 1) {
            const next = events[i + 1]?.event;
            if (next?.type !== "tool_updated" && next?.type !== "tool_finished")
              break;
            if (latest.summary) previous.push(latest.summary);
            latest = next;
            i++;
            if (next.type === "tool_finished") break;
          }
        }
        const finished = latest.type === "tool_finished";
        if (finished && tools !== null) tools = Math.max(0, tools - 1);
        const name = event.type === "tool_started" ? event.name : null;
        const fallback = finished
          ? ko
            ? "도구 실행 종료"
            : "Tool finished"
          : name || (ko ? "도구 업데이트" : "Tool updated");
        const summary = latest.summary.trim() ? latest.summary : fallback;
        const [title, ...details] = summary.split(/\r?\n/);
        const active = !finished && running && i === events.length - 1;
        rows.push(
          <AgentStep
            key={seq}
            className="run-tool"
            state={active ? "running" : "pending"}
            title={title}
            meta={
              details.length ? <code>{details.join("\n")}</code> : undefined
            }
            description={
              name && (previous.length || summary !== name)
                ? [name, ...previous].join("\n")
                : undefined
            }
          />,
        );
        continue;
      }
      case "usage":
        label = ko
          ? `입력 토큰 ${event.input_tokens}개 · 출력 토큰 ${event.output_tokens}개`
          : `${event.input_tokens} input ${event.input_tokens === 1 ? "token" : "tokens"} · ${event.output_tokens} output ${event.output_tokens === 1 ? "token" : "tokens"}`;
        break;
      case "request_pending":
        label = ko ? "승인 요청" : "Approval requested";
        break;
      case "request_withdrawn":
        label = ko ? "승인 요청 철회" : "Approval withdrawn";
        break;
      case "turn_finished":
        label =
          (ko ? "턴 종료 · " : "Turn ended · ") +
          statusLabel(runState(event.outcome));
        break;
      case "runtime_disconnected":
        label = event.proven_stopped
          ? ko
            ? "런타임 연결이 끊어졌고 실행이 중지되었습니다."
            : "The runtime disconnected and stopped."
          : ko
            ? "중지를 확인하기 전에 런타임 연결이 끊어졌습니다."
            : "The runtime disconnected without confirming a stop.";
        break;
    }
    rows.push(
      <AgentMessage key={seq} className="run-note">
        {label}
      </AgentMessage>,
    );
  }
  if (starts) setPrevious({ last, starts });
  return rows;
}

type RunProps = {
  run: Run;
  issueId?: string | null;
  progress: ReturnType<typeof useRun>;
  primary?: boolean;
  onOpenChange?: (open: boolean) => void;
  onApprovalChange?: (state: ReturnType<typeof approvalState>) => void;
};

export function RunProgress(props: RunProps) {
  return <Attempt key={props.run.id} {...props} />;
}

function Attempt({
  run,
  issueId = null,
  progress,
  primary,
  onOpenChange,
  onApprovalChange,
}: RunProps) {
  const index = useWorkspace();
  const status = runState(run.status);
  const running = status === "running";
  const live = [
    "queued",
    "starting",
    "running",
    "waiting_approval",
    "canceling",
  ].includes(status);
  // Status changes should not close a run while someone is reading it.
  const [expanded, setExpanded] = useState(live);
  const count = progress.events.at(-1)?.seq;
  const now = useClock(
    running || status === "waiting_approval" ? Infinity : null,
  );
  const minutes =
    run.started_at === null ? 0 : Math.floor((now - run.started_at) / 60_000);

  const reduce = useReducedMotion();
  const [closing, setClosing] = useState(false);
  const visible = expanded || closing;
  // On a cold disclosure the first event page supplies the target height.
  const reveal = expanded && (!progress.loading || live);
  const rows = useTimeline(visible ? progress.events : [], running);

  // Retain a POST receipt only while this attempt's bounded history
  // still has an undecided copy. A refresh supplies the machine response.
  const [receipts, setReceipts] = useState(() => new Map<string, Approval>());
  const retained = new Map<string, Approval>();
  const approvals: Approval[] = [];
  for (const request of progress.approvals) {
    if (!matchesRun(run, issueId, request)) continue;
    const receipt = request.decision === null && receipts.get(request.id);
    if (receipt) retained.set(request.id, receipt);
    approvals.push(receipt || request);
  }
  if (retained.size !== receipts.size) setReceipts(retained);
  const outstanding = (a: Approval) => live && awaitingResponse(a);
  const pending = approvals.filter(outstanding);
  const first = pending.find((a) => a.decision === null && a.expires_at > now);
  const approval = approvalState(
    run,
    issueId,
    { approvals, error: progress.error },
    index,
    now,
  );
  useLayoutEffect(() => {
    onApprovalChange?.(approval);
  }, [onApprovalChange, approval]);
  const display = approval ?? status;
  let label = statusLabel(display);
  if (running && minutes > 0)
    label = ko ? `${minutes}분째 작업 중` : `Working for ${minutes} min`;
  return (
    <div className="run-progress" data-live={running || undefined}>
      <details open={visible}>
        <summary
          aria-expanded={expanded}
          className={status === "succeeded" ? "finished" : undefined}
          onClick={(event) => {
            event.preventDefault();
            setClosing(expanded && !reduce);
            setExpanded(!expanded);
            onOpenChange?.(!expanded);
          }}
        >
          {status === "succeeded" ? (
            ko ? (
              "작업 과정"
            ) : (
              "How this was done"
            )
          ) : (
            <>
              <StatusGlyph status={display} decorative />
              {label}
            </>
          )}
          {status !== "succeeded" && count !== undefined && (
            <span className="mut sm">
              ·{" "}
              {ko
                ? `${count}단계`
                : `${count} ${count === 1 ? "step" : "steps"}`}
            </span>
          )}
          <motion.span
            className="shrink-0"
            initial={false}
            animate={{ rotate: reveal ? 90 : 0 }}
            transition={reduce ? still : travel}
          >
            <ChevronRight size={16} aria-hidden />
          </motion.span>
        </summary>
        <motion.div
          className="fold"
          inert={!expanded}
          initial={false}
          animate={{ height: reveal ? "auto" : 0 }}
          transition={reduce ? still : travel}
          onAnimationComplete={() => {
            if (!expanded) setClosing(false);
          }}
        >
          {visible && rows.length > 0 && (
            <AgentRun className="run-steps" nodeSize={26} revealOnMount={false}>
              {rows}
            </AgentRun>
          )}
          {visible &&
            !rows.length &&
            !progress.loading &&
            !progress.error &&
            status !== "canceling" &&
            status !== "unknown" && (
              <p className="mut sm">
                {ko
                  ? "아직 기록된 진행 상황이 없습니다."
                  : "No progress recorded yet."}
              </p>
            )}
          {visible &&
            approvals
              .filter((a) => !outstanding(a))
              .map((approval) => (
                <ApprovalCard
                  key={approval.id}
                  approval={approval}
                  actor={run.actor}
                  run={run}
                />
              ))}
          {visible && !live && approvals.some(awaitingResponse) && (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={progress.refresh}
            >
              {ko ? "머신 응답 확인" : "Check for a response"}
            </Button>
          )}
        </motion.div>
      </details>
      {status === "unknown" && (
        <p className="run-info sm">
          {ko
            ? "작업이 진행 중일 수 있습니다. 머신을 확인해 주세요."
            : "Work may still be running. Check the machine."}
        </p>
      )}
      {status === "canceling" && (
        <p className="run-info sm">
          {ko
            ? "머신에서 중지를 확인할 때까지 기다리는 중입니다."
            : "Waiting for the machine to confirm the stop."}
        </p>
      )}
      {progress.loading && (
        <Loading>{ko ? "진행 상황 불러오는 중…" : "Loading progress…"}</Loading>
      )}
      {approvals.length !== progress.approvals.length && (
        <Problem>
          {ko
            ? "이 실행의 승인 요청을 확인할 수 없습니다."
            : "Couldn’t verify an approval request for this run."}
        </Problem>
      )}
      {progress.error && (
        <div className="row">
          <Problem>{progress.error}</Problem>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={progress.refresh}
          >
            {text.retry}
          </Button>
        </div>
      )}
      {progress.historyLost && (
        <p className="run-info sm" role="status">
          <Info aria-hidden size={16} />
          {ko
            ? "이전 세션을 재개하지 못해 새 세션에서 작업을 시작했습니다."
            : "The previous session couldn’t resume. Work started in a new session."}
        </p>
      )}
      {progress.truncated && (
        <p className="run-info sm">
          <Info aria-hidden size={16} />
          {ko
            ? "이전 진행 상황이나 승인 기록 일부가 생략되었습니다."
            : "Some earlier steps or approval records are omitted."}
        </p>
      )}
      {pending.map((approval) => (
        <Request
          key={approval.id}
          approval={approval}
          actor={run.actor}
          run={run}
          primary={primary && approval === first}
          disabled={!!progress.error}
          onReceipt={(saved) =>
            setReceipts((previous) => new Map(previous).set(saved.id, saved))
          }
        />
      ))}
    </div>
  );
}
