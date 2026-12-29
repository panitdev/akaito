import { Button } from "@charlotte-ui/button";
import {
  AgentChatLog,
  AgentChatTurn,
  AgentReply,
  AgentUserMessage,
  useSendMotion,
} from "@charlotte-ui/labs/agent-chat";
import { AnimatePresence, motion } from "framer-motion";
import { ChevronDown } from "lucide-react";
import { useId, useRef, useState, type ReactNode } from "react";
import { Loading, Problem } from "../../feedback";
import { text } from "../../text";
import { Swap, travel, useTail } from "../motion";
import { StatusGlyph } from "../shared";
import { Composer } from "./composer";
import {
  Answer,
  Avatar,
  clock,
  dayLabel,
  daysAgo,
  EventText,
  Faces,
  IssueLink,
  Replies,
  role,
  Says,
  t,
  Time,
} from "./parts";
import type { ComposerProps, Load, Notice, TimelineItem } from "./types";

type Message = Extract<TimelineItem, { type: "message" }>;
type Exchange = Extract<TimelineItem, { type: "exchange" }>;
type OnReply = (itemId: string, replyId: string) => void;

// A reply is the same row while it streams and once it is saved.
function rowKey(item: TimelineItem) {
  return (item.type === "message" && item.key) || item.id;
}

export function Details({
  item,
  onReply,
}: {
  item: Message;
  onReply: OnReply;
}) {
  return (
    <>
      {item.code && (
        <pre className="v-code" tabIndex={0}>
          <code>{item.code}</code>
        </pre>
      )}
      {item.link && (
        <a className="v-link" href={item.link.href}>
          {item.link.label}
        </a>
      )}
      {!!item.issues?.length && (
        <div className="v-card">
          {item.issues.map((issue) => (
            <IssueLink key={issue.id} issue={issue} />
          ))}
        </div>
      )}
      <Answer
        replies={item.replies}
        feedback={item.feedback}
        onReply={(reply) => onReply(item.id, reply)}
      />
      {item.problem && <Problem>{item.problem}</Problem>}
      {item.delivery && <span className="v-quiet">{item.delivery}</span>}
    </>
  );
}

function MessageRow({
  item,
  fresh,
  onReply,
}: {
  item: Message;
  fresh: boolean;
  onReply: OnReply;
}) {
  const { from, body } = item;
  // Say who a message is for only when that is another agent.
  const agents = item.to.filter((person) => person.kind !== "human");
  if (from.kind === "human")
    return (
      <div className="v-mine" data-item={item.id}>
        <span className="sr-only">{from.name} </span>
        {agents.some((person) => person.kind === "worker") && (
          <span className="v-quiet">
            {t("To ", "")}
            {agents.map((person) => person.name).join(", ")}
            {t("", "에게")}
          </span>
        )}
        <AgentUserMessage title={clock(item.at)}>
          <Says parts={body} />
        </AgentUserMessage>
        <Details item={item} onReply={onReply} />
      </div>
    );
  const words = body.every((part) => typeof part === "string");
  return (
    <AgentChatTurn data-item={item.id}>
      <div className="v-theirs">
        <Avatar person={from} size={36} />
        <div className="v-said">
          <span className="v-quiet">
            <b>
              <bdi>{from.name}</bdi>
            </b>
            <span className="sr-only"> {role(from)}</span>
            {!!agents.length && (
              <>
                {" → "}
                <bdi>{agents.map((person) => person.name).join(", ")}</bdi>
              </>
            )}{" "}
            {item.source && (
              <a href={item.source.href} title={item.source.title}>
                {t(`in #${item.source.number}`, `#${item.source.number}에서`)}
              </a>
            )}{" "}
            <Time at={item.at} />
          </span>
          {(!!body.length || item.streaming) && (
            <AgentReply
              className="v-bubble"
              text={
                words
                  ? body.join("") || undefined
                  : body
                      .map((part) =>
                        typeof part === "string"
                          ? part
                          : `@${part.mention.name}`,
                      )
                      .join("")
              }
              streaming={item.streaming}
              // Someone waits for an answer: show the question at once.
              fresh={(fresh && !item.replies?.length) || item.streaming}
              labels={{
                thinking: t("Thinking", "생각 중"),
                responding: t("Responding", "답변 중"),
              }}
              render={
                words || item.streaming
                  ? undefined
                  : () => (
                      <span className="whitespace-pre-wrap">
                        <Says parts={body} />
                      </span>
                    )
              }
            />
          )}
          <Details item={item} onReply={onReply} />
        </div>
      </div>
    </AgentChatTurn>
  );
}

