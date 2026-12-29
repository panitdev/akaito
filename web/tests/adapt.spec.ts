import { expect, test } from "@playwright/test";
import {
  adaptIssue,
  adaptRoom,
  adaptWaiting,
  groupIssues,
} from "../src/product/adapt";
import type { Message, RunStatus } from "../src/product/model";
import { parseHash } from "../src/product/routes";
import { ids, now, sample } from "./sample";

function fixture() {
  const {
    account,
    departments,
    issues,
    machines,
    events,
    approvals,
    exchange,
  } = sample();
  const index = {
    workspace: account.workspaces[0],
    departments: departments.map((d) => d.department),
    issues: issues.map((d) => d.issue),
    machines,
    approvals,
    loading: false,
    error: null,
    partial: {
      departments: false,
      issues: false,
      approvals: false,
      machines: false,
      repositories: false,
    },
  };
  const options = {
    now,
    lang: "en" as const,
    details: new Map(issues.map((d) => [d.issue.id, d])),
    homes: new Map(departments.map((d) => [d.department.id, d])),
    progress: new Map(
      [...events].map(([id, events]) => [
        id,
        {
          events,
          approvals: approvals.filter((a) => a.run_id === id),
          canSteer: false,
          historyLost: false,
        },
      ]),
    ),
  };
  const [, claim, work, , review] = issues;
  return {
    index,
    options,
    home: departments[0],
    claim,
    work,
    review,
    exchange,
  };
}

test("one grouping supplies the frame counts, filtered quick links and newest room change", () => {
  const { index, work } = fixture();
  const route = {
    kind: "issue",
    departmentId: ids.backend,
    issueId: work.issue.id,
    view: "quick",
  } as const;
  const { rooms, groups, needsYou } = groupIssues(index, { route, lang: "en" });
  expect(groups.map((g) => [g.id, g.items.map((i) => i.number)])).toEqual([
    ["needs_you", [14, 9]],
    ["working", [12, 6]],
    ["next", [15, 4]],
    ["done", [7]],
  ]);
  expect(needsYou).toBe(2);
  expect(rooms[0]).toMatchObject({
    current: true,
    needsYou: 2,
    at: index.issues[0].updated_at,
    preview: groups[2].items[0].state,
  });
  expect(rooms[0].issues.map((i) => i.number)).toEqual([14, 12, 9]);
  expect(
    parseHash(rooms[0].issues.find((i) => i.current)!.href)?.route,
  ).toEqual(route);
  expect(rooms[2]).toMatchObject({
    name: "Infrastructure",
    person: { name: "Atlas" },
    at: null,
    preview: null,
  });
  expect(
    groupIssues(index, { groupBy: "room" }).groups.map((g) => g.items.length),
  ).toEqual([5, 2]);
  expect(groupIssues(index, { lang: "ko" }).groups.map((g) => g.label)).toEqual(
    ["확인 필요", "작업 중", "다음", "완료"],
  );
});

test("run outcomes count once while still in progress and unknown work cannot restart", () => {
  const { index, options, work } = fixture();
  const issue = work.issue;
  const run = issue.latest_run!;
  index.issues = [issue];
  index.approvals = [];
  for (const status of [
    "failed",
    "interrupted",
    "unknown",
    "succeeded",
    "starting",
    "canceling",
    "canceled",
  ] as RunStatus[]) {
    run.status = status;
    run.ended_at = ["unknown", "starting", "canceling"].includes(status)
      ? null
      : now;
    const { needsYou, rooms, groups } = groupIssues(index);
    const needed = ["failed", "interrupted", "unknown", "succeeded"].includes(
      status,
    );
    expect(needsYou, status).toBe(Number(needed));
    expect(rooms[0].needsYou).toBe(needsYou);
    const group = groups.find((g) => g.items.length)!;
    expect(group.id).toBe(
      needed ? "needs_you" : status === "canceled" ? "next" : "working",
    );
    const waiting = adaptWaiting(index, options);
    expect(waiting).toHaveLength(needsYou);
    if (needed)
      expect(waiting[0].replies.map((r) => r.id)).toEqual(
        ["failed", "interrupted"].includes(status)
          ? ["continue", "open"]
          : ["open"],
      );
    if (status === "unknown")
      expect(adaptIssue(index, work, options).actions).toEqual([]);
  }
  issue.latest_run = null;
  expect(groupIssues(index).groups[2].items[0].status).toBe("in_progress");
});

