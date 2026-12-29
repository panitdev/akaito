import { expect as baseExpect } from "@playwright/test";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type {
  DepartmentDetail,
  EventPage,
  IssueDetail,
  Machine,
  Outcome,
} from "../src/product/model";
import { git, test, type Owner } from "./daemon";
import { workspaceApi } from "./live";

const expect = baseExpect.configure({ timeout: 15_000 });
test.setTimeout(60_000);

const text = "Working on the draft.";
const started = [
  { seq: 1, event: { type: "turn_started" } },
  { seq: 2, event: { type: "text_delta", text } },
];

async function department(owner: Owner) {
  const api = workspaceApi(owner);
  const machines = async (): Promise<Machine[]> =>
    (await api("machines")).items;
  await expect.poll(machines).toMatchObject([
    {
      status: "online",
      runtimes: ["fake"],
      repositories: [{ name: "drafts" }],
    },
  ]);
  const [machine] = await machines();
  const { department_id } = await api("actions", {
    action: "create_department",
    settings: {
      name: "Backend",
      runtime: "fake",
      repository_id: machine.repositories[0].id,
    },
  });
  const initiated_by = { id: owner.workspace.actor_id, kind: "human" };
  const home = (): Promise<DepartmentDetail> =>
    api(`departments/${department_id}`);

  async function start(title: string) {
    const { issue_id } = await api("actions", {
      action: "create_issue",
      department_id,
      title,
      body: "",
    });
    const { run_id } = await api("actions", {
      action: "start_issue",
      issue_id,
    });
    const detail = (): Promise<IssueDetail> => api(`issues/${issue_id}`);
    const events = (): Promise<EventPage> => api(`runs/${run_id}/events`);
    const worker = (await detail()).issue.worker;
    expect(worker).toMatchObject({
      kind: "worker",
      name: expect.stringMatching(/\S/),
    });

    return {
      issue_id,
      run_id,
      worker,
      detail,
      events,
      notice: {
        kind: "notice",
        stream: "log",
        actor: { kind: "system" },
        initiated_by,
        linked_issue_id: issue_id,
        source_run_id: run_id,
      },
      async waitForText() {
        await expect
          .poll(events)
          .toMatchObject({ items: started, next_after: 2 });
        const running = await detail();
        expect(running.issue.latest_run).toMatchObject({
          id: run_id,
          actor: worker,
          status: "running",
          started_at: expect.any(Number),
        });
        return running;
      },
      async finished(status: Outcome, body: string) {
        await expect
          .poll(async () => (await detail()).issue.latest_run)
          .toMatchObject({ id: run_id, status });
        const final = await detail();
        expect(final.issue.worker).toEqual(worker);
        expect(final.thread.attempts.items).toMatchObject([
          {
            id: run_id,
            actor: worker,
            initiated_by,
            status,
            ended_at: expect.any(Number),
          },
        ]);
        expect(final.thread.messages.items).toMatchObject([
          {
            kind: "result",
            stream: "log",
            actor: worker,
            initiated_by,
            run_id,
            body,
          },
        ]);
        expect(
          final.thread.activity.items.filter(
            (a) => a.action === "run_finished",
          ),
        ).toMatchObject([{ run_id, actor: worker, after: status }]);
        return final;
      },
    };
  }

  return {
    api,
    start,
    home,
    machineIs: (status: "online" | "offline") =>
      expect.poll(machines).toMatchObject([{ id: machine.id, status }]),
  };
}

test.use({
  script: {
    worker: [
      [
        { type: "approval", summary: "Keep going?", timeout_ms: 90_000 },
        { type: "finish", outcome: "succeeded", result: "Approved draft" },
      ],
    ],
  },
});

