import { Button } from "@charlotte-ui/button";
import { AgentChatComposer } from "@charlotte-ui/labs/agent-chat";
import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { Problem } from "../feedback";
import { language } from "../text";
import { useAction } from "./data";
import { endedDelivery, roleLabel } from "./labels";
import type {
  Actor,
  Department,
  Issue,
  MachineStatus,
  Message,
  Run,
} from "./model";
import { ActorMark } from "./shared";

const ko = language === "ko";
const t = (en: string, kr: string) => (ko ? kr : en);

export function deliveryLabel(
  message: Message,
  current: Run | null,
  canSteer: boolean | null,
) {
  if (message.actor.kind !== "human") return null;
  if (message.delivery === "none") return t("Comment only", "댓글로만 저장됨");
  if (message.delivery === "included" || message.delivery === "missed")
    return endedDelivery(message.delivery);
  if (message.delivery === "delivered") return t("Delivered", "전달됨");
  if (
    !current ||
    current.id !== message.delivery_run_id ||
    current.ended_at !== null ||
    current.status === "unknown" ||
    current.status === "canceling"
  ) {
    return t("Delivery unconfirmed", "전달 여부 미확인");
  }
  switch (message.delivery) {
    case "steer":
      return t("Sending now · unconfirmed", "지금 전달 중 · 미확인");
    case "prompt":
      return t("Prompt · unconfirmed", "요청 · 전달 미확인");
    case "queued":
      return canSteer === false
        ? t("Queued for the next turn", "다음 턴에 전달 대기 중")
        : t("Queued for delivery", "전달 대기 중");
  }
}

function hint(
  issue: Issue,
  machine: MachineStatus | undefined,
  canSteer: boolean | null,
  threadOnly: boolean,
) {
  const run = issue.latest_run;
  if (machine === "revoked")
    return t(
      "Machine access was revoked. Post without a mention.",
      "머신 연결이 해제되었습니다. 멘션 없이 댓글을 남겨 주세요.",
    );
  if (threadOnly)
    return t(
      "This comment won’t start work or be delivered now. Later runs may see it in the history.",
      "이 댓글은 작업을 시작하거나 바로 전달되지 않습니다. 이후 실행에서 기록을 볼 수 있습니다.",
    );
  if (!run || run.ended_at !== null)
    return issue.worker
      ? t(
          "Mention the worker, coordinator or department to continue.",
          "작업자, 코디네이터 또는 부서를 멘션하면 작업을 계속합니다.",
        )
      : t(
          "Mention the department or coordinator to start work.",
          "부서나 코디네이터를 멘션하면 작업을 시작합니다.",
        );
  if (machine === "offline")
    return t(
      "Comments queue until the machine reconnects.",
      "머신이 다시 연결될 때까지 댓글은 대기합니다.",
    );
  if (run.status === "waiting_approval")
    return t(
      "Comments queue until work resumes.",
      "작업이 재개될 때까지 댓글은 대기합니다.",
    );
  const name = <bdi>{run.actor.name}</bdi>;
  if (run.status === "queued" || run.status === "starting")
    return ko ? (
      <>{name} 작업 시작까지 댓글은 대기합니다.</>
    ) : (
      <>Comments queue until {name} starts.</>
    );
  if (canSteer === true)
    return (
      <>
        {name}
        {t(" can receive this right away.", "님에게 바로 전달할 수 있습니다.")}
      </>
    );
  if (canSteer === false)
    return ko ? (
      <>{name}님의 현재 턴이 끝나면 전달을 시도합니다.</>
    ) : (
      <>This will queue for {name}’s next turn.</>
    );
  return ko ? (
    <>{name}님에게 전달할 때까지 댓글은 대기합니다.</>
  ) : (
    <>This will queue for {name}.</>
  );
}

type Target = Pick<Actor, "kind" | "name" | "department_id"> & {
  label: string;
};

