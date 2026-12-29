import { useState, useSyncExternalStore } from "react";
import { adaptRoom } from "./adapt";
import {
  earlier,
  tooLong,
  useConversationRun,
  useReplies,
} from "./conversation";
import {
  useAction,
  useCalls,
  useDepartment,
  useDraft,
  useWorkspace,
} from "./data";
import { IssuePane } from "./issue";
import { recipients } from "./issue-composer";
import { statusLabel } from "./labels";
import { useWaiting } from "./lists";
import { useNewIssue } from "./lists-create";
import { href, type Route } from "./routes";
import { isLive } from "./timeline";
import { Room } from "./view/room";
import { t } from "./view/parts";
import type { RoomProps } from "./view/types";

const wide = matchMedia("(min-width: 1181px)");
function subscribe(change: () => void) {
  wide.addEventListener("change", change);
  return () => wide.removeEventListener("change", change);
}

type Props = {
  route: Extract<Route, { kind: "home" | "board" | "issue" }>;
  from?: Route;
};

export function DepartmentView({ route, from }: Props) {
  const index = useWorkspace();
  const { departmentId } = route;
  const workspaceId = index.workspace.id;
  const detail = useDepartment(departmentId);
  const calls = useCalls(departmentId);
  const { data } = detail;
  const department =
    data?.department ?? index.departments.find((d) => d.id === departmentId);
  const currentId = route.kind === "issue" ? route.issueId : undefined;
  const defaultPanel = useSyncExternalStore(subscribe, () => wide.matches);
  const [closed, setClosed] = useState(false);
  const board =
    route.kind === "board" ||
    (route.kind === "issue" && from?.kind === "board");
  const active = data?.thread.attempts.items.find(
    (r) => isLive(r) || r.status === "unknown",
  );
  const run = active ?? data?.thread.attempts.items.at(-1) ?? null;
  const progress = useConversationRun(
    run,
    null,
    department?.coordinator.id,
    data?.thread.attempts.items,
  );
  const { draft, onDraft, moveTo } = useDraft(departmentId);
  const send = useAction();
  const stop = useAction(active?.id);
  const wake = useAction(data?.pending_wakeup?.request_id);
  const make = useAction();
  const [stopping, setStopping] = useState<string>();
  const waiting = useWaiting(departmentId);
  const create = useNewIssue(department, route.kind);
  const requests = [...progress.current.approvals, ...index.approvals];
  const replies = useReplies(requests, departmentId);
  const room =
    data &&
    adaptRoom(index, data, {
      ...waiting.options,
      ...progress.options,
      calls: calls.data?.items,
      currentId,
    });
  const home = href(workspaceId, { kind: "home", departmentId });
  const coordinator = department?.coordinator;
  const machine = index.machines.find(
    (m) => m.id === department?.repository.daemon_id,
  );
  const revoked = machine?.status === "revoked";
  const canceling =
    active && (active.status === "canceling" || active.id === stopping);
  const blocked =
    !data ||
    canceling ||
    active?.status === "unknown" ||
    (revoked && !department?.coordinator_config && !active);
  const problem =
    tooLong(draft) ??
    send.error ??
    stop.error ??
    wake.error ??
    make.error ??
    undefined;
  const members = room?.members ?? [];
  const to =
    coordinator &&
    recipients(
      draft,
      coordinator.name,
      department?.name ?? coordinator.name,
      members.filter((m) => m.kind === "worker").map((m) => m.name),
    );
  const notices =
    room?.notices.map((n) => ({
      ...n,
      action: n.action && { ...n.action, busy: wake.busy },
    })) ?? [];
  for (const notice of notices) {
    if (
      department?.coordinator_config &&
      ["offline", "revoked"].includes(notice.id)
    )
      notice.text = revoked
        ? t(
            "Machine access revoked. Workers can’t start.",
            "머신 연결이 해제되어 작업자를 시작할 수 없습니다.",
          )
        : t(
            "Machine offline. Workers can start when it reconnects.",
            "머신이 오프라인입니다. 작업자는 다시 연결되면 시작할 수 있습니다.",
          );
    else if (notice.id === "revoked" && room)
      notice.link = { label: t("Settings", "설정"), href: room.settingsHref };
  }
  for (const item of room?.items ?? []) {
    if (item.type !== "message") continue;
    waiting.bind(item);
    replies.bind(
      item,
      (!item.source &&
        item.replies?.some((r) => r.id === "deny") === true &&
        (!!progress.problem || progress.current.loading)) ||
        make.busy,
    );
  }
  async function makeIssue(id: string) {
    const message = data?.thread.messages.items.find(
      (m) => m.id === id && m.actor.kind === "human",
    );
    if (!message || make.busy) return;
    const title = Array.from(message.body.trim().replace(/\s+/gu, " "))
      .slice(0, 240)
      .join("");
    const created = await make.submit({
      action: "create_issue",
      department_id: departmentId,
      origin_message_id: id,
      title,
      body: message.body,
    });
    if (!created?.issue_id) return;
    if (
      await make.submit({ action: "start_issue", issue_id: created.issue_id })
    )
      location.hash = href(workspaceId, {
        kind: "issue",
        departmentId,
        issueId: created.issue_id,
        view: "quick",
      });
  }
  const composer: RoomProps["composer"] = {
    draft,
    onDraft,
    to: coordinator ?? null,
    recipients: members,
    mentions: members,
    onTo(id) {
      const issue = room?.issues.find((i) => i.worker?.id === id);
      if (!issue || send.busy) return;
      moveTo(issue.id + "/log");
      location.hash = issue.href;
    },
    state: send.busy
      ? "sending"
      : blocked || tooLong(draft)
        ? "blocked"
        : "ready",
    note: coordinator
      ? t(
          "To " + to + (to === coordinator.name ? " · coordinator" : ""),
          to === coordinator.name
            ? to + " · 코디네이터에게 전달"
            : to + "에게 전달",
        )
      : undefined,
    problem,
    async onSend(body) {
      if (blocked || send.busy || tooLong(body)) return false;
      const input = {
        action: "chat",
        department_id: departmentId,
        body,
      } as const;
      const retry = send.isRetry(input);
      const saved = await send.submit(input);
      if (!saved?.message_id) return false;
      return {
        animate:
          !retry &&
          !data?.thread.messages.items.some((m) => m.id === saved.message_id),
        prompt: saved.delivery === "prompt",
      };
    },
    onStop:
      active && !blocked && !stop.busy
        ? async () => {
            if (
              await stop.submit({
                action: "stop_run",
                target_run_id: active.id,
              })
            )
              setStopping(active.id);
          }
        : undefined,
  };
  return (
    <>
      {waiting.lookups}
      <Room
        name={department?.name ?? t("Room", "대화방")}
        coordinator={coordinator ?? null}
        members={members}
        place={room?.place ?? ""}
        settingsHref={href(workspaceId, { kind: "settings", departmentId })}
        backHref={href(workspaceId, { kind: "open" })}
        panelOpen={board || (defaultPanel && !closed)}
        onPanel={(open) => {
          setClosed(!open);
          location.hash = open
            ? href(workspaceId, { kind: "board", departmentId })
            : home;
        }}
        issues={room?.issues ?? []}
        issuesPartial={room?.issuesPartial}
        items={room?.items ?? []}
        loading={detail.loading || index.loading}
        earlier={
          data
            ? [
                ...earlier(detail, data.thread, [
                  "messages",
                  "attempts",
                  "activity",
                ]),
                ...earlier(calls, { calls: calls.data }, ["calls"]),
                ...progress.pages,
                ...waiting.more,
              ]
            : undefined
        }
        notices={notices}
        onNotice={(id) => {
          if (id === data?.pending_wakeup?.request_id)
            void wake.submit({
              action: "cancel_wakeup",
              department_id: departmentId,
              request_id: id,
            });
        }}
        live={
          canceling
            ? statusLabel("canceling")
            : progress.status
              ? statusLabel(progress.status)
              : (room?.live ?? null)
        }
        composer={composer}
        problem={
          detail.error ??
          progress.problem ??
          progress.historyError ??
          (calls.error
            ? t(
                "Couldn’t load agent calls.",
                "에이전트 간 호출을 불러올 수 없습니다.",
              )
            : undefined)
        }
        onRetry={() => {
          detail.refresh();
          progress.current.refresh();
          if (calls.error) calls.refresh();
        }}
        // Where it belongs depends on whether the room has issues.
        onNew={data && !index.loading ? create.onNew : undefined}
        onReply={(itemId, id) => {
          const item = room?.items.find((i) => i.id === itemId);
          if (item?.type !== "message") return;
          if (id === "create_issue") void makeIssue(itemId);
          else if (id === "older") waiting.older(itemId);
          else void replies.reply(item, id, item.source?.href);
        }}
      >
        {route.kind === "issue" && <IssuePane route={route} from={from} />}
      </Room>
      {create.dialog}
    </>
  );
}
