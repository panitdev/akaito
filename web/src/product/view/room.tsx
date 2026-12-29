import { Button } from "@charlotte-ui/button";
import { ChevronLeft, Plus, SlidersHorizontal, X } from "lucide-react";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useSide } from "../motion";
import { Conversation } from "./conversation";
import { Avatar, IssueLink, t } from "./parts";
import type { Group, IssueItem, RoomProps } from "./types";
import "./view.css";

const groups: [Group, string][] = [
  ["needs_you", t("Needs you", "확인 필요")],
  ["working", t("Working", "작업 중")],
  ["next", t("Next", "다음")],
  ["done", t("Done", "완료")],
];

function Panel({
  issues,
  partial,
  place,
  onNew,
  onClose,
}: {
  issues: IssueItem[];
  partial?: boolean;
  place: string;
  onNew?: () => void;
  onClose: () => void;
}) {
  const title = t("Issues in this room", "이 대화방의 이슈");
  return (
    <aside className="v-side" aria-label={title}>
      <header className="v-bar">
        <h2>{title}</h2>
        {onNew && (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("New issue", "새 이슈")}
            onClick={onNew}
          >
            <Plus aria-hidden />
          </Button>
        )}
        <Button
          variant="ghost"
          size="icon-sm"
          className="v-cover-only"
          aria-label={t("Close issues", "이슈 닫기")}
          onClick={onClose}
        >
          <X aria-hidden />
        </Button>
      </header>
      <div className="v-panel">
        {groups.map(([group, label]) => {
          const items = issues.filter((issue) => issue.group === group);
          return (
            !!items.length && (
              <section key={group}>
                <h3>{label}</h3>
                {items.map((issue) => (
                  <IssueLink key={issue.id} issue={issue} />
                ))}
              </section>
            )
          );
        })}
        {partial && (
          <p className="v-quiet">
            {t("Only recent issues are listed.", "최근 이슈만 표시합니다.")}
          </p>
        )}
        <p className="v-place v-quiet">{place}</p>
      </div>
    </aside>
  );
}

export function Room({
  name,
  coordinator,
  members,
  place,
  settingsHref,
  backHref,
  issues,
  issuesPartial,
  onNew,
  panelOpen,
  onPanel,
  children,
  ...conversation
}: RoomProps) {
  const listed = issues.length > 0 || !!issuesPartial;
  const panel = panelOpen && listed;
  // A quick view that is leaving shows what it last showed.
  const [quick, setQuick] = useState<ReactNode>(null);
  const next = children || (panel ? null : quick);
  if (next !== quick) setQuick(next);
  const { root, mounted } = useSide(!!children || panel, !conversation.loading);
  // Beside an open panel the side does not close with the issue, so return to
  // its link here.
  const link = useRef<string>(null);
  const viewing = !!children;
  useLayoutEffect(() => {
    if (!viewing) return;
    const room = root.current;
    link.current = document.activeElement?.getAttribute("href") ?? null;
    return () =>
      queueMicrotask(() => {
        if (document.activeElement !== document.body || !link.current) return;
        room
          ?.querySelector<HTMLElement>(`a[href="${CSS.escape(link.current)}"]`)
          ?.focus({ preventScroll: true });
      });
  }, [viewing, root]);
  const waiting = issues.filter((issue) => issue.group === "needs_you").length;
  const people = members
    .filter((person) => person.id !== coordinator?.id)
    .map((person) => person.name);
  return (
    <main ref={root} className="v-room">
      <section className="v-main" aria-label={name}>
        <header className="v-bar">
          <Button variant="ghost" size="icon-sm" className="v-phone" asChild>
            <a href={backHref} aria-label={t("All rooms", "모든 대화방")}>
              <ChevronLeft aria-hidden />
            </a>
          </Button>
          {coordinator && <Avatar person={coordinator} size={36} />}
          <span className="v-two">
            <h1 className="v-cut">
              <bdi>{name}</bdi>
            </h1>
            <span className="v-quiet v-cut">
              {listed && people.length
                ? people.length > 3
                  ? t(
                      `${people.slice(0, 2).join(", ")} and ${people.length - 2} more`,
                      `${people.slice(0, 2).join(", ")} 외 ${people.length - 2}명`,
                    )
                  : people.join(", ")
                : place}
            </span>
          </span>
          {listed && (
            <Button
              variant="outline"
              size="sm"
              aria-pressed={panelOpen}
              onClick={() => onPanel(!panelOpen)}
            >
              {t("Issues", "이슈")}
              {waiting > 0 && (
                <span className="v-count">
                  {waiting}
                  <span className="sr-only">
                    {t(" need you", "개 확인 필요")}
                  </span>
                </span>
              )}
            </Button>
          )}
          {!listed && onNew && (
            <Button variant="outline" size="sm" onClick={onNew}>
              {t("New issue", "새 이슈")}
            </Button>
          )}
          <Button variant="ghost" size="icon-sm" asChild>
            <a
              href={settingsHref}
              aria-label={t("Room settings", "대화방 설정")}
            >
              <SlidersHorizontal aria-hidden />
            </a>
          </Button>
        </header>
        <Conversation {...conversation} label={t("Messages", "메시지")} />
      </section>
      {mounted &&
        (quick || (
          <Panel
            issues={issues}
            partial={issuesPartial}
            place={place}
            onNew={onNew}
            onClose={() => onPanel(false)}
          />
        ))}
    </main>
  );
}
