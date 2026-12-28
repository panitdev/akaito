import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogTitle,
} from "@charlotte-ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@charlotte-ui/dropdown-menu";
import { ArrowLeft, Ban, MonitorOff, Square, X } from "lucide-react";
import {
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Loading, Problem } from "../feedback";
import { language, text } from "../text";
import { useAction, useIssue, useRun, useWorkspace } from "./data";
import { deliveryLabel, IssueComment } from "./issue-comment";
import {
  type approvalState,
  issueNumber,
  issueState,
  relativeTime,
  roleLabel,
  runState,
  statusLabel,
  type Status,
} from "./labels";
import type {
  Activity,
  Actor,
  Department,
  Issue,
  IssueDetail,
  IssueStatus,
  Message,
  Run,
} from "./model";
import { threadLimit } from "./queries";
import { href } from "./routes";
import { RunProgress } from "./run";
import { ActorMark, MentionText, MenuButton, StatusGlyph } from "./shared";
import "./issue.css";

const ko = language === "ko";
const t = (en: string, kr: string) => (ko ? kr : en);
const statuses: IssueStatus[] = [
  "open",
  "in_progress",
  "in_review",
  "done",
  "canceled",
];
type Steering = {
  runId: string;
  canSteer: boolean | null;
  approval: ReturnType<typeof approvalState>;
};

