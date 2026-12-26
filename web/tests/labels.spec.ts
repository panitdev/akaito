import { expect, test } from "@playwright/test";
import {
  approvalState,
  departmentHue,
  initial,
  issueCardState,
  issueNumber,
  issueState,
  mentionParts,
  relativeTime,
  roleLabel,
  runState,
  runtimeLabel,
  statusLabel,
  type Status,
} from "../src/product/labels";
import type { Approval, Mention, RunStatus } from "../src/product/model";
import { now, sample } from "./sample";

test("department color depends on identity and initials use whole graphemes", () => {
  const ids = [0, 1, 2].map((n) => `79938bf2-3280-4cdb-a342-bac30000000${n}`);
  expect(ids.map(departmentHue)).toEqual([265, 165, 60]);
  expect(initial("민아")).toBe("민");
  expect(initial("A\u0301lpha")).toBe("A\u0301");
  expect(initial("👩‍💻 개발")).toBe("👩‍💻");
});

test("issue numbers follow the current department in any script", () => {
  const number = (department_name: string) =>
    issueNumber({ department_name, number: 14 });
  expect(number("Backend")).toBe("BA-14");
  expect(number("Web")).toBe("WEB-14");
  expect(number("WEB")).toBe("WEB-14");
  expect(number("서비스")).toBe("서비-14");
  expect(number("运维")).toBe("运维-14");
  expect(number("👩‍💻")).toBe("👩‍💻-14");
});

test("a live, stopping or unknown attempt stays visible even after an issue change", () => {
  const active: RunStatus[] = [
    "queued",
    "starting",
    "running",
    "waiting_approval",
    "canceling",
    "unknown",
  ];
  for (const status of active)
    expect(issueState({ status: "done", latest_run: { status } })).toBe(status);
  expect(issueState({ status: "in_progress", latest_run: null })).toBe(
    "in_progress",
  );
  expect(issueState({ status: "open", latest_run: null })).toBe("open");
});

test("stopping work and canceling the issue are distinct", () => {
  const stopped = { status: "canceled" } as const;
  expect(runState(stopped.status)).toBe("stopped");
  expect(issueState({ status: "in_progress", latest_run: stopped })).toBe(
    "stopped",
  );
  expect(issueState({ status: "canceled", latest_run: stopped })).toBe(
    "canceled",
  );
  expect(
    issueState({ status: "in_review", latest_run: { status: "succeeded" } }),
  ).toBe("in_review");
  for (const status of ["failed", "interrupted", "succeeded"] as const)
    expect(issueState({ status: "in_progress", latest_run: { status } })).toBe(
      status,
    );
});

const complete = {
  loading: false,
  error: null,
  partial: {
    departments: false,
    issues: false,
    machines: false,
    approvals: false,
    repositories: false,
  },
  approvals: [],
};

test("only a healthy, complete pending list can establish a missing request", () => {
  const { issues, approvals } = sample();
  const [request] = approvals;
  const issue = issues.find((row) => row.issue.id === request.issue_id)!.issue;
  expect(issueState(issue, { ...complete, approvals })).toBe(
    "waiting_approval",
  );
  expect(issueState(issue, complete)).toBe("waiting_machine");
  expect(
    issueState(issue, {
      ...complete,
      approvals: [{ ...request, run_id: crypto.randomUUID() }],
    }),
  ).toBe("waiting_machine");
  for (const index of [
    undefined,
    { ...complete, loading: true },
    { ...complete, error: "stale" },
    { ...complete, partial: { ...complete.partial, approvals: true } },
  ])
    expect(issueState(issue, index)).toBe("waiting_approval");
});

