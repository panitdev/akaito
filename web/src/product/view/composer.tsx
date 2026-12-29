import { Button } from "@charlotte-ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@charlotte-ui/dropdown-menu";
import { AgentChatComposer } from "@charlotte-ui/labs/agent-chat";
import { ChevronDown } from "lucide-react";
import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type RefObject,
} from "react";
import { Problem } from "../../feedback";
import { Avatar, role, t } from "./parts";
import type { ComposerProps, MentionTarget } from "./types";

function token(name: string) {
  if (/^[\p{L}\p{M}\p{N}]+$/u.test(name.normalize("NFKC"))) return "@" + name;
  return '@"' + name.replace(/["\\]/g, "\\$&") + '"';
}

function normalized(value: string) {
  return value.normalize("NFKC").toLowerCase().replace(/\s+/gu, " ");
}

// Match the same leading separators as the server.
function suggestions(
  draft: string,
  cursor: number | null,
  choices: MentionTarget[],
) {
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

export function Composer({
  field,
  onSent,
  draft,
  onDraft,
  to,
  recipients,
  mentions,
  onTo,
  onSend,
  onStop,
  state,
  note,
  problem,
}: ComposerProps & {
  field: RefObject<HTMLTextAreaElement | null>;
  onSent: (text: string, sent: { animate: boolean; prompt: boolean }) => void;
}) {
  const id = useId();
  const composing = useRef(false);
  const restore = useRef<number | null>(null);
  const dismissed = useRef<number | null>(null);
  const [cursor, setCursor] = useState<number | null>(null);
  const [selected, setSelected] = useState(0);
  const menu = suggestions(draft, cursor, mentions);
  const index = menu ? selected % menu.items.length : 0;
  const active = menu ? `${id}-${index}` : null;

  // Labs forwards the textarea ref but does not take textarea attributes.
  useLayoutEffect(() => {
    const input = field.current!;
    input.setAttribute("aria-describedby", id + "-note");
    if (active) {
      input.setAttribute("aria-autocomplete", "list");
      input.setAttribute("aria-controls", id);
      input.setAttribute("aria-activedescendant", active);
      document.getElementById(active)?.scrollIntoView({ block: "nearest" });
    } else {
      input.removeAttribute("aria-controls");
      input.removeAttribute("aria-activedescendant");
    }
  }, [active, field, id]);
  useLayoutEffect(() => {
    if (restore.current === null) return;
    field.current?.focus({ preventScroll: true });
    field.current?.setSelectionRange(restore.current, restore.current);
    restore.current = null;
  });

  function locate() {
    const input = field.current;
    const next =
      input &&
      document.activeElement === input &&
      input.selectionStart === input.selectionEnd
        ? input.selectionStart
        : null;
    if (next !== null && next === dismissed.current) return;
    dismissed.current = null;
    if (next !== cursor) {
      setCursor(next);
      setSelected(0);
    }
  }

  function insert(target: MentionTarget) {
    if (!menu) return;
    const rest = draft.slice(menu.end);
    const text =
      draft.slice(0, menu.start) +
      token(target.name) +
      (/^\s/u.test(rest) ? "" : " ");
    restore.current = text.length + (rest.startsWith(" ") ? 1 : 0);
    dismissed.current = restore.current;
    onDraft(text + rest);
    setCursor(null);
  }

  function keyDown(event: KeyboardEvent) {
    if (event.target !== field.current) return;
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
    const count = menu.items.length;
    switch (event.key) {
      case "ArrowUp":
        setSelected((index + count - 1) % count);
        break;
      case "ArrowDown":
        setSelected((index + 1) % count);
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

  async function send(text: string) {
    // Charlotte clears the field on submit. Keep the draft until it is saved.
    onDraft(text);
    setCursor(null);
    const sent = await onSend(text);
    if (!sent) return false;
    if (field.current?.value === text) {
      onSent(text, sent);
      onDraft("");
    }
    return true;
  }

  return (
    <div
      className="compose v-compose"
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
          className="v-mentions"
        >
          {menu.items.map((target, i) => (
            <button
              key={target.id}
              type="button"
              role="option"
              tabIndex={-1}
              id={`${id}-${i}`}
              aria-selected={index === i}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => insert(target)}
            >
              {target.kind === "department" ? (
                <Avatar person={{ ...target, kind: "coordinator" }} size={24} />
              ) : (
                <Avatar person={target} size={24} />
              )}
              <bdi>{target.name}</bdi>
              <span className="v-quiet">
                {target.kind === "department"
                  ? t("department", "부서")
                  : role(target)}
              </span>
            </button>
          ))}
        </div>
      )}
      {problem && <Problem>{problem}</Problem>}
      <div className="v-box">
        {to && recipients.length > 1 && (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="v-to"
                aria-label={t(`To ${to.name}`, `받는 사람 ${to.name}`)}
              >
                <Avatar person={to} size={20} />
                <bdi>{to.name}</bdi>
                <ChevronDown aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent className="product" align="start">
              <DropdownMenuRadioGroup value={to.id} onValueChange={onTo}>
                {recipients.map((person) => (
                  <DropdownMenuRadioItem key={person.id} value={person.id}>
                    <Avatar person={person} size={24} />
                    <bdi>{person.name}</bdi>
                    <span className="v-quiet">{role(person)}</span>
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
        <AgentChatComposer
          ref={field}
          value={draft}
          onValueChange={(text) => {
            onDraft(text);
            dismissed.current = null;
            locate();
          }}
          onSend={send}
          onStop={onStop}
          sending={state !== "ready"}
          labels={{
            placeholder: to
              ? t(`Message ${to.name}`, `${to.name}에게 메시지`)
              : t("Write a comment", "댓글 쓰기"),
            send: t("Send", "보내기"),
            stop: to
              ? t(`Stop ${to.name}`, `${to.name} 중지`)
              : t("Stop", "중지"),
          }}
        />
      </div>
      <p id={id + "-note"} className="v-note v-quiet">
        {state === "sending" ? t("Sending…", "보내는 중…") : note}
      </p>
    </div>
  );
}