test("approval absence only means waiting on a machine for a complete index", () => {
  const { index, options, claim, home } = fixture();
  const request = index.approvals[0];
  index.issues = [claim.issue];
  index.approvals = [];
  expect(groupIssues(index).groups[1].items[0].status).toBe("waiting_machine");
  index.partial.approvals = true;
  expect(groupIssues(index)).toMatchObject({
    needsYou: 1,
    needsYouPartial: true,
  });
  const run = home.thread.attempts.items[0];
  run.status = "waiting_approval";
  run.ended_at = null;
  index.approvals = [
    request,
    { ...request, id: "second" },
    {
      ...request,
      id: "home",
      issue_id: null,
      actor_id: run.actor.id,
      run_id: run.id,
    },
  ];
  expect(groupIssues(index).needsYou).toBe(2);
  const row = adaptWaiting(index, options).at(-1)!;
  expect(row).toMatchObject({
    issue: null,
    from: { kind: "coordinator" },
    code: request.summary,
  });
  expect(row.replies.map((r) => r.id)).toEqual(["allow_once", "deny"]);
  expect(adaptWaiting(index, { now }).at(-1)).toMatchObject({
    loading: true,
    replies: [],
  });
  index.partial.issues = true;
  index.issues = [];
  expect(groupIssues(index).needsYou).toBe(2);
  expect(adaptWaiting(index, options)[0].issue?.id).toBe(claim.issue.id);
});

test("approvals verify the run, actor, deadline and recorded decision", () => {
  const { index, options, claim } = fixture();
  const request = index.approvals[0];
  expect(adaptWaiting(index, options)[0]).toMatchObject({
    from: { name: "Juniper" },
    feedback: "Denied automatically in 24 min",
  });
  const expired = adaptWaiting(index, {
    ...options,
    now: request.expires_at,
  })[0];
  expect(expired.replies).toEqual([]);
  expect(expired.feedback).toContain("deadline");
  const bad = { ...index, approvals: [{ ...request, actor_id: ids.web }] };
  expect(adaptWaiting(bad, options)[0]).toMatchObject({
    problem: expect.any(String),
    replies: [],
  });
  const log = adaptIssue(index, claim, options).log;
  expect(log.items.filter((i) => i.id === request.id)).toHaveLength(1);
  expect(log.items.at(-1)).toMatchObject({
    code: request.summary,
    replies: [{ id: "allow_once" }, { id: "deny" }],
  });
  // A receipt can arrive before the pending index refreshes.
  options.progress.get(request.run_id)!.approvals = [
    { ...request, decision: "deny" },
  ];
  expect(adaptWaiting(index, options)[0]).toMatchObject({
    feedback: expect.stringContaining("You denied"),
    replies: [],
  });
  index.approvals = [];
  expect(adaptIssue(index, claim, options).log.items.at(-1)).toMatchObject({
    feedback: expect.stringContaining("You denied"),
    replies: [],
  });
});

test("room turns own their cards once, including when only the message page remains", () => {
  const { index, options, home, review, work } = fixture();
  home.thread.attempts.items = [];
  const room = adaptRoom(index, home, { ...options, currentId: work.issue.id });
  expect(room.place).toBe("desktop · on");
  expect(room.live).toBe("Tansy is working");
  expect(room.items[0]).toMatchObject({
    from: { name: "Mina" },
    to: [room.coordinator],
  });
  expect(room.items[0]).not.toHaveProperty("replies");
  expect(room.items[1]).toMatchObject({
    to: [],
    initiatedBy: { name: "Mina" },
    issues: [
      {
        number: 12,
        current: true,
        openedBy: room.coordinator,
        initiatedBy: { name: "Mina" },
      },
      { number: 14, current: false },
    ],
  });
  expect(room.items[3]).toMatchObject({ issues: [{ number: 15 }] });
  expect(room.items[4]).toMatchObject({
    source: { id: review.issue.id },
    from: { name: "Sorrel" },
    body: [review.thread.messages.items[0].body],
    replies: [{ id: "mark_done" }, { id: "open" }],
  });
  expect(room.items[5]).toMatchObject({
    source: { number: 14 },
    code: index.approvals[0].summary,
  });
  expect(room.items).toHaveLength(6);
  const message = {
    ...home.thread.messages.items[0],
    id: "new",
    delivery_run_id: null,
    delivery: "missed" as const,
  };
  home.thread.messages.items.push(message);
  expect(adaptRoom(index, home, options).items[5]).toMatchObject({
    delivery: expect.stringContaining("Not delivered"),
    replies: [{ id: "create_issue" }],
  });
  index.partial.issues = true;
  expect(adaptRoom(index, home, options).items[5]).not.toHaveProperty(
    "replies",
  );
});

