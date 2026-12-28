import { ArrowLeft } from "lucide-react";
import { motion, useReducedMotion } from "framer-motion";
import { travel, quick, useMovingRow } from "./motion";
import { Button } from "@charlotte-ui/button";
import { Menu } from "lucide-react";
import type { CSSProperties, ReactNode } from "react";
import { language } from "../text";
import {
  departmentHue,
  initial,
  issueNumber,
  issueState,
  mentionParts,
  roleLabel,
  statusLabel,
  type Status,
} from "./labels";
import type { Actor, Issue, Mention } from "./model";
import { href } from "./routes";
import "./shared.css";

export function ActorMark({
  actor,
  small,
}: {
  actor: Pick<Actor, "kind" | "name" | "department_id">;
  small?: boolean;
}) {
  const hue = actor.department_id
    ? departmentHue(actor.department_id)
    : undefined;
  return (
    <span
      aria-hidden
      className={`mark ${actor.kind}${small ? " small" : ""}`}
      style={{ "--h": hue } as CSSProperties}
    >
      {initial(actor.name)}
    </span>
  );
}

const ring = <circle cx="8" cy="8" r="5.5" />;
const glyph: Record<Status, ReactNode> = {
  open: ring,
  in_progress: (
    <>
      {ring}
      <path d="M8 5v3l2 1" />
    </>
  ),
  in_review: (
    <>
      {ring}
      <circle cx="8" cy="8" r="1.5" />
    </>
  ),
  done: <path d="m3 8.5 3.2 3.2L13 5" />,
  canceled: (
    <>
      {ring}
      <path d="M4.1 11.9 11.9 4.1" />
    </>
  ),
  queued: <circle cx="8" cy="8" r="5.5" strokeDasharray="2.5 3" />,
  starting: <path d="m5 3 7 5-7 5z" />,
  running: <path d="M1.5 9.5C3 3.5 6 3.5 8 8s5 4.5 6.5-1.5" />,
  waiting_approval: <path d="M8 2.5v6M8 12.5v.1" />,
  waiting_machine: (
    <>
      <rect x="2" y="3" width="12" height="8" rx="1.5" />
      <path d="M6 14h4" />
    </>
  ),
  canceling: (
    <>
      {ring}
      <path d="M6.5 6.5h3v3h-3z" />
    </>
  ),
  succeeded: (
    <>
      {ring}
      <path d="m5.3 8 1.8 1.9 3.6-3.7" />
    </>
  ),
  failed: <path d="m4 4 8 8M4 12l8-8" />,
  stopped: <rect x="3.5" y="3.5" width="9" height="9" rx="1.5" />,
  interrupted: <path d="M5.5 3v10m5-10v10" />,
  unknown: <path d="M5 5a3 3 0 1 1 4.5 2.6Q8 8.4 8 9.5M8 13v.1" />,
};

export function StatusGlyph({
  status,
  decorative,
}: {
  status: Status;
  decorative?: boolean;
}) {
  const reduce = useReducedMotion();
  return (
    <svg
      className="st"
      data-status={status}
      viewBox="0 0 16 16"
      aria-hidden={decorative}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : statusLabel(status)}
    >
      <motion.g
        key={status}
        initial={reduce ? false : { opacity: 0 }}
        animate={{ opacity: 1 }}
        transition={quick}
      >
        {glyph[status]}
      </motion.g>
    </svg>
  );
}

export function MentionText({
  body,
  mentions,
}: {
  body: string;
  mentions: Mention[];
}) {
  return mentionParts(body, mentions).map((part) =>
    typeof part === "string" ? (
      part
    ) : (
      <bdi className="mention" key={part.start}>
        @{part.name}
      </bdi>
    ),
  );
}

export function IssueCard({
  workspaceId,
  issue,
  current,
  hint,
  board = false,
  status = issueState(issue),
}: {
  workspaceId: string;
  issue: Issue;
  current?: boolean;
  hint?: ReactNode;
  board?: boolean;
  status?: Status;
}) {
  const { worker, department_id, department_name, opened_by, initiated_by } =
    issue;
  const ko = language === "ko";
  const row = useMovingRow(board ? status : undefined);
  return (
    <motion.a
      ref={row}
      layout={board ? "position" : false}
      transition={travel}
      className="issue"
      href={href(workspaceId, {
        kind: "issue",
        departmentId: department_id,
        issueId: issue.id,
      })}
      aria-current={current || undefined}
    >
      <StatusGlyph status={status} decorative={!hint} />
      <bdi className="issue-title">{issue.title}</bdi>
      <span className="meta">
        <bdi className="sr-only">{issueNumber(issue)}</bdi>
        {worker ? (
          <>
            <span className="assignee">
              <bdi>{worker.name}</bdi>
            </span>
            <span className="sr-only">
              {roleLabel(worker.kind, department_name)}
            </span>
          </>
        ) : (
          <span className="sr-only">
            <bdi>{department_name}</bdi> · {ko ? "작업자 없음" : "No worker"}
          </span>
        )}
        <span className="cut">
          {worker && "· "}
          {hint || statusLabel(status)}
        </span>
      </span>
      <span className="sr-only">
        {ko ? "작성자 " : "Opened by "}
        <bdi>{opened_by.name}</bdi> ·{" "}
        {roleLabel(opened_by.kind, department_name)}
        {initiated_by.id !== opened_by.id && (
          <>
            {ko ? " · 요청자 " : " for "}
            <bdi>{initiated_by.name}</bdi>
          </>
        )}
      </span>
    </motion.a>
  );
}

export function MenuButton({ onMenu }: { onMenu: () => void }) {
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon"
      className="only-small"
      aria-label={language === "ko" ? "탐색 메뉴 열기" : "Open navigation"}
      onClick={onMenu}
    >
      <Menu aria-hidden />
    </Button>
  );
}

export function Page({
  back,
  title,
  onMenu,
  actions,
  children,
}: {
  back?: string;
  title: ReactNode;
  onMenu: () => void;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <main>
      <motion.div layoutScroll className="scroll">
        <div className="page">
          <header className="head">
            {back ? (
              <Button variant="ghost" size="icon" asChild>
                <a href={back} aria-label={language === "ko" ? "뒤로" : "Back"}>
                  <ArrowLeft aria-hidden />
                </a>
              </Button>
            ) : (
              <MenuButton onMenu={onMenu} />
            )}
            <h2 className="grow">{title}</h2>
            {actions}
          </header>
          {children}
        </div>
      </motion.div>
    </main>
  );
}
