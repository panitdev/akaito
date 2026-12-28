import { Button } from "@charlotte-ui/button";
import {
  AgentChatComposer,
  AgentChatLog,
  AgentNotice,
  AgentUserMessage,
  useSendMotion,
} from "@charlotte-ui/labs/agent-chat";
import { Monitor, Info, SlidersHorizontal } from "lucide-react";
import {
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { Loading, Problem } from "../feedback";
import { language, text } from "../text";
import { useAction, useDepartment, useWorkspace } from "./data";
import { isLive, useTranscript } from "./home-turn";
import { departmentHue, roleLabel, runtimeLabel } from "./labels";
import type { Department, Run, Thread } from "./model";
import { threadLimit } from "./queries";
import { href, type Route } from "./routes";
import { usePane } from "./motion";
import { ActorMark, MenuButton } from "./shared";
import "./home.css";

const ko = language === "ko";
type Props = {
  route: Extract<Route, { kind: "home" | "board" | "issue" }>;
  ownerName: string;
  onMenu: () => void;
  children: (
    department: Department | undefined,
    covered: boolean,
    shown?: string,
  ) => ReactNode;
};

export function DepartmentView({ route, ownerName, onMenu, children }: Props) {
  const { workspace, issues, partial } = useWorkspace();
  const { departmentId } = route;
  const { root, shown, covered } = usePane(
    route.kind === "issue" ? route.issueId : undefined,
  );
  const detail = useDepartment(departmentId);
  const department = detail.data?.department;
  const active = detail.data?.thread.attempts.items.find(
    (run) => isLive(run) || run.status === "unknown",
  );
  const name = department?.coordinator.name;
  const heading = ko ? "부서 채팅" : "Department chat";
  const chat = name
    ? ko
      ? name + "님과의 채팅"
      : "Chat with " + name
    : heading;
  // Attempts can outlive a change of settings. The API exposes the current
  // department destination only.
  const defaults = active ? (ko ? "기본 설정 · " : "Default · ") : "";
  const subtitle =
    department &&
    (department.name_overridden ? department.name + " " : "") +
      (department.coordinator_config
        ? (ko ? "서버 · " : "Server · ") + department.coordinator_config.model
        : ko
          ? defaults +
            department.repository.daemon_name +
            "의 " +
            runtimeLabel(department.runtime)
          : defaults +
            runtimeLabel(department.runtime) +
            " on " +
            department.repository.daemon_name);
  return (
    <main
      ref={root}
      className={
        route.kind === "issue"
          ? "split"
          : route.kind === "board"
            ? "dept list-on"
            : "dept"
      }
    >
      <section className="pane home" aria-label={chat}>
        <header className="bar">
          <MenuButton onMenu={onMenu} />
          {department && <ActorMark actor={department.coordinator} />}
          <div className="row grow">
            <h1 className="cut" title={name}>
              {name ?? heading}
              <span className="sr-only"> {roleLabel("coordinator")}</span>
            </h1>
            {subtitle && (
              <p
                className="mut sm cut"
                data-server={department?.coordinator_config ? true : undefined}
                title={subtitle}
              >
                {subtitle}
              </p>
            )}
          </div>
          <Button variant="outline" size="sm" className="only-small" asChild>
            <a href={href(workspace.id, { kind: "board", departmentId })}>
              {ko ? "이슈" : "Issues"}{" "}
              <span aria-hidden>
                {issues.filter((i) => i.department_id === departmentId).length}
                {partial.issues && "+"}
              </span>
            </a>
          </Button>
          <Button variant="ghost" size="icon" asChild>
            <a
              href={href(workspace.id, { kind: "settings", departmentId })}
              aria-label={ko ? "부서 설정" : "Department settings"}
            >
              <SlidersHorizontal aria-hidden />
            </a>
          </Button>
        </header>
        {detail.loading && (
          <div className="col">
            <Loading>{ko ? "채팅 불러오는 중…" : "Loading chat…"}</Loading>
          </div>
        )}
        {detail.error && (
          <div className="row home-alert sm">
            <Problem>{detail.error}</Problem>
            <Button variant="outline" size="sm" onClick={detail.refresh}>
              {text.retry}
            </Button>
          </div>
        )}
        {detail.data && (
          <Chat
            detail={detail}
            active={active}
            ownerName={ownerName}
            issueId={route.kind === "issue" ? route.issueId : undefined}
          />
        )}
      </section>
      {children(department, covered, shown)}
    </main>
  );
}

type Outgoing = {
  id: string;
  body: string;
  before: Thread;
};

function Chat({
  detail,
  active,
  ownerName,
  issueId,
}: {
  detail: ReturnType<typeof useDepartment>;
  active?: Run;
  ownerName: string;
  issueId?: string;
}) {
  const {
    department,
    thread,
    pending_wakeup: pending,
    last_wakeup: last,
  } = detail.data!;
  const index = useWorkspace();
  const log = useRef<HTMLDivElement>(null);
  const composer = useRef<HTMLTextAreaElement>(null);
  const { capture, landing } = useSendMotion(log, composer);
  const send = useAction();
  const stop = useAction();
  const cancelWake = useAction();
  const [draft, setDraft] = useState("");
  const [outgoing, setOutgoing] = useState<Outgoing | null>(null);
  const [freshRun, setFreshRun] = useState<string | null>(null);
  const [stopTarget, setStopTarget] = useState<string | null>(null);
  const latest = useRef(thread);
  useLayoutEffect(() => {
    latest.current = thread;
  }, [thread]);
  const name = department.coordinator.name;
  const machine = index.machines.find(
    (m) => m.id === department.repository.daemon_id,
  );
  const revoked = machine?.status === "revoked";
  const canceling =
    active &&
    isLive(active) &&
    (active.status === "canceling" ||
      (active.id === stopTarget && !stop.error));
  const blocked =
    !!canceling ||
    active?.status === "unknown" ||
    (revoked && !department.coordinator_config && !active);
  const tooLong =
    draft.length > 32_768 ||
    (draft.length > 16_384 && Array.from(draft).length > 16_384);
  const earlier = (["messages", "attempts"] as const).filter(
    (stream) => thread[stream].next_before,
  );
  // A prepended page keeps the same tail object. A fresh head replaces
  // it and may have already paged the receipt out of the retained window.
  if (outgoing && !landing) {
    const previousTail = outgoing.before.messages.items.at(-1);
    const messages = thread.messages;
    if (
      messages.items.some((m) => m.id === outgoing.id) ||
      (messages.next_before && messages.items.at(-1) !== previousTail)
    )
      setOutgoing(null);
  }
  const shown = landing && outgoing ? outgoing.before : thread;
  const rows = useTranscript(
    department,
    shown,
    index,
    issueId,
    freshRun,
    last?.outcome === "fired" ? last.run_id : null,
  );
  const wakeName = index.machines.find(
    (m) => m.id === pending?.daemon_id,
  )?.name;
  const ended =
    !pending &&
    last?.ended_at != null &&
    last.ended_at >= (thread.messages.items.at(-1)?.created_at ?? 0) &&
    !outgoing &&
    (last.outcome === "expired" || last.outcome === "revoked");

  async function submit(body: string) {
    // Charlotte clears a controlled value on submit. Keep the actual draft
    // until the owner API confirms this action, including across navigation.
    setDraft(body);
    if (blocked || send.busy || tooLong) return false;
    // Retry keys survive navigation. A receipt may refer to an older page,
    // so check for a retry before a successful submit clears the key.
    const retry = send.isChatRetry(department.id, body);
    const saved = await send.submit({
      action: "chat",
      department_id: department.id,
      body,
    });
    if (!saved?.message_id) return false;
    const before = latest.current;
    const echo =
      !retry && !before.messages.items.some((m) => m.id === saved.message_id);
    if (composer.current?.value === body) {
      if (
        echo &&
        composer.current.checkVisibility({ visibilityProperty: true })
      )
        capture(body, saved.delivery === "prompt");
      setDraft("");
    }
    if (echo) {
      if (saved.delivery === "prompt") setFreshRun(saved.run_id);
      setOutgoing({ id: saved.message_id, body, before });
    }
    return true;
  }

  async function interrupt() {
    if (!active || blocked || stop.busy) return;
    setStopTarget(active.id);
    await stop.submit({ action: "stop_run", target_run_id: active.id });
  }

  return (
    <>
      {!!earlier.length && (
        <div className="row home-older">
          {earlier.map((stream) =>
            thread[stream].items.length >= threadLimit ? (
              <span key={stream} className="mut sm">
                {stream === "messages"
                  ? ko
                    ? "최근 메시지 300개만 표시합니다."
                    : "Showing the latest 300 messages."
                  : ko
                    ? "최근 실행 300개만 표시합니다."
                    : "Showing the latest 300 runs."}
              </span>
            ) : (
              <Button
                key={stream}
                variant="outline"
                size="sm"
                disabled={!!detail.loadingOlder}
                onClick={() => detail.older(stream)}
              >
                {stream === "messages"
                  ? ko
                    ? "이전 메시지"
                    : "Earlier messages"
                  : ko
                    ? "이전 실행"
                    : "Earlier runs"}
              </Button>
            ),
          )}
        </div>
      )}
      <AgentChatLog
        ref={log}
        aria-label={ko ? "채팅 기록" : "Chat history"}
        className="scroll"
        labels={{
          jumpToLatest: ko ? "최신 메시지로 이동" : "Jump to latest",
          unread: ko ? "새 답변" : "New replies",
        }}
        style={{ "--h": departmentHue(department.id) } as CSSProperties}
      >
        {!rows.length && !outgoing && (
          <AgentNotice className="home-empty">
            {ko ? "첫 메시지를 보내세요." : "Send your first message."}
          </AgentNotice>
        )}
        {rows}
        {outgoing && (
          <div className="home-user">
            <AgentUserMessage text={outgoing.body} />
            <div className="mut sm" role="status">
              <bdi>{ownerName}</bdi> · {roleLabel("human")} ·{" "}
              {ko ? "저장됨" : "Saved"}
            </div>
          </div>
        )}
      </AgentChatLog>
      <div className="compose home-compose">
        {pending ? (
          <div className="row mut sm wake" role="status">
            <Monitor size={16} aria-hidden />
            <span className="cut">
              {ko
                ? (wakeName ? wakeName + " " : "") +
                  "머신이 연결되면 이어서 진행합니다"
                : "Will resume when " +
                  (wakeName ?? "the machine") +
                  " reconnects"}
            </span>
            <Button
              variant="outline"
              size="sm"
              type="button"
              disabled={cancelWake.busy}
              onClick={() =>
                cancelWake.submit({
                  action: "cancel_wakeup",
                  department_id: department.id,
                  request_id: pending.request_id,
                })
              }
            >
              {ko ? "취소" : "Cancel"}
            </Button>
          </div>
        ) : ended ? (
          <p role="status" className="mut sm">
            {last.outcome === "expired"
              ? ko
                ? "머신 연결 대기 시간이 만료되었습니다."
                : "Wake-up expired before the machine reconnected."
              : ko
                ? "머신 연결이 해제되어 대기를 종료했습니다."
                : "Wake-up canceled because machine access was revoked."}
          </p>
        ) : department.coordinator_config ? (
          machine &&
          machine.status !== "online" && (
            <p className="mut sm">
              {revoked
                ? ko
                  ? "머신 연결이 해제되어 작업자를 시작할 수 없습니다."
                  : "Machine access revoked. Workers can’t start."
                : ko
                  ? "머신이 오프라인입니다. 작업자는 다시 연결되면 시작할 수 있습니다."
                  : "Machine offline. Workers can start when it reconnects."}
            </p>
          )
        ) : (
          !active &&
          machine &&
          machine.status !== "online" && (
            <div className="row mut sm">
              <Info size={16} aria-hidden />
              <span>
                <bdi>{machine.name}</bdi>
                {revoked
                  ? ko
                    ? " 머신의 연결 권한이 취소되었습니다."
                    : " has been revoked."
                  : ko
                    ? " 머신이 오프라인입니다."
                    : " is offline."}
              </span>
              <Button variant="outline" size="sm" asChild>
                <a
                  href={href(
                    index.workspace.id,
                    revoked
                      ? { kind: "settings", departmentId: department.id }
                      : { kind: "machines" },
                  )}
                >
                  {revoked
                    ? ko
                      ? "설정"
                      : "Settings"
                    : ko
                      ? "머신"
                      : "Machines"}
                </a>
              </Button>
            </div>
          )
        )}
        {pending && cancelWake.error && <Problem>{cancelWake.error}</Problem>}
        {canceling && active.status !== "canceling" && (
          <p role="status" className="mut sm">
            {ko ? "중지 중" : "Stopping"}
          </p>
        )}
        {stop.error && active?.id === stopTarget && (
          <Problem>{stop.error}</Problem>
        )}
        {send.busy && !index.paused && (
          <p role="status" className="mut sm">
            {ko ? "보내는 중…" : "Sending…"}
          </p>
        )}
        {send.error && <Problem>{send.error}</Problem>}
        {tooLong && (
          <Problem>
            {ko
              ? "메시지를 16,384자 이내로 줄여 주세요."
              : "Shorten your message to 16,384 characters."}
          </Problem>
        )}
        <AgentChatComposer
          ref={composer}
          value={draft}
          onValueChange={setDraft}
          sending={blocked || send.busy || tooLong}
          onSend={submit}
          onStop={active && !blocked && !stop.busy ? interrupt : undefined}
          labels={{
            placeholder: ko ? name + "님에게 메시지 보내기" : "Message " + name,
            send: ko ? "보내기" : "Send",
            stop: ko ? name + " 중지" : "Stop " + name,
          }}
        />
      </div>
    </>
  );
}