test("streaming resets between turns and never copies progress, usage or model fields", () => {
  const { index, options, home, work } = fixture();
  home.department.coordinator_config = {
    provider: "openai",
    model: "hidden-model",
  };
  const run = work.issue.latest_run!;
  const progress = options.progress.get(run.id)!;
  progress.historyLost = true;
  progress.events.push(
    {
      seq: 11,
      created_at: now,
      event: { type: "text_delta", text: "discarded" },
    },
    {
      seq: 12,
      created_at: now,
      event: { type: "usage", input_tokens: 123456, output_tokens: 654321 },
    },
    {
      seq: 13,
      created_at: now,
      event: { type: "turn_started", can_steer: false, history_lost: true },
    },
    { seq: 14, created_at: now, event: { type: "text_delta", text: "Hello" } },
  );
  const page = adaptIssue(index, work, options);
  expect(page.log.items.at(-1)).toMatchObject({
    streaming: true,
    body: ["Hello"],
  });
  expect(page.log.notices[0].text).toContain("previous session");
  expect(
    JSON.stringify([page, adaptRoom(index, home, options), groupIssues(index)]),
  ).not.toMatch(
    /discarded|hidden-model|123456|654321|Reading the event journal|cargo test|\bEdit\b/,
  );
});

test("issue streams follow activity insertion order, count only comments and keep results in the log", () => {
  const { index, options, work, review } = fixture();
  const { thread, issue } = work;
  const original = thread.messages.items[0];
  const comment: Message = {
    ...original,
    id: "comment",
    stream: "comments",
    created_at: 1,
    delivery: "none",
    delivery_run_id: null,
  };
  const agent: Message = {
    ...comment,
    id: "agent",
    actor: issue.worker!,
    created_at: 0,
  };
  const log: Message = {
    ...original,
    id: "log",
    stream: "log",
    delivery: "queued",
  };
  thread.messages.items.push(comment, agent, log);
  const posted = thread.activity.items.at(-1)!;
  thread.activity.items.push(
    { ...posted, id: "1", after: comment.id },
    { ...posted, id: "2", action: "status_changed", after: "in_review" },
    { ...posted, id: "3", after: agent.id },
    { ...posted, id: "4", after: log.id },
    { ...posted, id: "5", action: "run_stopping" },
    { ...posted, id: "6", action: "machine_revoked" },
  );
  const page = adaptIssue(index, work, options);
  expect(page.comments).toBe(2);
  expect(
    page.activity.items.map((i) => (i.type === "event" ? i.kind : i.id)),
  ).toEqual(["created", "started", "comment", "status", "agent"]);
  expect(page.activity.items[1]).toMatchObject({
    text: expect.stringContaining("Tansy"),
  });
  expect(page.activity.items[3]).toMatchObject({ status: "in_review" });
  expect(
    page.log.items.map((i) => (i.type === "event" ? i.kind : i.id)),
  ).toEqual(["started", original.id, "log", "stopped", "other"]);
  expect(page.log.items[1]).toMatchObject({ to: [{ name: "Tansy" }] });
  expect(page.log.items[1]).not.toHaveProperty("delivery");
  expect(page.log.items[2]).toMatchObject({
    delivery: "Queued for the next turn",
  });
  const result = review.thread.messages.items[0];
  result.stream = "comments";
  const reviewed = adaptIssue(index, review, {
    ...options,
    from: { kind: "issues" },
    tab: "log",
  });
  expect(reviewed.comments).toBe(0);
  expect(reviewed.log.items.at(-1)).toMatchObject({
    id: result.id,
    body: [result.body],
    to: [],
  });
  expect(reviewed.log.items.at(-1)).not.toHaveProperty("replies");
  expect(parseHash(reviewed.closeHref)?.route.kind).toBe("issues");
  expect(parseHash(reviewed.logHref)?.route).toMatchObject({
    kind: "issue",
    view: "log",
  });
  expect(reviewed.quick.items).toBe(reviewed.log.items);
  expect(reviewed.quick.detailHref).toBe(reviewed.activityHref);
  expect(reviewed.title).toEqual({ value: review.issue.title });
  expect(reviewed.properties).toEqual({
    status: { value: "in_review" },
    priority: { value: "none" },
    labels: { value: [], known: [] },
    related: { items: [] },
    worker: reviewed.issue.worker,
    room: { name: "Backend", href: expect.any(String) },
    facts: [
      { label: "Repository", value: "orders-api" },
      { label: "Branch", value: review.branch },
      { label: "Machine", value: "desktop" },
    ],
  });
  expect(reviewed.actions.map((r) => r.id)).toEqual([
    "mark_done",
    "start",
    "start_fresh",
  ]);
  expect(reviewed.actions.at(-1)?.confirm?.body).toContain("Sorrel");
});