test("a server restart preserves the pending approval and the same live attempt", async ({
  paired: { owner, restartServer },
}) => {
  const { api, start, machineIs, home } = await department(owner);
  const run = await start("Review the draft");
  await expect
    .poll(() => api("approvals"))
    .toMatchObject({
      items: [{ run_id: run.run_id, decision: null, summary: "Keep going?" }],
    });
  const [pending] = (await api("approvals")).items;
  const waiting = await run.detail();
  expect(waiting.thread.attempts.items).toMatchObject([
    { id: run.run_id, actor: run.worker, status: "waiting_approval" },
  ]);
  const history = await run.events();
  expect(history).toMatchObject({
    next_after: 3,
    items: [
      { seq: 1, event: { type: "turn_started" } },
      { seq: 2, event: { type: "tool_started" } },
      { seq: 3, event: { type: "request_pending", approval_id: pending.id } },
    ],
  });

  await restartServer();
  await machineIs("online");
  expect((await api("approvals")).items).toEqual([pending]);
  expect(await run.detail()).toEqual(waiting);
  expect(await run.events()).toEqual(history);

  const decision = `approvals/${pending.id}/decision`;
  const allow = { decision: "allow_once" };
  const granted = await api(decision, allow);
  expect(granted).toMatchObject({
    id: pending.id,
    decision: "allow_once",
    decided_by: owner.workspace.actor_id,
    decided_at: expect.any(Number),
  });
  await run.finished("succeeded", "Approved draft");
  const recorded = await api(decision, allow);
  expect(recorded).toEqual({
    ...granted,
    responded_at: expect.any(Number),
    allowed: true,
  });
  expect(await api(decision, { decision: "deny" }, 409)).toEqual({
    code: "idempotency_conflict",
  });
  expect((await api("approvals")).items).toEqual([]);
  expect((await api(`approvals?run_id=${run.run_id}`)).items).toEqual([
    recorded,
  ]);
  expect(await run.events()).toMatchObject({
    next_after: 5,
    items: [
      ...history.items,
      { seq: 4, event: { type: "tool_finished" } },
      { seq: 5, event: { type: "turn_finished", outcome: "succeeded" } },
    ],
  });
  expect((await home()).thread.messages.items).toMatchObject([run.notice]);
});

