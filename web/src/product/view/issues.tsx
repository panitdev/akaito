import { Button } from "@charlotte-ui/button";
import { motion } from "framer-motion";
import { ChevronLeft, ChevronRight, Plus } from "lucide-react";
import { Loading, Problem } from "../../feedback";
import { text } from "../../text";
import { travel } from "../motion";
import { StatusGlyph } from "../shared";
import { Conditions, Earlier } from "./conversation";
import { Answer, Avatar, role, Says, Segments, t, Time } from "./parts";
import type { IssueItem, IssuesPageProps } from "./types";
import "./view.css";

type Waiting = IssuesPageProps["waiting"][number];

function Ask({
  item,
  onReply,
}: {
  item: Waiting;
  onReply: IssuesPageProps["onReply"];
}) {
  const { from, issue } = item;
  return (
    <article className="v-ask" data-item={item.id}>
      <header className="v-line">
        {from && <Avatar person={from} size={40} />}
        <span className="v-two">
          <span className="v-quiet v-cut">
            {from && (
              <>
                <b>
                  <bdi>{from.name}</bdi>
                </b>
                <span className="sr-only"> {role(from)}</span>{" "}
              </>
            )}
            <Time at={item.at} short />
          </span>
          <a className="v-quiet v-cut" href={item.href}>
            {issue
              ? `#${issue.number} ${issue.title}`
              : t("Open the conversation", "대화 열기")}
          </a>
        </span>
      </header>
      {item.loading ? (
        <Loading>{t("Loading request…", "요청 불러오는 중…")}</Loading>
      ) : (
        !!item.says.length && (
          <p>
            <Says parts={item.says} />
          </p>
        )
      )}
      {item.code && (
        <pre className="v-code" tabIndex={0}>
          <code>{item.code}</code>
        </pre>
      )}
      {item.problem && <Problem>{item.problem}</Problem>}
      {item.onRetry && (
        <Button variant="outline" size="sm" onClick={item.onRetry}>
          {text.retry}
        </Button>
      )}
      <Answer
        replies={item.replies}
        feedback={item.feedback}
        gap={12}
        onReply={(reply) => onReply(item.id, reply)}
      />
    </article>
  );
}

function Row({ issue, room }: { issue: IssueItem; room: boolean }) {
  return (
    <motion.a
      layout="position"
      transition={travel}
      className="v-row"
      href={issue.href}
      aria-current={issue.current || undefined}
    >
      <StatusGlyph status={issue.status} />
      <span className="v-quiet v-number">#{issue.number}</span>
      <bdi className="v-name v-cut">{issue.title}</bdi>
      <span className="v-quiet v-cut v-now">{issue.state}</span>
      {room && (
        <span className="v-quiet v-cut v-where">
          <bdi>{issue.departmentName}</bdi>
        </span>
      )}
      {issue.worker ? (
        <Avatar person={issue.worker} size={26} />
      ) : (
        <span aria-hidden />
      )}
    </motion.a>
  );
}

// What needs you first, then every issue.
export function IssuesPage({
  loading,
  problem,
  onRetry,
  earlier,
  notices,
  onNotice,
  issuesPartial,
  waitingPartial,
  waiting,
  waitingPage: page,
  groupBy,
  onGroupBy,
  groups,
  onReply,
  onNew,
}: IssuesPageProps) {
  const shown = groups.filter((group) => group.items.length);
  const idle = !loading && !problem;
  return (
    <main className="v-issues">
      <header className="v-bar">
        <h1>{t("Issues", "이슈")}</h1>
        <Button variant="outline" size="sm" onClick={onNew}>
          <Plus aria-hidden />
          {t("New issue", "새 이슈")}
        </Button>
      </header>
      <motion.div layoutScroll className="v-scroll">
        <div className="v-column">
          <Conditions
            notices={notices}
            onNotice={onNotice}
            problem={problem}
            onRetry={onRetry}
          />
          {loading && !waiting.length && !shown.length && (
            <Loading>{t("Loading issues…", "이슈 불러오는 중…")}</Loading>
          )}
          {(idle || !!waiting.length) && (
            <section>
              <header className="v-line">
                <h2>{t("Needs you", "확인 필요")}</h2>
                {page && page.total > 1 && (
                  <span className="v-pages v-quiet">
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label={t("Previous page", "이전 페이지")}
                      disabled={page.current <= 1}
                      onClick={() => page.onChange(page.current - 1)}
                    >
                      <ChevronLeft aria-hidden />
                    </Button>
                    {page.current} / {page.total}
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label={t("Next page", "다음 페이지")}
                      disabled={page.current >= page.total}
                      onClick={() => page.onChange(page.current + 1)}
                    >
                      <ChevronRight aria-hidden />
                    </Button>
                  </span>
                )}
              </header>
              {waiting.length ? (
                <div className="v-asks">
                  {waiting.map((item) => (
                    <Ask key={item.id} item={item} onReply={onReply} />
                  ))}
                </div>
              ) : (
                !waitingPartial && (
                  <p className="v-quiet">
                    {t("Nothing needs you now.", "지금 확인할 일이 없습니다.")}
                  </p>
                )
              )}
              {waitingPartial && (
                <p className="v-quiet">
                  {t(
                    "There may be more. Some requests did not load.",
                    "일부 요청을 불러오지 못해 더 있을 수 있습니다.",
                  )}
                </p>
              )}
            </section>
          )}
          {(idle || !!shown.length) && (
            <section>
              <header className="v-line">
                <h2>{t("All issues", "모든 이슈")}</h2>
                <Segments
                  label={t("Group by", "묶어 보기")}
                  items={(["state", "room"] as const).map((by) => ({
                    id: by,
                    on: groupBy === by,
                    label:
                      by === "state" ? t("State", "상태") : t("Room", "대화방"),
                    onSelect: () => onGroupBy(by),
                  }))}
                />
              </header>
              {/* One list, so a row that changes its group stays the same row. */}
              {!!shown.length && (
                <div className="v-groups">
                  {shown.flatMap((group) => [
                    <motion.h3
                      layout="position"
                      transition={travel}
                      key={"group-" + group.id}
                    >
                      <bdi>{group.label}</bdi> {group.items.length}
                    </motion.h3>,
                    ...group.items.map((issue) => (
                      <Row
                        key={issue.id}
                        issue={issue}
                        room={groupBy === "state"}
                      />
                    )),
                  ])}
                </div>
              )}
              {!shown.length && (
                <p className="v-quiet">
                  {t("No issues yet.", "아직 이슈가 없습니다.")}
                </p>
              )}
              {issuesPartial && (
                <p className="v-quiet">
                  {t(
                    "Only recent issues are listed.",
                    "최근 이슈만 표시합니다.",
                  )}
                </p>
              )}
              <Earlier pages={earlier} />
            </section>
          )}
        </div>
      </motion.div>
    </main>
  );
}
