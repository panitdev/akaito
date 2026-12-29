import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogTitle,
  DialogTrigger,
} from "@charlotte-ui/dialog";
import {
  AnimatePresence,
  motion,
  useIsPresent,
  useReducedMotion,
} from "framer-motion";
import { useId, useState, type CSSProperties, type ReactNode } from "react";
import { Problem } from "../../feedback";
import { language } from "../../text";
import { initial } from "../labels";
import { travel } from "../motion";
import { StatusGlyph } from "../shared";
import type { IssueItem, IssueRef, Person, Reply, TextPart } from "./types";

export const t = (en: string, ko: string) => (language === "ko" ? ko : en);

const hues = [265, 165, 60, 305, 195, 235, 330, 130, 25, 95, 285, 215];

// Each person keeps one color everywhere. Shape still tells the role.
function hue(id: string) {
  let hash = 0;
  for (const char of id) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return hues[hash % hues.length];
}

export function Avatar({ person, size }: { person: Person; size: number }) {
  return (
    <span
      aria-hidden
      className={`mark v-avatar ${person.kind}`}
      style={{ "--h": hue(person.id), "--size": `${size}px` } as CSSProperties}
    >
      {initial(person.name)}
    </span>
  );
}

export function Faces({ people, size }: { people: Person[]; size: number }) {
  return (
    <span aria-hidden className="v-faces">
      {people.slice(0, 4).map((person) => (
        <Avatar key={person.id} person={person} size={size} />
      ))}
    </span>
  );
}

export function role(person: Person) {
  return {
    human: t("person", "사용자"),
    coordinator: t("coordinator", "코디네이터"),
    worker: t("worker", "작업자"),
    system: t("system", "시스템"),
  }[person.kind];
}

export function Says({ parts }: { parts: TextPart[] }) {
  return parts.map((part, i) =>
    typeof part === "string" ? (
      part
    ) : (
      <bdi className="v-mention" key={i}>
        @{part.mention.name}
      </bdi>
    ),
  );
}

const clockFormat = new Intl.DateTimeFormat(language, { timeStyle: "short" });
const dateFormat = new Intl.DateTimeFormat(language, {
  month: "long",
  day: "numeric",
});
const dayFormat = new Intl.RelativeTimeFormat(language, { numeric: "auto" });

export const clock = (at: number) => clockFormat.format(at);

export function daysAgo(at: number, now = Date.now()) {
  const day = (time: number) => new Date(time).setHours(0, 0, 0, 0);
  // Rounding absorbs the hour that daylight saving adds or removes.
  return Math.round((day(now) - day(at)) / 86_400_000);
}

export function dayLabel(at: number) {
  const days = daysAgo(at);
  return days === 0 || days === 1
    ? dayFormat.format(-days, "day")
    : dateFormat.format(at);
}

export function Time({ at, short }: { at: number; short?: boolean }) {
  return (
    <time dateTime={new Date(at).toISOString()}>
      {short && daysAgo(at) !== 0 ? dayLabel(at) : clock(at)}
    </time>
  );
}

// A change names its issue by number. The number is the link.
export function EventText({ text, issue }: { text: string; issue?: IssueRef }) {
  if (!issue) return text;
  const link = (label: string) => (
    <a href={issue.href} title={issue.title}>
      {label}
    </a>
  );
  const number = `#${issue.number}`;
  const at = text.search(new RegExp(number + "(?!\\d)"));
  if (at < 0)
    return (
      <>
        {text} · {link(`${number} ${issue.title}`)}
      </>
    );
  return (
    <>
      {text.slice(0, at)}
      {link(number)}
      {text.slice(at + number.length)}
    </>
  );
}

// Two or more views of the same thing. Links when each has an address.
export function Segments({
  label,
  items,
}: {
  label: string;
  items: {
    id: string;
    label: ReactNode;
    on: boolean;
    href?: string;
    onSelect?: () => void;
  }[];
}) {
  const id = useId();
  return (
    <div role="group" aria-label={label} className="v-segments">
      {items.map((item) => {
        const inside = (
          <>
            {item.on && (
              <motion.span
                aria-hidden
                className="v-selected"
                layoutId={id}
                transition={travel}
              />
            )}
            {item.label}
          </>
        );
        return item.href ? (
          <a
            key={item.id}
            href={item.href}
            aria-current={item.on ? "page" : undefined}
          >
            {inside}
          </a>
        ) : (
          <button
            key={item.id}
            type="button"
            aria-pressed={item.on}
            onClick={item.onSelect}
          >
            {inside}
          </button>
        );
      })}
    </div>
  );
}

