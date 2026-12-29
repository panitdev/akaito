import { Button } from "@charlotte-ui/button";
import { AnimatePresence, motion } from "framer-motion";
import { ChevronDown, ChevronLeft, Maximize2, X } from "lucide-react";
import {
  useEffect,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { Loading } from "../../feedback";
import { statusLabel } from "../labels";
import { travel } from "../motion";
import { StatusGlyph } from "../shared";
import { Activity, CommentFoot } from "./activity";
import { Conditions, Conversation } from "./conversation";
import { EditableText, PropertyList } from "./fields";
import { Avatar, Faces, Replies, Segments, t } from "./parts";
import type {
  IssuePageProps,
  LoadedIssuePageProps,
  LoadedQuickIssueProps,
  QuickIssueProps,
  UnloadedIssueProps,
} from "./types";
import "./view.css";

const wide = matchMedia("(min-width: 1181px)");
function useWide() {
  return useSyncExternalStore(
    (changed) => {
      wide.addEventListener("change", changed);
      return () => wide.removeEventListener("change", changed);
    },
    () => wide.matches,
  );
}

function Unloaded({ loading, problem, onRetry }: UnloadedIssueProps) {
  return (
    <div className="v-unloaded">
      {loading && !problem && (
        <Loading>{t("Loading issue…", "이슈 불러오는 중…")}</Loading>
      )}
      <Conditions problem={problem} onRetry={onRetry} />
    </div>
  );
}

function Quick({
  issue,
  people,
  actions,
  onAction,
  detailHref,
  closeHref,
  ...conversation
}: LoadedQuickIssueProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  // Opening an issue moves the reader to it, and says its name.
  useEffect(() => heading.current?.focus({ preventScroll: true }), []);
  return (
    <>
      <header className="v-quick-head">
        <div className="v-line">
          <span className="v-quiet">
            #{issue.number} · <bdi>{issue.departmentName}</bdi>
          </span>
          <Button variant="ghost" size="icon-sm" asChild>
            <a
              href={detailHref}
              aria-label={t("Open the full issue", "이슈 전체 보기")}
            >
              <Maximize2 aria-hidden />
            </a>
          </Button>
          <Close href={closeHref} />
        </div>
        <h2 ref={heading} tabIndex={-1}>
          <bdi>{issue.title}</bdi>
        </h2>
        <div className="v-state">
          <Faces people={people} size={26} />
          <StatusGlyph status={issue.status} />
          <span className="v-quiet">{issue.state}</span>
        </div>
        {!!actions.length && <Replies replies={actions} onReply={onAction} />}
      </header>
      <Conversation {...conversation} label={t("Work log", "작업 로그")} />
    </>
  );
}

function Close({ href }: { href: string }) {
  return (
    <Button variant="ghost" size="icon-sm" asChild>
      <a href={href} aria-label={t("Close issue", "이슈 닫기")}>
        <X aria-hidden />
      </a>
    </Button>
  );
}

// An issue beside its room: the work log, with the state and actions on top.
export function QuickIssue(props: QuickIssueProps) {
  return (
    <aside className="v-side v-quick" aria-label={t("Issue", "이슈")}>
      {props.issue ? (
        <Quick key={props.issue.id} {...props} />
      ) : (
        <>
          <header className="v-bar">
            <h2>{t("Issue", "이슈")}</h2>
            <Close href={props.closeHref} />
          </header>
          <Unloaded {...props} />
        </>
      )}
    </aside>
  );
}

// On a narrow screen the properties are one line that opens.
function FoldedProperties({
  properties,
}: Pick<LoadedIssuePageProps, "properties">) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const { status, worker } = properties;
  return (
    <div className="v-folded">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        <StatusGlyph status={status.value} decorative />
        {statusLabel(status.value)}
        {worker && (
          <>
            <Avatar person={worker} size={22} />
            <bdi className="v-cut">{worker.name}</bdi>
          </>
        )}
        <span className="v-more">
          {t("Properties", "속성")}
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
              <PropertyList properties={properties} />
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}

function Page({
  issue,
  title,
  description,
  properties,
  tab,
  activityHref,
  logHref,
  comments,
  activity,
  log,
  actions,
  onAction,
  closeHref,
}: LoadedIssuePageProps) {
  const beside = useWide();
  const { onRunDetails, ...conversation } = log;
  const onLog = tab === "log";
  return (
    <main className="v-page">
      <section className="v-main" aria-label={issue.title}>
        <header className="v-bar">
          <Back href={closeHref} />
          <span className="v-two">
            {onLog && (
              <h1 className="v-cut">
                <bdi>{issue.title}</bdi>
              </h1>
            )}
            <span className="v-quiet v-cut">
              #{issue.number} · <bdi>{issue.departmentName}</bdi>
            </span>
          </span>
          {onLog && onRunDetails && (
            <Button variant="ghost" size="sm" onClick={onRunDetails}>
              {t("Run details", "실행 정보")}
            </Button>
          )}
          <Segments
            label={t("Issue views", "이슈 보기")}
            items={[
              {
                id: "activity",
                on: !onLog,
                href: activityHref,
                label: (
                  <>
                    {t("Comments", "댓글")}
                    {comments > 0 && (
                      <span className="v-quiet">{comments}</span>
                    )}
                  </>
                ),
              },
              {
                id: "log",
                on: onLog,
                href: logHref,
                label: (
                  <>
                    {t("Work log", "작업 로그")}
                    {log.live && (
                      <span
                        role="img"
                        aria-label={log.live}
                        className="v-live-dot"
                      />
                    )}
                  </>
                ),
              },
            ]}
          />
        </header>
        {onLog ? (
          <>
            {!beside && !!actions.length && (
              <div className="v-strip">
                <Replies replies={actions} onReply={onAction} />
              </div>
            )}
            <Conversation
              {...conversation}
              label={t("Work log", "작업 로그")}
            />
          </>
        ) : (
          <>
            <div className="v-scroll">
              <div className="v-column">
                <h1 className="v-title">
                  <EditableText field={title} label={t("Title", "제목")} />
                </h1>
                {!beside && !!actions.length && (
                  <Replies replies={actions} onReply={onAction} />
                )}
                {!beside && <FoldedProperties properties={properties} />}
                <div className="v-description">
                  <EditableText
                    field={description}
                    label={t("Description", "설명")}
                    placeholder={t("Add a description", "설명 쓰기")}
                    multiline
                  />
                </div>
                <Activity {...activity} />
              </div>
            </div>
            <CommentFoot {...activity} />
          </>
        )}
      </section>
      {beside && (
        <aside
          className="v-beside"
          aria-label={t("Issue properties", "이슈 속성")}
        >
          {!!actions.length && <Replies replies={actions} onReply={onAction} />}
          <PropertyList properties={properties} />
        </aside>
      )}
    </main>
  );
}

function Back({ href }: { href: string }) {
  return (
    <Button variant="ghost" size="icon-sm" asChild>
      <a href={href} aria-label={t("Back", "뒤로")}>
        <ChevronLeft aria-hidden />
      </a>
    </Button>
  );
}

export function IssuePage(props: IssuePageProps) {
  if (props.issue) return <Page key={props.issue.id} {...props} />;
  return (
    <main className="v-page">
      <section className="v-main">
        <header className="v-bar">
          <Back href={props.closeHref} />
          <h1>{t("Issue", "이슈")}</h1>
        </header>
        <Unloaded {...props} />
      </section>
    </main>
  );
}