function ExchangeRow({ item }: { item: Exchange }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const count = item.lines.length;
  return (
    <div className="v-exchange" data-item={item.id}>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        <Faces people={item.people} size={26} />
        <span>{item.summary}</span>
        <span className="v-more">
          {t(`${count} messages`, `이야기 ${count}개`)}
          <motion.span
            aria-hidden
            initial={false}
            animate={{ rotate: open ? 180 : 0 }}
            transition={travel}
          >
            <ChevronDown />
          </motion.span>
        </span>
      </button>
      <div id={id}>
        <AnimatePresence initial={false}>
          {open && (
            <motion.div
              className="v-fold"
              initial={{ height: 0, opacity: 0 }}
              animate={{ height: "auto", opacity: 1 }}
              exit={{ height: 0, opacity: 0 }}
              transition={travel}
            >
              <ul>
                {item.lines.map((line) => (
                  <li key={line.id}>
                    <span className="v-quiet">
                      <b>
                        <bdi>{line.from.name}</bdi>
                      </b>
                      {" → "}
                      <bdi>
                        {line.to?.name ??
                          t("No worker assigned", "배정된 작업자 없음")}
                      </bdi>{" "}
                      <a href={line.issue.href} title={line.issue.title}>
                        #{line.issue.number}
                      </a>
                    </span>
                    <p>
                      <Says parts={line.body} />
                    </p>
                  </li>
                ))}
              </ul>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}

function NoticeRow({
  notice,
  onNotice,
}: {
  notice: Notice;
  onNotice?: (id: string) => void;
}) {
  return (
    <div className="v-notice" role="status">
      <span>{notice.text}</span>
      {notice.link && (
        <a className="v-link" href={notice.link.href}>
          {notice.link.label}
        </a>
      )}
      {notice.action && (
        <Replies
          replies={[notice.action]}
          onReply={() => onNotice?.(notice.id)}
        />
      )}
    </div>
  );
}

// What stands in the way: a machine that is off, a page that did not load.
export function Conditions({
  notices,
  onNotice,
  problem,
  onRetry,
}: Pick<Load, "notices" | "onNotice" | "problem" | "onRetry">) {
  return (
    <>
      {notices?.map((notice) => (
        <NoticeRow key={notice.id} notice={notice} onNotice={onNotice} />
      ))}
      {problem && (
        <div className="v-notice">
          <Problem>{problem}</Problem>
          {onRetry && (
            <Button variant="outline" size="sm" onClick={onRetry}>
              {text.retry}
            </Button>
          )}
        </div>
      )}
    </>
  );
}

export function Earlier({ pages }: { pages: Load["earlier"] }) {
  if (!pages?.length) return null;
  return (
    <div className="v-earlier">
      {pages.map((page) =>
        page.onLoad ? (
          <Button
            key={page.id}
            variant="outline"
            size="sm"
            disabled={page.busy}
            onClick={page.onLoad}
          >
            {page.label}
          </Button>
        ) : (
          <span key={page.id} className="v-quiet">
            {page.label}
          </span>
        ),
      )}
    </div>
  );
}

// Messages, events and folded exchanges with a composer: a room, the quick
// view of an issue and its work log.
export function Conversation({
  scope,
  label,
  items,
  live,
  composer,
  onReply,
  loading,
  problem,
  onRetry,
  earlier,
  notices,
  onNotice,
}: Load & {
  scope?: string; // whose conversation it is, when one view shows several
  label: string;
  items: TimelineItem[];
  live: string | null;
  composer: ComposerProps;
  onReply: OnReply;
}) {
  const log = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const { capture, landing } = useSendMotion(log, field);
  // Only what is newer than the first look arrives with motion. Older pages
  // and a room that is opened again do not.
  const look = () => ({
    scope,
    known: new Set(items.map(rowKey)),
    seen: items.length > 0,
  });
  const [first, setFirst] = useState(look);
  const firstShown = items.findIndex((item) => first.known.has(rowKey(item)));

  // The sent text stands in for its message until the list has it.
  const [sent, setSent] = useState<{
    text: string;
    before: TimelineItem[];
  } | null>(null);
  if (sent && !landing) {
    const before = new Set(sent.before.map((item) => item.id));
    if (
      items.some(
        (item) =>
          item.type === "message" &&
          item.from.kind === "human" &&
          !before.has(item.id),
      )
    )
      setSent(null);
  }
  if (first.scope !== scope) {
    setFirst(look());
    setSent(null);
  } else if (!first.seen && items.length) setFirst(look());
  const shown = landing && sent ? sent.before : items;
  useTail(log, scope, !!sent);

  const rows: ReactNode[] = [];
  let day: number | null = null;
  shown.forEach((item, index) => {
    if (item.type !== "exchange") {
      const days = daysAgo(item.at);
      if (days !== day) {
        day = days;
        rows.push(
          <p className="v-day v-quiet" key={`day-${days}`}>
            {dayLabel(item.at)}
          </p>,
        );
      }
    }
    if (item.type === "message")
      rows.push(
        <MessageRow
          key={rowKey(item)}
          item={item}
          fresh={!first.known.has(rowKey(item)) && index > firstShown}
          onReply={onReply}
        />,
      );
    else if (item.type === "exchange")
      rows.push(<ExchangeRow key={item.id} item={item} />);
    else
      rows.push(
        <p className="v-event v-quiet" key={item.id} data-item={item.id}>
          {item.status && <StatusGlyph status={item.status} decorative />}
          <span>
            <EventText text={item.text} issue={item.issue} /> ·{" "}
            <Time at={item.at} />
          </span>
        </p>,
      );
  });

  return (
    <>
      <Earlier pages={earlier} />
      <Swap key={"swap-" + scope} selector=".v-log" />
      <AgentChatLog
        key={scope}
        ref={log}
        aria-label={label}
        className="v-log"
        labels={{
          jumpToLatest: t("Jump to latest", "최신 메시지로 이동"),
          unread: t("New messages", "새 메시지"),
        }}
      >
        {loading && !items.length && (
          <Loading>{t("Loading messages…", "메시지 불러오는 중…")}</Loading>
        )}
        {!loading && !problem && !items.length && !sent && (
          <p className="v-empty v-quiet">
            {t("Send your first message.", "첫 메시지를 보내세요.")}
          </p>
        )}
        {rows}
        {sent && (
          <div className="v-mine">
            <AgentUserMessage text={sent.text} />
          </div>
        )}
      </AgentChatLog>
      <div className="v-foot">
        <p className="v-live v-quiet" role="status">
          {live && (
            <>
              <span aria-hidden className="v-dots">
                <i />
                <i />
                <i />
              </span>
              {live}
            </>
          )}
        </p>
        <Conditions
          notices={notices}
          onNotice={onNotice}
          problem={problem}
          onRetry={onRetry}
        />
        <Composer
          {...composer}
          field={field}
          onSent={(value, { animate, prompt }) => {
            if (!animate) return;
            if (field.current?.checkVisibility({ visibilityProperty: true }))
              capture(value, prompt);
            setSent({ text: value, before: items });
          }}
        />
      </div>
    </>
  );
}