test.describe("a worker in a long step", () => {
  test.use({
    script: {
      worker: [
        [
          { type: "text", text },
          { type: "delay", ms: 120_000 },
          { type: "finish", outcome: "failed", result: "Unexpected finish" },
        ],
      ],
      continued_worker: [
        [{ type: "finish", outcome: "succeeded", result: "Continued draft" }],
      ],
    },
  });

  test("offline stops survive a server restart and wait for the same daemon", async ({
    paired: { owner, daemon, restartServer },
  }) => {
    const { api, start, machineIs, home } = await department(owner);
    const live = await start("Already running");
    const running = await live.waitForText();
    daemon.signal("SIGSTOP");
    const checkouts = () => git(daemon.repo, "worktree", "list", "--porcelain");
    const original = checkouts();
    // A fresh server discards the old connection while the daemon is suspended.
    await restartServer();
    await machineIs("offline");
    expect(await live.detail()).toEqual(running);
    await api("actions", { action: "stop_run", target_run_id: live.run_id });

    const queued = await start("Still queued");
    expect((await queued.detail()).issue.latest_run).toMatchObject({
      id: queued.run_id,
      status: "queued",
      started_at: null,
    });
    await api("actions", { action: "stop_run", target_run_id: queued.run_id });

    const expectStopping = async () => {
      await machineIs("offline");
      for (const run of [live, queued]) {
        const { thread } = await run.detail();
        expect(thread.attempts.items).toMatchObject([
          {
            id: run.run_id,
            actor: run.worker,
            status: "canceling",
            started_at:
              run === queued ? null : running.issue.latest_run!.started_at,
            ended_at: null,
          },
        ]);
        expect(thread.messages.items).toEqual([]);
      }
      expect(await live.events()).toMatchObject({
        items: started,
        next_after: 2,
      });
      expect(await queued.events()).toEqual({ items: [], next_after: 0 });
      expect((await home()).thread.messages.items).toEqual([]);
    };
    await expectStopping();
    await restartServer();
    await expectStopping();

    daemon.signal("SIGCONT");
    await machineIs("online");
    await live.finished("canceled", "Stopped. 중지했습니다.");
    const unlaunched = await queued.finished("canceled", "");
    expect(unlaunched.issue.latest_run?.started_at).toBeNull();
    expect(unlaunched.branch).toBeNull();
    expect(checkouts()).toBe(original);
    const stopped = { type: "turn_finished", outcome: "canceled" };
    expect(await live.events()).toMatchObject({
      items: [...started, { seq: 3, event: stopped }],
      next_after: 3,
    });
    expect(await queued.events()).toMatchObject({
      items: [{ seq: 1, event: stopped }],
      next_after: 1,
    });
    const notices = (await home()).thread.messages.items;
    expect(notices).toHaveLength(2);
    for (const run of [live, queued])
      expect(notices.find((m) => m.source_run_id === run.run_id)).toMatchObject(
        run.notice,
      );
  });

  test("a daemon crash interrupts once and retains work for an explicit Continue", async ({
    paired: { owner, daemon },
  }) => {
    const { api, start, machineIs, home } = await department(owner);
    const run = await start("Retain the draft");
    const { branch, repository } = await run.waitForText();
    expect(branch).toMatch(/^akaito\/[0-9a-f-]{36}$/);
    const checkout = join(
      daemon.data,
      "worktrees",
      branch!.slice("akaito/".length),
    );
    const file = join(checkout, "draft");
    // The fake has no write steps. Leave both kinds of work in its checkout.
    const base = git(daemon.repo, "rev-parse", "HEAD");
    await writeFile(file, "unmerged work");
    git(checkout, "commit", "-am", "Unmerged fixture work");
    const commit = git(checkout, "rev-parse", "HEAD");
    expect(commit).not.toBe(base);
    await writeFile(file, "dirty edit");

    await daemon.restart();
    const interrupted = await run.finished("interrupted", "");
    await machineIs("online");
    expect(interrupted.branch).toBe(branch);
    expect(interrupted.repository).toEqual(repository);
    expect(await run.events()).toMatchObject({
      next_after: 3,
      items: [
        ...started,
        { seq: 3, event: { type: "turn_finished", outcome: "interrupted" } },
      ],
    });
    const idle = await home();
    expect(idle.department.active_runs).toBe(0);
    expect(idle.thread.messages.items).toMatchObject([run.notice]);

    const next = await api("actions", {
      action: "start_issue",
      issue_id: run.issue_id,
    });
    expect(next.run_id).not.toBe(run.run_id);
    await expect
      .poll(async () => (await run.detail()).issue.latest_run)
      .toMatchObject({
        id: next.run_id,
        status: "succeeded",
        actor: run.worker,
      });
    const continued = await run.detail();
    expect(continued.branch).toBe(branch);
    expect(continued.repository).toEqual(repository);
    expect(continued.issue.worker).toEqual(run.worker);
    expect(await api(`runs/${next.run_id}/events`)).toMatchObject({
      next_after: 2,
      items: [
        { seq: 1, event: { type: "turn_started", history_lost: true } },
        { seq: 2, event: { type: "turn_finished", outcome: "succeeded" } },
      ],
    });
    expect(continued.thread.attempts.items).toMatchObject([
      ...interrupted.thread.attempts.items,
      { id: next.run_id, actor: run.worker, status: "succeeded" },
    ]);
    expect(continued.thread.messages.items).toMatchObject([
      ...interrupted.thread.messages.items,
      {
        kind: "result",
        stream: "log",
        actor: run.worker,
        run_id: next.run_id,
        body: "Continued draft",
      },
    ]);
    expect((await home()).thread.messages.items).toMatchObject([
      run.notice,
      { ...run.notice, source_run_id: next.run_id },
    ]);
    expect(git(checkout, "rev-parse", "HEAD")).toBe(commit);
    expect(git(checkout, "rev-list", "--count", "main..HEAD")).toBe("1\n");
    expect(git(daemon.repo, "rev-parse", "HEAD")).toBe(base);
    for (const [dir, head, contents] of [
      [checkout, branch, "dirty edit"],
      [daemon.repo, "main", "owner edit"],
    ] as const) {
      expect(await readFile(join(dir, "draft"), "utf8")).toBe(contents);
      expect(git(dir, "status", "--porcelain", "--branch")).toBe(
        `## ${head}\n M draft\n`,
      );
    }
  });
});