function IssueLines({ issue }: { issue: IssueItem }) {
  return (
    <>
      <span className="v-badge">
        {issue.worker ? (
          <Avatar person={issue.worker} size={32} />
        ) : (
          <span aria-hidden className="v-nobody" />
        )}
        <StatusGlyph status={issue.status} decorative />
      </span>
      <span className="v-two">
        <span className="v-issue-title">
          <span className="v-quiet">#{issue.number}</span>{" "}
          <bdi>{issue.title}</bdi>
        </span>
        <span className="v-quiet v-cut">{issue.state}</span>
      </span>
    </>
  );
}

export function IssueLink({ issue }: { issue: IssueItem }) {
  return (
    <a
      className="v-issue"
      href={issue.href}
      aria-current={issue.current || undefined}
    >
      <IssueLines issue={issue} />
    </a>
  );
}

export function IssueChoice({
  issue,
  disabled,
  onChoose,
}: {
  issue: IssueItem;
  disabled: boolean;
  onChoose: () => void;
}) {
  return (
    <button
      type="button"
      className="v-issue"
      disabled={disabled}
      onClick={onChoose}
    >
      <IssueLines issue={issue} />
    </button>
  );
}

function ReplyButton({
  reply,
  onReply,
}: {
  reply: Reply;
  onReply: () => unknown;
}) {
  const [asking, setAsking] = useState(false);
  const [sending, setSending] = useState(false);
  const { confirm } = reply;
  const busy = reply.busy || sending;
  const button = (
    <Button
      type="button"
      size="sm"
      variant={reply.primary ? "default" : "outline"}
      disabled={busy || reply.disabled}
      onClick={confirm ? undefined : () => void onReply()}
    >
      {reply.label}
    </Button>
  );
  if (!confirm) return button;
  return (
    <Dialog open={asking} onOpenChange={setAsking}>
      <DialogTrigger asChild>{button}</DialogTrigger>
      <DialogContent className="product" showCloseButton={false}>
        <DialogTitle>{confirm.title}</DialogTitle>
        <DialogDescription>{confirm.body}</DialogDescription>
        {confirm.problem && <Problem>{confirm.problem}</Problem>}
        <DialogFooter>
          <DialogClose asChild>
            <Button autoFocus variant="outline">
              {t("Cancel", "취소")}
            </Button>
          </DialogClose>
          <Button
            disabled={busy || reply.disabled}
            onClick={async () => {
              setSending(true);
              // Only an explicit false means that it did not happen.
              const done = await onReply();
              setSending(false);
              if (done !== false) setAsking(false);
            }}
          >
            {reply.label}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function Replies({
  replies,
  onReply,
}: {
  replies: Reply[];
  onReply: (id: string) => unknown;
}) {
  return (
    <div className="v-replies">
      {replies.map((reply) => (
        <ReplyButton
          key={reply.id}
          reply={reply}
          onReply={() => onReply(reply.id)}
        />
      ))}
    </div>
  );
}

function Leaving({ children }: { children: ReactNode }) {
  return <div inert={!useIsPresent()}>{children}</div>;
}

// Replies and what came of them. Answered replies fold away, so the rows below
// move up once.
export function Answer({
  replies,
  feedback,
  gap = 6,
  onReply,
}: {
  replies?: Reply[];
  feedback?: string;
  gap?: number;
  onReply: (id: string) => unknown;
}) {
  const [asked] = useState(!!replies?.length);
  const reduce = useReducedMotion();
  if (!asked && !replies?.length && !feedback) return null;
  const style = { paddingBottom: feedback ? gap : 0 };
  return (
    <div className="v-answer">
      {reduce ? (
        !!replies?.length && (
          <div style={style}>
            <Replies replies={replies} onReply={onReply} />
          </div>
        )
      ) : (
        <AnimatePresence initial={false}>
          {!!replies?.length && (
            <motion.div
              key="replies"
              style={style}
              exit={{
                height: 0,
                paddingBottom: 0,
                opacity: 0,
                overflow: "hidden",
              }}
              transition={travel}
            >
              <Leaving>
                <Replies replies={replies} onReply={onReply} />
              </Leaving>
            </motion.div>
          )}
        </AnimatePresence>
      )}
      {feedback && (
        <span className="v-quiet" role="status">
          {feedback}
        </span>
      )}
    </div>
  );
}