test("approval history distinguishes a decision from an unanswered request on this run", () => {
  const { issues, approvals } = sample();
  const [request] = approvals;
  const run = issues.find((row) => row.issue.id === request.issue_id)!.issue
    .latest_run!;
  function display(
    history: Approval[],
    pending: Approval[],
    error: string | null = null,
  ) {
    return approvalState(
      run,
      request.issue_id,
      { approvals: history, error },
      { ...complete, approvals: pending },
      now,
    );
  }
  expect(display(approvals, [])).toBe("waiting_approval");
  expect(display([{ ...request, expires_at: now }], [])).toBe(
    "waiting_machine",
  );
  expect(display(approvals, [], "stale")).toBe("waiting_machine");
  const next = { ...request, id: crypto.randomUUID() };
  for (const decision of ["allow_once", "deny", "expired"] as const) {
    const saved = { ...request, decision, decided_at: now };
    expect(display([saved], approvals)).toBe("waiting_machine");
    expect(display([{ ...saved, responded_at: now }], approvals)).toBe(
      "waiting_machine",
    );
    expect(display([saved], approvals, "stale")).toBe("waiting_machine");
    expect(display([saved], [next], "stale")).toBe("waiting_approval");
    expect(display([saved], [next, request])).toBe("waiting_approval");
    expect(display([saved, next], [])).toBe("waiting_approval");
    for (const field of [
      "run_id",
      "actor_id",
      "department_id",
      "issue_id",
    ] as const) {
      expect(
        display([{ ...saved, [field]: crypto.randomUUID() }], approvals),
      ).toBe("waiting_approval");
      expect(
        display([saved], [{ ...next, [field]: crypto.randomUUID() }], "stale"),
      ).toBe("waiting_machine");
    }
    expect(
      approvalState(
        { ...run, status: "canceling" },
        request.issue_id,
        { approvals: [saved], error: null },
        complete,
        now,
      ),
    ).toBeUndefined();
  }
});

test("a receipt from this attempt remains evidence when both approval reads fail", () => {
  const { issues, approvals } = sample();
  const [request] = approvals;
  const run = issues.find((row) => row.issue.id === request.issue_id)!.issue
    .latest_run!;
  const stale = { ...complete, approvals, error: "stale" };
  expect(approvalState(run, request.issue_id, stale, stale, now)).toBe(
    "waiting_approval",
  );
  const saved = { ...request, decision: "deny" as const, decided_at: now };
  expect(
    approvalState(
      run,
      request.issue_id,
      { ...stale, approvals: [saved] },
      stale,
      now,
    ),
  ).toBe("waiting_machine");
});

test("chat and board hints require the matching command and a full department queue", () => {
  const { issues, approvals, departments } = sample();
  const [request] = approvals;
  const issue = issues.find((row) => row.issue.id === request.issue_id)!.issue;
  const queued = issues.find(
    (row) => row.issue.latest_run?.status === "queued",
  )!.issue;
  const index = {
    ...complete,
    approvals,
    departments: departments.map((d) => d.department),
  };
  expect(issueCardState(issue, index, undefined, "en")).toEqual({
    status: "waiting_approval",
    hint: "Wants to run a command",
  });
  expect(issueCardState(issue, index, undefined, "ko").hint).toBe(
    "명령 실행 요청",
  );
  for (const other of [
    { ...request, kind: "file" },
    { ...request, actor_id: crypto.randomUUID() },
    { ...request, issue_id: crypto.randomUUID() },
  ])
    expect(
      issueCardState(issue, { ...index, approvals: [other] }).hint,
    ).toBeUndefined();
  expect(issueCardState(issue, { ...index, approvals: [] })).toEqual({
    status: "waiting_machine",
    hint: undefined,
  });
  expect(
    issueCardState(issue, { ...index, error: "stale" }).hint,
  ).toBeUndefined();
  expect(issueCardState(queued, index, undefined, "en").hint).toBe(
    "Starts when a slot is free",
  );
  expect(issueCardState(queued, index, undefined, "ko").hint).toBe(
    "실행 자리가 나면 시작",
  );
  index.departments[0].active_runs = 1;
  expect(issueCardState(queued, index).hint).toBeUndefined();
});

