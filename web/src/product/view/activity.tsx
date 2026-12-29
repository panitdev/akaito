import {
  CirclePlus,
  Link2,
  Pencil,
  Play,
  SignalHigh,
  Square,
  Tag,
  UserRound,
  Waypoints,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Loading } from "../../feedback";
import { StatusGlyph } from "../shared";
import { Composer } from "./composer";
import { Conditions, Details, Earlier } from "./conversation";
import {
  Avatar,
  clock,
  dayLabel,
  daysAgo,
  EventText,
  role,
  Says,
  t,
} from "./parts";
import type { Pane, TimelineItem } from "./types";

type Event = Extract<TimelineItem, { type: "event" }>;

const icons: Record<Event["kind"], LucideIcon> = {
  created: CirclePlus,
  started: Play,
  stopped: Square,
  worker: UserRound,
  status: Waypoints,
  edited: Pencil,
  priority: SignalHigh,
  label: Tag,
  relation: Link2,
  other: Waypoints,
};

function When({ at }: { at: number }) {
  return (
    <time dateTime={new Date(at).toISOString()}>
      {daysAgo(at) ? `${dayLabel(at)} ${clock(at)}` : clock(at)}
    </time>
  );
}

function Entry({
  item,
  onReply,
}: {
  item: TimelineItem;
  onReply: Pane["onReply"];
}) {
  // Agents talking to each other belong to the room.
  if (item.type === "exchange") return null;
  if (item.type === "event") {
    const Icon = icons[item.kind];
    return (
      <li className="v-change v-quiet" data-item={item.id}>
        <span className="v-knot" aria-hidden>
          {item.status ? (
            <StatusGlyph status={item.status} decorative />
          ) : (
            <Icon size={16} />
          )}
        </span>
        <span>
          <EventText text={item.text} issue={item.issue} /> ·{" "}
          <When at={item.at} />
        </span>
      </li>
    );
  }
  return (
    <li className="v-comment" data-item={item.id}>
      <Avatar person={item.from} size={32} />
      <article>
        <span className="v-quiet">
          <b>
            <bdi>{item.from.name}</bdi>
          </b>
          <span className="sr-only"> {role(item.from)}</span>{" "}
          <When at={item.at} />
        </span>
        <p>
          <Says parts={item.body} />
        </p>
        <Details item={item} onReply={onReply} />
      </article>
    </li>
  );
}

// Comments and changes in the order they happened, joined by a line.
export function Activity({
  items,
  onReply,
  loading,
  earlier,
}: Pick<Pane, "items" | "onReply" | "loading" | "earlier">) {
  const list = useRef<HTMLOListElement>(null);
  const [first] = useState(() => new Set(items.map((item) => item.id)));
  const newest = items.at(-1);
  // Follow your own new comment, not other people’s.
  const mine =
    newest?.type === "message" &&
    newest.from.kind === "human" &&
    first.size > 0 &&
    !first.has(newest.id)
      ? newest.id
      : null;
  useEffect(() => {
    if (mine) list.current?.lastElementChild?.scrollIntoView({ block: "end" });
  }, [mine]);
  return (
    <section className="v-activity">
      <h2>{t("Activity", "활동")}</h2>
      <Earlier pages={earlier} />
      {loading && !items.length && (
        <Loading>{t("Loading activity…", "활동 불러오는 중…")}</Loading>
      )}
      <ol ref={list}>
        {items.map((item) => (
          <Entry key={item.id} item={item} onReply={onReply} />
        ))}
      </ol>
    </section>
  );
}

export function CommentFoot({
  composer,
  notices,
  onNotice,
  problem,
  onRetry,
}: Pane) {
  const field = useRef<HTMLTextAreaElement>(null);
  return (
    <div className="v-foot">
      <Conditions
        notices={notices}
        onNotice={onNotice}
        problem={problem}
        onRetry={onRetry}
      />
      <Composer {...composer} field={field} onSent={() => {}} />
    </div>
  );
}
