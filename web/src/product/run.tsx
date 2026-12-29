import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "@charlotte-ui/dialog";
import {
  AgentMessage,
  AgentRun,
  AgentStep,
} from "@charlotte-ui/labs/agent-run";
import { useState, type ReactNode } from "react";
import { Loading, Problem } from "../feedback";
import { language, text } from "../text";
import { useRun } from "./data";
import { runState, statusLabel } from "./labels";
import type { Run, RunEvent } from "./model";
import { t } from "./view/parts";
import "./run.css";
const ko = language === "ko";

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
        continue;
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

function Steps({ run }: { run: Run }) {
  const progress = useRun(run);
  const live = run.status === "running";
  const rows = useTimeline(progress.events, live);
  return (
    <div className="run-progress" data-live={live || undefined}>
      {progress.loading && (
        <Loading>{t("Loading progress…", "진행 상황 불러오는 중…")}</Loading>
      )}
      {progress.error && (
        <>
          <Problem>{progress.error}</Problem>
          <Button variant="outline" onClick={progress.refresh}>
            {text.retry}
          </Button>
        </>
      )}
      {progress.truncated && (
        <p className="mut sm">
          {t(
            "Some earlier steps or approval records are omitted.",
            "이전 진행 상황이나 승인 기록 일부가 생략되었습니다.",
          )}
        </p>
      )}
      {rows.length ? (
        <AgentRun className="run-steps" nodeSize={26} revealOnMount={false}>
          {rows}
        </AgentRun>
      ) : (
        !progress.loading &&
        !progress.error && (
          <p>
            {t(
              "No progress recorded yet.",
              "아직 기록된 진행 상황이 없습니다.",
            )}
          </p>
        )
      )}
    </div>
  );
}

export function RunDetails({
  runs,
  opener,
  onClose,
}: {
  runs: Run[];
  opener: HTMLElement;
  onClose: () => void;
}) {
  return (
    <Dialog
      open
      onOpenChange={(value) => {
        if (!value) onClose();
      }}
    >
      <DialogContent
        className="product"
        showCloseButton={false}
        onCloseAutoFocus={(event) => {
          if (opener?.isConnected) {
            event.preventDefault();
            opener.focus({ preventScroll: true });
          }
        }}
      >
        <DialogTitle>{t("Run details", "실행 정보")}</DialogTitle>
        <DialogDescription>
          {t("Steps in the loaded runs.", "불러온 실행의 작업 단계입니다.")}
        </DialogDescription>
        {[...runs].reverse().map((run, i) => (
          <section key={run.id}>
            <h3>
              {run.actor.name} · {statusLabel(runState(run.status))}
            </h3>
            {i === 0 ? <Steps run={run} /> : <EarlierRun run={run} />}
          </section>
        ))}
        <DialogClose asChild>
          <Button variant="outline">{t("Close", "닫기")}</Button>
        </DialogClose>
      </DialogContent>
    </Dialog>
  );
}

function EarlierRun({ run }: { run: Run }) {
  const [open, setOpen] = useState(false);
  return open ? (
    <Steps run={run} />
  ) : (
    <Button variant="outline" onClick={() => setOpen(true)}>
      {t("Show steps", "단계 보기")}
    </Button>
  );
}