test("mentions keep scalar ranges, distinguish departments without adding recipients to a work log delivery", () => {
  const { index, options, work, home } = fixture();
  const message = work.thread.messages.items[0];
  const worker = work.issue.worker!;
  const lead = home.department.coordinator;
  message.body = "👋 @a @b @a @c";
  message.mentions = [
    {
      start: 2,
      end: 4,
      actor_id: worker.id,
      name: worker.name,
      kind: "worker",
    },
    {
      start: 5,
      end: 7,
      actor_id: lead.id,
      name: lead.name,
      kind: "coordinator",
    },
    {
      start: 8,
      end: 10,
      actor_id: worker.id,
      name: worker.name,
      kind: "worker",
    },
    { start: 11, end: 13, actor_id: lead.id, name: "개발", kind: "department" },
  ];
  message.delivery = "included";
  const page = adaptIssue(index, work, { ...options, lang: "ko" });
  expect(page.log.items[1]).toMatchObject({
    to: [{ id: worker.id }],
    body: [
      "👋 ",
      { mention: { name: "Tansy" } },
      " ",
      { mention: { name: "Backend" } },
      " ",
      { mention: { name: "Tansy" } },
      " ",
      { mention: { kind: "department", name: "개발" } },
    ],
  });
  expect(page.log.items[1]).not.toHaveProperty("delivery");
  expect(page.log.live).toContain("일하는 중");
  expect(page.properties.facts[0].label).toBe("저장소");
});

test("a message before the activity window keeps its original worker after replacement", () => {
  const { index, options, review, work } = fixture();
  const previous = review.issue.latest_run!;
  const input = {
    ...work.thread.messages.items[0],
    delivery_run_id: previous.id,
  };
  // Only the run_finished anchor survives for this older attempt.
  review.thread.messages.items.unshift(input);
  review.thread.activity.items = review.thread.activity.items.slice(-1);
  review.issue.worker = work.issue.worker;
  review.issue.latest_run = work.issue.latest_run;
  review.issue.status = "in_progress";
  const { log } = adaptIssue(index, review, options);
  expect(log.items).toHaveLength(2);
  expect(log.items[0]).toMatchObject({
    id: input.id,
    to: [{ name: "Sorrel" }],
  });
  expect(log.items[1]).toMatchObject({ from: { name: "Sorrel" } });
  expect(log.items[1]).not.toHaveProperty("replies");
  expect(log.live).toBe("Tansy is working");
});

test("a stale review cannot finish a newer run and a revoked machine cannot continue", () => {
  const { index, options, review, work } = fixture();
  options.details.set(review.issue.id, {
    ...review,
    issue: { ...review.issue, latest_run: work.issue.latest_run },
  });
  expect(
    adaptWaiting(index, options).find((r) => r.id === review.issue.id),
  ).toMatchObject({
    replies: [{ id: "mark_done", disabled: true }, { id: "open" }],
    says: ["Ready for your review"],
  });
  index.machines[0].status = "revoked";
  work.issue.latest_run!.status = "failed";
  work.issue.latest_run!.ended_at = now;
  expect(
    adaptWaiting(index, options)
      .find((r) => r.id === work.issue.id)
      ?.replies.map((r) => r.id),
  ).toEqual(["open"]);
  expect(adaptIssue(index, work, options).quick.actions).toEqual([]);
});

