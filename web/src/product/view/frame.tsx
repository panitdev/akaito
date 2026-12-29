import { Button } from "@charlotte-ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@charlotte-ui/dropdown-menu";
import { motion } from "framer-motion";
import { ListTodo, MessageSquare, Plus, Search } from "lucide-react";
import { useState } from "react";
import { text } from "../../text";
import { travel } from "../motion";
import { StatusGlyph } from "../shared";
import { Avatar, t, Time } from "./parts";
import type { FrameProps } from "./types";
import "./view.css";

// Charlotte's menu maps over the elements it is given and would turn the link's
// text into a list. Inside a component of its own the item stays as written.
function MenuLink({
  label,
  href,
  current,
}: FrameProps["account"]["links"][number]) {
  return (
    <DropdownMenuItem asChild>
      <a href={href} aria-current={current ? "page" : undefined}>
        {label}
      </a>
    </DropdownMenuItem>
  );
}

function Account({ account }: Pick<FrameProps, "account">) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="v-account"
          aria-label={t(`Account: ${account.name}`, `계정: ${account.name}`)}
        >
          <Avatar
            person={{ id: "me", kind: "human", name: account.name }}
            size={36}
          />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent className="product" align="end">
        <DropdownMenuLabel>
          <bdi>{account.name}</bdi> · <bdi>{account.workspaceName}</bdi>
        </DropdownMenuLabel>
        {account.links.map((link) => (
          <MenuLink key={link.href} {...link} />
        ))}
        <DropdownMenuItem onSelect={account.onSignOut}>
          {text.signOut}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function Count({ value, partial }: { value: number; partial?: boolean }) {
  if (!value && !partial) return null;
  return (
    <span className="v-count">
      {value}
      {partial && "+"}
      <span className="sr-only">{t(" need you", "개 확인 필요")}</span>
    </span>
  );
}

function Rooms({
  rooms,
  newRoomHref,
  needsYouPartial,
  account,
}: Pick<FrameProps, "rooms" | "newRoomHref" | "needsYouPartial" | "account">) {
  const [query, setQuery] = useState("");
  const wanted = query.trim().toLowerCase();
  const has = (value: string) => value.toLowerCase().includes(wanted);
  const found = rooms.flatMap((room) => {
    if (!wanted || has(room.name) || has(room.person.name)) return [room];
    const issues = room.issues.filter(
      (issue) => has(issue.title) || has(`#${issue.number}`),
    );
    return issues.length ? [{ ...room, issues }] : [];
  });
  const label = t("Rooms", "대화");
  return (
    <aside className="v-rooms" aria-label={label}>
      <header className="v-bar">
        <h1>{label}</h1>
        <Button variant="ghost" size="icon-sm" asChild>
          <a href={newRoomHref} aria-label={t("New room", "새 대화방")}>
            <Plus aria-hidden />
          </a>
        </Button>
        <span className="v-phone">
          <Account account={account} />
        </span>
      </header>
      <label className="v-search">
        <Search size={16} aria-hidden />
        <input
          type="search"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          aria-label={t("Find a room or issue", "대화와 이슈 찾기")}
          placeholder={t("Find a room or issue", "대화와 이슈 찾기")}
        />
      </label>
      <ul className="v-list">
        {found.map((room) => (
          <li key={room.id}>
            <a
              className="v-roomlink"
              href={room.href}
              aria-current={room.current ? "page" : undefined}
            >
              {room.current && (
                <motion.span
                  aria-hidden
                  className="v-selected"
                  layoutId="v-room"
                  transition={travel}
                />
              )}
              <Avatar person={room.person} size={44} />
              <span className="v-two">
                <span className="v-line">
                  <bdi className="v-name v-cut">{room.name}</bdi>
                  {room.at !== null && (
                    <span className="v-quiet">
                      <Time at={room.at} short />
                    </span>
                  )}
                </span>
                <span className="v-line">
                  <span className="v-quiet v-cut">{room.preview}</span>
                  <Count value={room.needsYou} partial={needsYouPartial} />
                </span>
              </span>
            </a>
            {!!room.issues.length && (
              <ul className="v-threads">
                {room.issues.map((issue) => (
                  <li key={issue.id} data-status={issue.status}>
                    <a
                      href={issue.href}
                      data-group={issue.group}
                      aria-current={issue.current ? "page" : undefined}
                    >
                      <StatusGlyph status={issue.status} />
                      <bdi className="v-cut">{issue.title}</bdi>
                    </a>
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
        {!found.length && (
          <li className="v-empty v-quiet">
            {wanted
              ? t("Nothing found.", "찾는 대화나 이슈가 없습니다.")
              : t("No rooms yet.", "아직 대화방이 없습니다.")}
          </li>
        )}
      </ul>
    </aside>
  );
}

export function Frame({
  tab,
  roomsHref,
  issuesHref,
  needsYou,
  needsYouPartial,
  warning,
  rooms,
  newRoomHref,
  account,
  children,
}: FrameProps) {
  const inRoom = rooms.some((room) => room.current);
  const tabs = [
    {
      id: "rooms",
      label: t("Rooms", "대화"),
      href: roomsHref,
      Icon: MessageSquare,
    },
    {
      id: "issues",
      label: t("Issues", "이슈"),
      href: issuesHref,
      Icon: ListTodo,
    },
  ] as const;
  return (
    <div
      className="product v-frame"
      data-screen={tab !== "rooms" ? "page" : inRoom ? "room" : "list"}
    >
      <nav className="v-rail" aria-label={t("Main", "기본")}>
        {tabs.map(({ id, label, href, Icon }) => (
          <a
            key={id}
            href={href}
            aria-current={tab === id ? "page" : undefined}
          >
            {tab === id && (
              <motion.span
                aria-hidden
                className="v-selected"
                layoutId="v-tab"
                transition={travel}
              />
            )}
            <Icon size={22} strokeWidth={1.7} aria-hidden />
            <span>{label}</span>
            {id === "issues" && (
              <Count value={needsYou} partial={needsYouPartial} />
            )}
          </a>
        ))}
        <span className="v-wide">
          <Account account={account} />
        </span>
      </nav>
      {tab === "rooms" && (
        <Rooms
          rooms={rooms}
          newRoomHref={newRoomHref}
          needsYouPartial={needsYouPartial}
          account={account}
        />
      )}
      <div className="v-content">
        {warning && (
          <p className="v-warning" role="status">
            {warning}
          </p>
        )}
        {children}
      </div>
    </div>
  );
}