function targets(issue: Issue, department?: Department) {
  const choices: Target[] = [];
  const coordinator = department?.coordinator;
  if (coordinator)
    choices.push({ ...coordinator, label: roleLabel("coordinator") });
  if (coordinator?.name !== issue.department_name) {
    choices.push({
      kind: "coordinator",
      name: issue.department_name,
      department_id: issue.department_id,
      label: t("department", "부서"),
    });
  }
  if (issue.worker)
    choices.push({ ...issue.worker, label: roleLabel("worker") });
  return choices;
}

function token(name: string) {
  if (/^[\p{L}\p{M}\p{N}]+$/u.test(name.normalize("NFKC"))) return "@" + name;
  return '@"' + name.replace(/["\\]/g, "\\$&") + '"';
}

function normalized(value: string) {
  return value.normalize("NFKC").toLowerCase().replace(/\s+/gu, " ");
}

// Match the same leading separators as the server. Caret offsets are in
// UTF-16 units, unlike the resolved scalar ranges returned by the API.
function suggestions(draft: string, cursor: number | null, choices: Target[]) {
  if (cursor === null) return null;
  const prefix = draft.slice(0, cursor);
  const start = prefix.lastIndexOf("@");
  if (
    start < 0 ||
    !/(?:^|[\s,;，、；،؛([{<“‘「『【（《]|(?:^|\s)["'])$/u.test(
      prefix.slice(0, start),
    )
  )
    return null;
  const query = prefix.slice(start + 1);
  if (/[\r\n]/.test(query)) return null;
  const search = normalized(
    query.replace(/^"/, "").replace(/\\(["\\])/g, "$1"),
  );
  const items = choices.filter(({ name }) =>
    normalized(name).startsWith(search),
  );
  return items.length ? { start, end: cursor, items } : null;
}

type Props = {
  ready: boolean;
  issue: Issue;
  department?: Department;
  canSteer: boolean | null;
  machine?: MachineStatus;
  onPost: (id: string) => void;
};

export function IssueComment({
  ready,
  issue,
  department,
  canSteer,
  machine,
  onPost,
}: Props) {
  const input = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const restore = useRef<number | null>(null);
  const dismissed = useRef<number | null>(null);
  const [draft, setDraft] = useState("");
  const [cursor, setCursor] = useState<number | null>(null);
  const [selected, setSelected] = useState(0);
  const action = useAction(issue.id);
  // A poll can report completion while the owner is typing. Keep the
  // promised delivery mode until this draft is sent or cleared.
  const status = issue.latest_run?.status;
  const held = status === "canceling" || status === "unknown";
  const [threadDraft, setThreadDraft] = useState(false);
  const [previous, setPrevious] = useState(issue.id);
  if (previous !== issue.id) {
    setPrevious(issue.id);
    setDraft("");
    setCursor(null);
    setSelected(0);
    setThreadDraft(false);
  }
  useLayoutEffect(() => {
    dismissed.current = restore.current = null;
    composing.current = false;
  }, [issue.id]);
  if (!draft && threadDraft) setThreadDraft(false);
  if (draft && held && !threadDraft) setThreadDraft(true);
  const threadOnly =
    held || threadDraft || action.isThreadCommentRetry(issue.id, draft);
  const id = useId();
  const menu =
    machine !== "revoked" &&
    suggestions(draft, cursor, targets(issue, department));
  const index = menu ? selected % menu.items.length : 0;
  const active = menu ? id + "-" + index : null;
  const tooLong = draft.length > 16384 && Array.from(draft).length > 16384;

  // Labs forwards the textarea ref but does not take textarea attributes.
  useLayoutEffect(() => {
    const field = input.current!;
    field.setAttribute("aria-describedby", id + "-hint");
    field.setAttribute("aria-autocomplete", "list");
    if (active) {
      field.setAttribute("aria-controls", id);
      field.setAttribute("aria-activedescendant", active);
      document.getElementById(active)?.scrollIntoView({ block: "nearest" });
    } else {
      field.removeAttribute("aria-controls");
      field.removeAttribute("aria-activedescendant");
    }
  }, [active, id]);
  useLayoutEffect(() => {
    if (restore.current === null) return;
    input.current?.focus({ preventScroll: true });
    input.current?.setSelectionRange(restore.current, restore.current);
    restore.current = null;
  });

  function locate() {
    const field = input.current;
    const next =
      field &&
      document.activeElement === field &&
      field.selectionStart === field.selectionEnd
        ? field.selectionStart
        : null;
    if (next !== null && next === dismissed.current) return;
    dismissed.current = null;
    if (next !== cursor) {
      setCursor(next);
      setSelected(0);
    }
  }

  function insert(target: Target) {
    if (!menu) return;
    const rest = draft.slice(menu.end);
    const replacement =
      draft.slice(0, menu.start) +
      token(target.name) +
      (/^\s/u.test(rest) ? "" : " ");
    restore.current = replacement.length + (rest.startsWith(" ") ? 1 : 0);
    dismissed.current = restore.current;
    setDraft(replacement + rest);
    setCursor(null);
  }

  function keyDown(event: KeyboardEvent) {
    if (event.target !== input.current) return;
    if (
      composing.current ||
      event.nativeEvent.isComposing ||
      event.nativeEvent.keyCode === 229
    ) {
      // Let the IME commit characters without activating Labs' Enter handler.
      event.stopPropagation();
      return;
    }
    if (
      !menu ||
      event.shiftKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.altKey
    )
      return;
    const n = menu.items.length;
    switch (event.key) {
      case "ArrowUp":
        setSelected((index + n - 1) % n);
        break;
      case "ArrowDown":
        setSelected((index + 1) % n);
        break;
      case "Enter":
      case "Tab":
        insert(menu.items[index]);
        break;
      case "Escape":
        dismissed.current = cursor;
        setCursor(null);
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
  }

  async function send(body: string) {
    // The composer clears on submit. Keep the controlled value until the
    // receipt arrives, preserving any edits made while the POST is in flight.
    setDraft(body);
    setCursor(null);
    const receipt = await action.submit({
      action: threadOnly ? "thread_comment" : "comment",
      issue_id: issue.id,
      body,
    });
    if (receipt?.message_id) {
      setDraft((value) => (value === body ? "" : value));
      onPost(receipt.message_id);
    }
    return !!receipt;
  }

  return (
    <div
      className="compose issue-compose"
      onKeyDownCapture={keyDown}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
        locate();
      }}
      onSelect={locate}
      onBlur={() => {
        setCursor(null);
        composing.current = false;
      }}
    >
      {menu && (
        <div
          id={id}
          role="listbox"
          aria-label={t("Mentions", "멘션")}
          className="issue-mentions"
        >
          {menu.items.map((target, i) => (
            <Button asChild variant="ghost" key={target.label}>
              <button
                type="button"
                role="option"
                tabIndex={-1}
                id={id + "-" + i}
                aria-selected={index === i}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => insert(target)}
              >
                <ActorMark actor={target} small />
                <bdi>{target.name}</bdi>{" "}
                <span className="mut sm">{target.label}</span>
              </button>
            </Button>
          ))}
        </div>
      )}
      {action.error && <Problem>{action.error}</Problem>}
      {tooLong && (
        <Problem>
          {t("Use at most 16,384 characters.", "16,384자 이내로 입력하세요.")}
        </Problem>
      )}
      <p className="mut sm" id={id + "-hint"}>
        {hint(issue, machine, canSteer, threadOnly)}
      </p>
      <AgentChatComposer
        ref={input}
        value={draft}
        onValueChange={(value) => {
          setDraft(value);
          dismissed.current = null;
          locate();
        }}
        onSend={send}
        sending={!ready || action.busy || tooLong}
        labels={{
          placeholder: t(
            "Comment, or @ someone",
            "댓글을 쓰거나 @로 멘션하세요",
          ),
          send: t("Send", "보내기"),
        }}
      />
    </div>
  );
}