test("all issue and attempt states have distinct text in each language", () => {
  const states: Status[] = [
    "open",
    "in_progress",
    "in_review",
    "done",
    "canceled",
    "queued",
    "starting",
    "running",
    "waiting_approval",
    "waiting_machine",
    "canceling",
    "succeeded",
    "failed",
    "stopped",
    "interrupted",
    "unknown",
  ];
  for (const lang of ["en", "ko"] as const) {
    const labels = states.map((state) => statusLabel(state, lang));
    expect(new Set(labels).size).toBe(states.length);
    for (const label of labels)
      expect(label).toMatch(lang === "ko" ? /[가-힣]/u : /[A-Za-z]/);
  }
  expect(statusLabel("canceling", "en")).toBe("Stopping");
  expect(roleLabel("worker", "Backend", "en")).toBe("worker in Backend");
  expect(roleLabel("worker", "개발", "ko")).toBe("개발 작업자");
  expect(runtimeLabel("opencode")).toBe("OpenCode");
  expect(runtimeLabel("fake", "ko")).toBe("시뮬레이션");
});

test("relative times fit both a list and a thread", () => {
  const minute = 60_000;
  expect(relativeTime(minute, false, 0, "en")).toBe("now");
  expect(relativeTime(0, false, 2 * minute, "en")).toBe("2 min ago");
  expect(relativeTime(0, true, 2 * minute, "ko")).toBe("2분");
  expect(relativeTime(0, true, 90 * minute, "en")).toBe("1 h");
  expect(relativeTime(0, false, 90 * minute, "ko")).toBe("1시간 전");
  expect(relativeTime(0, true, 1440 * minute, "en")).toBe("Yesterday");
  expect(relativeTime(0, false, 2880 * minute, "ko")).toBe("2일 전");
});

test("yesterday depends on local midnight boundaries", () => {
  const now = new Date(2026, 0, 3, 0, 30).getTime();
  const yesterday = new Date(2026, 0, 2, 0, 30).getTime();
  const twoDatesAgo = new Date(2026, 0, 1, 23, 30).getTime();
  expect(relativeTime(yesterday, true, now, "en")).toBe("Yesterday");
  expect(relativeTime(yesterday, false, now, "ko")).toBe("어제");
  expect(relativeTime(twoDatesAgo, false, now, "en")).toBe("2 d ago");
  expect(relativeTime(twoDatesAgo, true, now, "ko")).toBe("2일");
});

function mention(start: number, end: number, name: string): Mention {
  return {
    start,
    end,
    name,
    kind: "department",
    actor_id: "79938bf2-3280-4cdb-a342-bac36ffabb7a",
  };
}

test("mentions replace Unicode scalar ranges with current names and preserve plain text", () => {
  const first = mention(2, 5, "한별");
  const second = mention(7, 13, "<b>새 이름</b>");
  expect(mentionParts('🦉 @개발, @"a b"!\n', [first, second])).toEqual([
    "🦉 ",
    first,
    ", ",
    second,
    "!\n",
  ]);
  expect(mentionParts("  @old  ", [])).toEqual(["  @old  "]);
});

test("invalid, overlapping and excess ranges cannot delete surrounding text", () => {
  const valid = mention(1, 3, "name");
  expect(
    mentionParts("!@a @b.", [
      mention(-1, 7, "x"),
      mention(0, 1, "x"),
      valid,
      mention(1, 6, "x"),
      mention(4, 100, "x"),
      mention(4, 5.5, "x"),
    ]),
  ).toEqual(["!", valid, " @b."]);
  const mentions = Array.from({ length: 65 }, (_, i) =>
    mention(i * 3, i * 3 + 2, "new"),
  );
  const result = mentionParts("@a ".repeat(65), mentions);
  expect(result.filter((part) => typeof part !== "string")).toHaveLength(64);
  expect(result.at(-1)).toBe(" @a ");
});