test("room wake-ups, offline machines and provider failures use localized text", () => {
  const { index, options, home } = fixture();
  const run = home.thread.attempts.items[0];
  run.status = "failed";
  home.thread.messages.items[1].body =
    "API key rejected. API 키가 거부되었습니다.";
  index.machines[0].status = "offline";
  home.pending_wakeup = {
    request_id: "pending",
    daemon_id: index.machines[0].id,
    ended_at: null,
    outcome: null,
    run_id: null,
  };
  const room = adaptRoom(index, home, { ...options, lang: "ko" });
  expect(room.place).toBe("desktop · 꺼짐");
  expect(room.notices.map((n) => n.id)).toEqual(["offline", "pending"]);
  expect(room.notices[1].action?.id).toBe("cancel_wakeup");
  expect(room.items[1]).toMatchObject({
    body: [expect.stringContaining("설정에서 키를 교체")],
    link: { label: "부서 설정" },
  });
  home.last_wakeup = {
    ...home.pending_wakeup,
    outcome: "fired",
    ended_at: now,
    run_id: run.id,
  };
  home.pending_wakeup = null;
  expect(adaptRoom(index, home, options).items[1]).toMatchObject({
    type: "event",
    kind: "started",
  });
});

test("a room folds across issues at the newest call, in server insertion order", () => {
  const { index, options, home, work, exchange } = fixture();
  const { question, forward, answer } = exchange();
  const calls = [answer, forward, question];
  const [asker, lead, other] = [
    question.sender,
    forward.sender,
    forward.target!,
  ];
  question.body = "🌐 @old can we retry?";
  question.mentions = [
    {
      start: 2,
      end: 6,
      kind: "coordinator",
      actor_id: lead.id,
      name: lead.name,
    },
  ];
  forward.created_at = answer.created_at;
  // A partial issue index cannot determine the source or the participants.
  index.issues = [];
  index.approvals = [];
  home.thread.messages.items.push(work.thread.messages.items.at(-1)!);
  const room = adaptRoom(index, home, { ...options, calls });
  const [prompt, result, followup, reply, notice] = home.thread.messages.items;
  const id = "exchange-" + answer.exchange_id;
  expect(room.items.map((i) => i.id)).toEqual([
    prompt.id,
    result.id,
    followup.id,
    id,
    reply.id,
    notice.id,
  ]);
  const link = (issueId: string) =>
    "#/" + index.workspace.id + "/home/" + ids.backend + "/issue/" + issueId;
  expect(room.items[3]).toEqual({
    id,
    type: "exchange",
    people: [asker, lead, other],
    summary: "Backend passed Tansy’s question to Juniper",
    lines: [
      {
        id: question.id,
        from: asker,
        to: lead,
        issue: { ...question.issue, href: link(question.issue.id) },
        body: ["🌐 ", { mention: lead }, " can we retry?"],
      },
      {
        id: forward.id,
        from: lead,
        to: other,
        issue: { ...forward.issue, href: link(forward.issue.id) },
        body: [forward.body],
      },
      {
        id: answer.id,
        from: lead,
        to: asker,
        issue: { ...answer.issue, href: link(answer.issue.id) },
        body: [answer.body],
      },
    ],
  });
  expect(
    adaptRoom(index, home, { ...options, calls, lang: "ko" }).items[3],
  ).toMatchObject({
    summary: "Tansy가 물어본 것을 Backend가 Juniper에게 전했어요",
  });
  expect(calls.map((c) => c.id)).toEqual([answer.id, forward.id, question.id]);
});

test("separate runs stay separate and ambiguous exchanges do not claim a forward", () => {
  const { index, options, home, exchange } = fixture();
  const { question, forward, answer } = exchange();
  const later = { ...answer, exchange_id: "later" };
  const other = {
    ...question,
    id: "another",
    sender: forward.target!,
    issue: forward.issue,
  };
  const folds = (calls: (typeof question)[]) =>
    adaptRoom(index, home, { ...options, calls }).items.filter(
      (i) => i.type === "exchange",
    );
  expect(folds([later, forward, question]).map((i) => i.summary)).toEqual([
    "Backend passed Tansy’s question to Juniper",
    "Backend messaged Tansy",
  ]);
  expect(folds([answer, question])[0].summary).toBe("Backend answered Tansy");
  expect(folds([answer, other, question])[0].summary).toBe(
    "Tansy · Backend · Juniper",
  );
  expect(
    folds([{ ...forward, target: null, state: "missed" }])[0],
  ).toMatchObject({
    people: [forward.sender],
    summary: "Missed call · Backend → No worker assigned #14",
  });
});