function Fresh({
  worker,
  disabled,
  start,
  error,
  clearError,
}: {
  worker: Actor;
  disabled: boolean;
  start: (workerId: string) => Promise<boolean>;
  error: string | null;
  clearError: () => void;
}) {
  const [open, setOpen] = useState(false);
  // The menu item unmounts on selection. Restore to the worker chip
  // when the controlled dialog (or its phone drawer) leaves the DOM.
  const [title, setTitle] = useState<HTMLHeadingElement | null>(null);
  const restore = useRef(false);
  useLayoutEffect(() => {
    if (open) restore.current = true;
    else if (!title && restore.current) {
      restore.current = false;
      trigger.current?.focus({ preventScroll: true });
    }
  }, [open, title]);
  const confirming = useRef(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const label = t("Start fresh", "새로 시작");
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button ref={trigger} className="chip" variant="outline">
            <ActorMark actor={worker} small />
            <bdi className="cut">{worker.name}</bdi>
            <span className="sr-only">{roleLabel(worker.kind)}</span>
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          className="product"
          onCloseAutoFocus={(e) => {
            if (confirming.current) {
              confirming.current = false;
              e.preventDefault();
              setOpen(true);
            }
          }}
        >
          <DropdownMenuItem
            disabled={disabled}
            onSelect={() => {
              clearError();
              confirming.current = true;
            }}
          >
            {label}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <DialogContent className="product" showCloseButton={false}>
        <DialogTitle ref={setTitle}>
          {t("Start fresh?", "새로 시작할까요?")}
        </DialogTitle>
        <DialogDescription>
          {ko ? (
            <>
              <bdi>{worker.name}</bdi>님의 배정을 종료하고 새 작업자를
              배정합니다. 기존 작업 트리는 유지합니다.
            </>
          ) : (
            <>
              This retires <bdi>{worker.name}</bdi> and assigns a new worker.
              The existing worktree stays in place.
            </>
          )}
        </DialogDescription>
        {error && <Problem>{error}</Problem>}
        <DialogFooter>
          <DialogClose asChild>
            <Button autoFocus variant="outline">
              {t("Cancel", "취소")}
            </Button>
          </DialogClose>
          <Button
            disabled={disabled}
            onClick={async () => {
              if (await start(worker.id)) setOpen(false);
            }}
          >
            {label}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function Entry({
  actor,
  initiated,
  department,
  time,
  delivery,
  confirmed,
  children,
}: {
  actor: Actor;
  initiated: Actor;
  department: string;
  time?: number;
  delivery?: string | null;
  confirmed?: boolean;
  children: ReactNode;
}) {
  return (
    <div className="issue-entry">
      <ActorMark actor={actor} />
      <div>
        <div className="issue-who">
          <b>
            <bdi>{actor.name}</bdi>
          </b>{" "}
          <span className="mut sm">
            <span className="sr-only">{roleLabel(actor.kind, department)}</span>
            {actor.id !== initiated.id && (
              <>
                {" "}
                {t("for ", "요청자 ")}
                <bdi>{initiated.name}</bdi>
              </>
            )}
            {time !== undefined && <> {relativeTime(time)}</>}
            {delivery && (
              <>
                {" "}
                <span className={confirmed ? "sr-only" : undefined}>
                  {delivery}
                </span>
              </>
            )}
          </span>
        </div>
        {children}
      </div>
    </div>
  );
}

function Attempt({
  run,
  issueId,
  onSteering,
  result,
  department,
}: {
  run: Run;
  issueId: string;
  onSteering?: (state: Steering) => void;
  result?: Message;
  department: string;
}) {
  // The query belongs to this keyed attempt. Continuing never replaces a
  // previous attempt's progress, including history warnings and open tools.
  const [loaded, setLoaded] = useState(!!onSteering);
  const progress = useRun(loaded ? run : null);
  const canSteer = progress.error ? null : progress.canSteer;
  const report = useCallback(
    (approval: Steering["approval"]) => {
      onSteering?.({ runId: run.id, canSteer, approval });
    },
    [onSteering, run.id, canSteer],
  );
  return (
    <Entry
      actor={run.actor}
      initiated={run.initiated_by}
      department={department}
      time={run.ended_at ?? undefined}
    >
      <RunProgress
        run={run}
        issueId={issueId}
        progress={progress}
        primary={!!onSteering}
        onApprovalChange={report}
        onOpenChange={(open) => {
          if (open) {
            setLoaded(true);
            if (run.ended_at !== null && loaded) progress.refresh();
          }
        }}
      />
      {result?.body && (
        <p className="issue-body" dir="auto">
          <MentionText {...result} />
        </p>
      )}
    </Entry>
  );
}

function change(
  activity: Activity,
  previous: Activity | undefined,
  next: Activity | undefined,
  runs: Map<string, Run>,
  names: Map<string, Actor>,
) {
  const { actor, initiated_by, action, after, before, created_at } = activity;
  const related = (row: Activity | undefined) =>
    row?.actor.id === actor.id &&
    row.run_id === activity.run_id &&
    row.created_at === created_at;
  let status: Status | undefined;
  let sentence: ReactNode;
  const who = (
    <b>
      <bdi>{actor.name}</bdi>
    </b>
  );
  switch (action) {
    case "worker_assigned": {
      if (next?.action === "run_queued" && related(next)) return null;
      const worker = names.get(after ?? "");
      const name = worker ? <bdi>{worker.name}</bdi> : t("a worker", "작업자");
      sentence = ko ? (
        <>
          {who}님이 {name}님을 배정했습니다
        </>
      ) : (
        <>
          {who} assigned {name}
        </>
      );
      break;
    }
    case "worker_retired": {
      const worker = names.get(before ?? "");
      const name = worker ? (
        <b>
          <bdi>{worker.name}</bdi>
        </b>
      ) : (
        t("the previous worker", "이전 작업자")
      );
      sentence = ko ? (
        <>
          {who}님이 {name}의 배정을 종료했습니다
        </>
      ) : (
        <>
          {who} retired {name}
        </>
      );
      break;
    }
    case "run_queued": {
      const run = runs.get(after ?? "");
      const assigned =
        previous?.action === "worker_assigned" && related(previous);
      const worker =
        run?.actor ?? (assigned && names.get(previous.after ?? ""));
      const name = worker ? (
        <b>
          <bdi>{worker.name}</bdi>
        </b>
      ) : (
        t("a worker", "작업자")
      );
      status =
        run?.status === "running"
          ? "running"
          : run?.started_at != null
            ? "starting"
            : "queued";
      if (assigned)
        sentence = ko ? (
          <>
            {who}님이 작업을{" "}
            {status === "queued" ? "대기열에 추가하고" : "시작하고"} {name}님을
            배정했습니다
          </>
        ) : (
          <>
            {who} {status === "queued" ? "queued" : "started"} this and assigned{" "}
            {name}
          </>
        );
      else
        sentence = ko ? (
          <>
            {who}님이 {name}님에게 작업을 요청했습니다
          </>
        ) : (
          <>
            {who} requested a run by {name}
          </>
        );
      break;
    }
    case "status_changed": {
      // Starting an attempt also changes the status in the same transaction.
      if (
        after === "in_progress" &&
        previous?.action === "run_queued" &&
        related(previous)
      )
        return null;
      status = statuses.find((s) => s === after);
      if (!status) return null;
      sentence = ko ? (
        <>
          {who}님이 상태를 ‘{statusLabel(status)}’
          {status === "done" ? "로" : "으로"} 변경했습니다
        </>
      ) : (
        <>
          {who} changed status to {statusLabel(status)}
        </>
      );
      break;
    }
    case "run_stopping": {
      const worker = runs.get(after ?? "")?.actor;
      const name = worker && <bdi>{worker.name}</bdi>;
      status = "canceling";
      sentence = ko ? (
        <>
          {who}님이 {name && <>{name}님의 작업 </>}중지를 요청했습니다
        </>
      ) : (
        <>
          {who} requested a stop{name && <> for {name}</>}
        </>
      );
      break;
    }
    case "machine_revoked":
      sentence = (
        <>
          {who}
          {t(" revoked machine access", "님이 머신 연결을 해제했습니다")}
        </>
      );
      break;
    default:
      return null;
  }
  return (
    <div className="issue-change mut sm" key={activity.id}>
      {status ? (
        <StatusGlyph decorative status={status} />
      ) : (
        <ActorMark actor={actor} small />
      )}
      <span className="break-keep text-balance">
        <span className="capitalize sr-only">{roleLabel(actor.kind)} · </span>{" "}
        {sentence}
        {initiated_by.id !== actor.id && (
          <>
            {" "}
            · {t("for ", "요청자 ")}
            <bdi>{initiated_by.name}</bdi>
          </>
        )}
        {" · "}
        {relativeTime(created_at)}
      </span>
    </div>
  );
}

function Timeline({
  detail,
  issue,
  canSteer,
  onSteering,
}: {
  detail: IssueDetail;
  issue: Issue;
  canSteer: boolean | null;
  onSteering: (state: Steering) => void;
}) {
  const { body, thread } = detail;
  const { opened_by, worker, initiated_by, department_name, latest_run } =
    issue;
  const runs = new Map(thread.attempts.items.map((run) => [run.id, run]));
  if (latest_run) runs.set(latest_run.id, latest_run);
  const names = new Map(
    thread.attempts.items.map(({ actor }) => [actor.id, actor]),
  );
  if (worker) names.set(worker.id, worker);
  for (const { actor } of thread.activity.items)
    if (actor.kind === "worker") names.set(actor.id, actor);
  const results = new Map<string, Message>();
  const messages = new Map<string, Message>();
  for (const message of thread.messages.items) {
    if (message.actor.kind === "worker")
      names.set(message.actor.id, message.actor);
    messages.set(message.id, message);
    if (message.kind === "result" && message.run_id) {
      const run = runs.get(message.run_id);
      if (!run || run.actor.id === message.actor.id)
        results.set(message.run_id, message);
    }
  }

  function comment(message: Message) {
    const delivered = deliveryLabel(message, latest_run, canSteer);
    return (
      <Entry
        key={message.id}
        actor={message.actor}
        initiated={message.initiated_by}
        department={department_name}
        time={message.created_at}
        delivery={delivered}
        confirmed={
          message.delivery === "delivered" || message.delivery === "included"
        }
      >
        <p id={"comment-" + message.id} className="issue-body" dir="auto">
          <MentionText {...message} />
        </p>
      </Entry>
    );
  }
  function attempt(run: Run) {
    return (
      <Attempt
        key={run.id}
        issueId={issue.id}
        department={department_name}
        run={run}
        result={results.get(run.id)}
        onSteering={latest_run?.id === run.id ? onSteering : undefined}
      />
    );
  }

  // Activity gives insertion order even when two operations share a timestamp.
  // The text and progress themselves live in independently paged streams.
  const rows = thread.activity.items.map((event, index, all) => {
    if (event.action === "message_posted" && event.after) {
      const message = messages.get(event.after);
      messages.delete(event.after);
      return message ? comment(message) : null;
    }
    if (event.action === "run_finished" && event.run_id) {
      const run = runs.get(event.run_id);
      const result = results.get(event.run_id);
      runs.delete(event.run_id);
      if (result) messages.delete(result.id);
      return run ? attempt(run) : result ? comment(result) : null;
    }
    return change(event, all[index - 1], all[index + 1], runs, names);
  });

  // Before the activity window, each finished run's result anchors it in
  // the message stream. Missing results precede the loaded messages. Walk
  // both streams in insertion order even if the server clock went backwards.
  const earlier: ReactNode[] = [];
  const remaining = Array.from(messages.values());
  let cursor = 0;
  for (const run of runs.values()) {
    if (run.ended_at === null) continue;
    const result = results.get(run.id);
    const index = result ? remaining.indexOf(result, cursor) : -1;
    if (index >= 0) {
      earlier.push(...remaining.slice(cursor, index).map(comment));
      cursor = index + 1;
    }
    earlier.push(attempt(run));
  }
  earlier.push(...remaining.slice(cursor).map(comment));

  return (
    <div className="issue-log">
      <Entry
        actor={opened_by}
        initiated={initiated_by}
        department={department_name}
        time={issue.created_at}
      >
        <p className="issue-body" dir="auto">
          {body}
        </p>
      </Entry>
      {[
        ...earlier,
        ...rows,
        latest_run && latest_run.ended_at === null && attempt(latest_run),
      ]}
    </div>
  );
}

type Props = {
  closing: boolean;
  issueId: string;
  departmentId: string;
  department: Department | undefined;
  onMenu: () => void;
};

export function IssuePane({
  closing,
  issueId,
  departmentId,
  department,
  onMenu,
}: Props) {
  const index = useWorkspace();
  const { workspace, machines } = index;
  const detail = useIssue(departmentId, issueId);
  const { data, error, loading, refresh, older, loadingOlder } = detail;
  const machine = machines.find(
    (m) => m.id === data?.repository.daemon_id,
  )?.status;
  const revoked = machine === "revoked";
  const action = useAction(issueId);
  const [stopping, setStopping] = useState<string | null>(null);
  // A replay can return an old start receipt. Wait only for a fresh read,
  // since a newer attempt may have finished before we receive that receipt.
  const [starting, setStarting] = useState<Issue | null>(null);
  const snapshot = useRef<Issue | null>(null);
  const posted = useRef<string | null>(null);
  const summary =
    data?.issue ??
    (loading
      ? index.issues.find(
          (item) => item.id === issueId && item.department_id === departmentId,
        )
      : undefined);
  const latest = summary?.latest_run ?? null;
  const run =
    latest &&
    latest.id === stopping &&
    latest.ended_at === null &&
    latest.status !== "unknown"
      ? { ...latest, status: "canceling" as const }
      : latest;
  const [steering, setSteering] = useState<Steering | null>(null);
  const [previous, setPrevious] = useState(issueId);
  if (previous !== issueId) {
    setPrevious(issueId);
    setStarting(null);
    setStopping(null);
    setSteering(null);
  }
  useLayoutEffect(() => {
    posted.current = null;
  }, [issueId]);
  const current = steering?.runId === run?.id ? steering : null;
  const canSteer = current?.canSteer ?? null;
  const issue = summary && { ...summary, latest_run: run };
  const workerState =
    issue && run?.status === "waiting_approval"
      ? (current?.approval ?? issueState(issue, index))
      : run && runState(run.status);
  const locked = run && run.ended_at === null;
  const awaiting = starting === data?.issue;
  const disabled = !data || action.busy || awaiting || revoked;

  useLayoutEffect(() => {
    snapshot.current = data?.issue ?? null;
    if (!posted.current) return;
    const node = document.getElementById("comment-" + posted.current);
    if (node) {
      node.scrollIntoView({ block: "nearest" });
      posted.current = null;
    }
  }, [data]);

  async function start(workerId?: string) {
    const receipt = await action.submit(
      workerId
        ? {
            action: "start_fresh",
            issue_id: issueId,
            expected_worker_id: workerId,
          }
        : { action: "start_issue", issue_id: issueId },
    );
    if (receipt) setStarting(snapshot.current);
    return !!receipt;
  }
  async function stop(target: string) {
    if (await action.submit({ action: "stop_run", target_run_id: target }))
      setStopping(target);
  }

  return (
    <section
      className="pane detail"
      inert={closing}
      aria-label={
        issue
          ? t("Issue ", "이슈 ") +
            issueNumber(issue) +
            " · " +
            issue.department_name
          : t("Issue", "이슈")
      }
    >
      <header className="bar issue-bar">
        <Button variant="ghost" size="icon" className="issue-close" asChild>
          <a
            href={href(workspace.id, { kind: "home", departmentId })}
            aria-label={t("Close issue", "이슈 닫기")}
          >
            <ArrowLeft className="only-small" aria-hidden />
            <X className="only-wide" aria-hidden />
          </a>
        </Button>
        <MenuButton onMenu={onMenu} />
        {issue && (
          <>
            <bdi className="num mut cut" title={issueNumber(issue)}>
              {issueNumber(issue)}
            </bdi>
            <span className="grow" />
            {locked && run ? (
              run.status !== "unknown" && (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!data || action.busy || run.status === "canceling"}
                  onClick={() => void stop(run.id)}
                >
                  <Square aria-hidden />
                  {run.status === "canceling"
                    ? statusLabel("canceling")
                    : t("Stop", "중지")}
                </Button>
              )
            ) : (
              <Button
                variant="outline"
                size="sm"
                disabled={disabled}
                onClick={() => void start()}
              >
                {awaiting
                  ? statusLabel("starting")
                  : issue.worker
                    ? t("Continue", "계속")
                    : t("Start", "시작")}
              </Button>
            )}
          </>
        )}
      </header>
      {action.error && (
        <div className="issue-alert">
          <Problem>{action.error}</Problem>
        </div>
      )}
      <div className="scroll" key={issueId}>
        <article className="col">
          {issue && <h2 dir="auto">{issue.title}</h2>}
          {loading && (
            <Loading>{t("Loading issue…", "이슈 불러오는 중…")}</Loading>
          )}
          {error && (
            <div className="row issue-feedback">
              <Problem>{error}</Problem>
              <Button size="sm" variant="outline" onClick={refresh}>
                {text.retry}
              </Button>
            </div>
          )}
          {issue && data && (
            <>
              <div className="issue-facts mut sm">
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button className="chip" variant="outline" size="sm">
                      <StatusGlyph
                        decorative
                        status={
                          issue.status === "in_progress" &&
                          run?.status === "running"
                            ? "running"
                            : issue.status
                        }
                      />
                      {statusLabel(issue.status)}
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent
                    className="product"
                    align="start"
                    aria-label={t("Issue status", "이슈 상태")}
                  >
                    <DropdownMenuRadioGroup value={issue.status}>
                      {statuses.map((status) => (
                        <DropdownMenuRadioItem
                          value={status}
                          key={status}
                          disabled={action.busy}
                          onSelect={() => {
                            if (status !== issue.status)
                              void action.submit(
                                // Name the reviewed run so a newer result is refused.
                                status === "done" &&
                                  issue.status === "in_review"
                                  ? {
                                      action: "mark_done",
                                      issue_id: issue.id,
                                      reviewed_run_id:
                                        issue.latest_run?.id ?? null,
                                    }
                                  : {
                                      action: "set_status",
                                      issue_id: issue.id,
                                      status,
                                    },
                              );
                          }}
                        >
                          <StatusGlyph status={status} decorative />
                          {statusLabel(status)}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>

                {issue.worker && !locked ? (
                  <Fresh
                    key={issue.worker.id}
                    worker={issue.worker}
                    disabled={disabled}
                    start={start}
                    error={action.error}
                    clearError={action.clearError}
                  />
                ) : (
                  <span className="chip">
                    {issue.worker ? (
                      <>
                        <ActorMark actor={issue.worker} small />
                        <bdi>{issue.worker.name}</bdi>{" "}
                        <span className="sr-only">
                          {roleLabel(issue.worker.kind)}
                          {workerState && <> · {statusLabel(workerState)}</>}
                        </span>
                      </>
                    ) : (
                      t("No worker", "작업자 없음")
                    )}
                  </span>
                )}
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button className="chip" variant="outline">
                      <bdi className="cut">{data.repository.name}</bdi> ·{" "}
                      <bdi className="cut">{data.repository.daemon_name}</bdi>
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent className="product">
                    <DropdownMenuLabel>
                      {data.repository.name} · {data.repository.daemon_name}
                    </DropdownMenuLabel>
                    {data.branch && (
                      <DropdownMenuLabel>
                        <code>{data.branch}</code>
                      </DropdownMenuLabel>
                    )}
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              {(machine === "offline" || revoked) && (
                <div className="row mut sm issue-machine">
                  {revoked ? (
                    <Ban size={16} aria-hidden />
                  ) : (
                    <MonitorOff size={16} aria-hidden />
                  )}
                  {revoked
                    ? t(
                        "Machine access revoked. New runs are unavailable.",
                        "머신 연결이 해제되어 작업을 시작할 수 없습니다.",
                      )
                    : t(
                        "Machine offline. Updates will sync when it reconnects.",
                        "머신이 오프라인입니다. 다시 연결되면 동기화합니다.",
                      )}
                  <Button variant="outline" size="sm" asChild>
                    <a href={href(workspace.id, { kind: "machines" })}>
                      {t("Machines", "머신")}
                    </a>
                  </Button>
                </div>
              )}
              <div className="row issue-older">
                {(["messages", "attempts", "activity"] as const).map((key) => {
                  const page = data.thread[key];
                  if (!page.next_before) return null;
                  const name = {
                    messages: t("Older comments", "이전 댓글"),
                    attempts: t("Older runs", "이전 실행"),
                    activity: t("Older activity", "이전 활동"),
                  }[key];
                  return page.items.length >= threadLimit ? (
                    <span key={key} className="mut sm">
                      {name} · {t("Limit reached", "표시 한도 도달")}
                    </span>
                  ) : (
                    <Button
                      key={key}
                      size="sm"
                      variant="outline"
                      disabled={!!loadingOlder}
                      onClick={() => older(key)}
                    >
                      {name}
                    </Button>
                  );
                })}
              </div>
              <Timeline
                detail={data}
                issue={issue}
                canSteer={canSteer}
                onSteering={setSteering}
              />
            </>
          )}
        </article>
      </div>
      {issue && (
        <IssueComment
          ready={!!data}
          issue={issue}
          department={department}
          machine={machine}
          canSteer={canSteer}
          onPost={(id) => {
            posted.current = id;
          }}
        />
      )}
    </section>
  );
}