test("log and quick view show actual recipients, even when mentions and the current worker differ", () => {
  const { index, options, work, exchange } = fixture();
  const { question, forward, answer } = exchange();
  const reply = work.thread.messages.items.at(-1)!;
  reply.body = "@Juniper can help.";
  reply.mentions = [
    {
      start: 0,
      end: 8,
      name: "Juniper",
      actor_id: forward.target!.id,
      kind: "worker",
    },
  ];
  work.issue.worker = null;
  const { log, quick } = adaptIssue(index, work, options);
  for (const pane of [log, quick]) {
    expect(pane.items.filter((i) => i.type === "exchange")).toHaveLength(0);
    const rows = pane.items.filter((i) =>
      [question.message_id, answer.message_id].includes(i.id),
    );
    expect(rows).toMatchObject([
      { from: question.sender, to: [question.target] },
      { from: answer.sender, to: [answer.target] },
    ]);
    expect(rows[1]).not.toHaveProperty("delivery");
  }
  reply.addressed_to = [
    { actor: answer.target, state: "pending" },
    { actor: forward.target, state: "missed" },
  ];
  expect(adaptIssue(index, work, options).log.items.at(-1)).toMatchObject({
    to: [answer.target, forward.target],
    delivery: "Tansy · Pending delivery · Juniper · Missed call",
  });
  reply.addressed_to = [{ actor: null, state: "missed" }];
  expect(
    adaptIssue(index, work, { ...options, lang: "ko" }).log.items.at(-1),
  ).toMatchObject({ to: [], delivery: "미전달" });
  delete reply.addressed_to;
  expect(adaptIssue(index, work, options).log.items.at(-1)).toMatchObject({
    to: [],
  });
});

test("only consecutive title edits by the same actor fold, across identical timestamps", () => {
  const { index, options, work } = fixture();
  const events = work.thread.activity.items;
  const latest = events.at(-1)!;
  const human = latest.initiated_by;
  const edit = {
    ...latest,
    actor: human,
    action: "title_changed",
    run_id: null,
  };
  events.push(
    { ...edit, id: "first", after: "First" },
    { ...edit, id: "second", after: "Second" },
    {
      ...edit,
      id: "third",
      after: "Third",
      actor: { ...human, id: "another" },
    },
    { ...edit, id: "body", action: "body_changed", after: null },
    { ...edit, id: "last", after: "Last" },
  );
  const page = adaptIssue(index, work, options);
  expect(
    page.activity.items
      .filter((i) => i.type === "event" && i.kind === "edited")
      .map((i) => i.id),
  ).toEqual(["second", "third", "body", "last"]);
  expect(page.comments).toBe(0);
});

test("room delivery uses explicit recipients and never assumes delivery without a run", () => {
  const { index, options, home, exchange } = fixture();
  const { answer, question } = exchange();
  const message = home.thread.messages.items[0];
  message.delivery = "none";
  message.delivery_run_id = null;
  message.addressed_to = [{ actor: answer.target, state: "delivered" }];
  const row = () =>
    adaptRoom(index, home, options).items.find((i) => i.id === message.id);
  expect(row()).toMatchObject({ to: [answer.target] });
  expect(row()).not.toHaveProperty("delivery");
  message.addressed_to.push({ actor: question.target, state: "missed" });
  expect(row()).toMatchObject({
    to: [answer.target, question.target],
    delivery: "Backend · Missed call",
  });
  delete message.addressed_to;
  expect(row()).toMatchObject({ to: [] });
});

test("an owner's activity deliveries fold by message beside agent calls", () => {
  const { index, options, home, exchange } = fixture();
  const { question, answer } = exchange();
  const sender = {
    id: index.workspace.actor_id,
    name: "Mina",
    kind: "human" as const,
  };
  const owner = { ...question, sender, exchange_id: question.message_id };
  const second = { ...owner, id: "second", target: answer.target };
  const folds = adaptRoom(index, home, {
    ...options,
    calls: [answer, second, owner],
  }).items.filter((i) => i.type === "exchange");
  expect(folds).toMatchObject([
    {
      id: "exchange-" + owner.message_id,
      lines: [
        { from: sender, to: owner.target },
        { from: sender, to: second.target },
      ],
    },
    { id: "exchange-" + answer.exchange_id, lines: [{ from: answer.sender }] },
  ]);
});
