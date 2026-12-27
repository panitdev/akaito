import { expect as baseExpect } from "@playwright/test";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import type {
  Approval,
  DepartmentDetail,
  IssueDetail,
} from "../src/product/model";
import { href } from "../src/product/routes";
import { git, test } from "./daemon";
import { submit, workspaceApi } from "./live";

const expect = baseExpect.configure({ timeout: 15_000 });
const title = "Handle a delayed reconnect";
const opened = "I opened an issue and started a worker.";
const reply = "I can follow up here.";
const question = "Continue with the replay test?";
const stream = "Waiting on the simulated connection.";
const result = "Handled reconnects without restarting the job.";

test.use({
  script: {
    cancel_delay_ms: 4_000,
    coordinator: [
      [
        { type: "create_issue", title, body: "Replay unacknowledged events." },
        { type: "start_issue" },
        { type: "finish", outcome: "succeeded", result: opened },
      ],
    ],
    continued_coordinator: [
      [{ type: "finish", outcome: "succeeded", result: reply }],
    ],
    worker: [
      [
        {
          type: "progress",
          summary: "Read the task",
          update: "Checking event order",
          result: "Replay case identified",
        },
        { type: "approval", summary: question, timeout_ms: 90_000 },
        { type: "text", text: stream },
        // Keep the worker live until the owner interrupts it.
        { type: "delay", ms: 90_000 },
        { type: "finish", outcome: "failed", result: "No stop received." },
      ],
    ],
    continued_worker: [
      [
        { type: "request_review" },
        { type: "finish", outcome: "succeeded", result },
      ],
    ],
  },
});
test.setTimeout(60_000);

test("chat stays available through worker approval, stop, continuation and review", async ({
  paired: { owner, daemon },
}, info) => {
  const { page, workspace } = owner;
  const api = workspaceApi(owner);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.getByRole("link", { name: "Open workspace" }).click();
  await page.getByRole("link", { name: "Create", exact: true }).click();
  await expect(page.getByLabel("Agent")).toHaveText("Simulation");
  await page.getByLabel("Department name").fill("Backend");
  await page.getByLabel("Issues running at once").fill("1");
  await page.getByRole("button", { name: "Create department" }).click();

  const chat = page.getByRole("region", { name: "Chat with Backend" });
  const pane = page.getByRole("region", { name: /^Issue / });
  const button = (name: string) =>
    pane.getByRole("button", { name, exact: true });
  await submit(page, "Message Backend", "Check the reconnect code.");
  await expect(chat.getByText(opened)).toBeVisible();
  await chat.getByRole("link", { name: title }).click();
  await expect(pane.getByRole("heading", { name: title })).toBeVisible();
  const approval = pane.getByRole("group", { name: /requested approval/ });
  await expect(approval).toContainText(question);
  const pending: Approval = (await api("approvals")).items[0];
  expect(pending).toMatchObject({
    decision: null,
    decided_by: null,
    allowed: null,
  });
  const detail = (): Promise<IssueDetail> => api(`issues/${pending.issue_id}`);
  const { issue } = await detail();
  const worker = issue.worker!;
  const human = { id: workspace.actor_id, kind: "human" };
  expect(issue.opened_by).toMatchObject({
    name: "Backend",
    kind: "coordinator",
  });
  expect(worker).toMatchObject({ kind: "worker", id: pending.actor_id });
  await expect(pane).toContainText(
    `Backend started this and assigned ${worker.name}`,
  );
  await expect(pane).toContainText(
    `worker in Backend · for ${owner.account.name}`,
  );
  await expect(approval).toContainText(worker.name);

  const progress = pane.getByText("Replay case identified");
  const summary = pane.locator("summary");
  await expect(progress).toBeVisible();
  await summary.press("Enter");
  await expect(progress).toBeHidden();
  await expect(button("Allow once")).toBeEnabled();
  await summary.press("Enter");
  await expect(progress).toBeVisible();

  await expect(
    pane.getByText("Comments queue until work resumes."),
  ).toBeVisible();
  const comment = "Reproduce with two tabs.";
  await submit(page, "Comment, or @ someone", comment);
  await expect(pane.getByText(comment)).toBeVisible();
  await expect(pane.getByText("Queued for the next turn")).toBeVisible();
  const waiting = await detail();
  expect(waiting.issue.latest_run).toMatchObject({
    id: pending.run_id,
    status: "waiting_approval",
  });
  expect(waiting.thread.messages.items).toMatchObject([
    {
      actor: human,
      body: comment,
      delivery: "queued",
      delivery_run_id: pending.run_id,
    },
  ]);
  await page.screenshot({ path: info.outputPath("approval.png") });

  await button("Allow once").click();
  await expect(pane.locator("details").getByText(stream)).toBeVisible();
  await expect(approval).toContainText(
    "You allowed this once. The machine allowed it.",
  );
  expect((await api(`approvals?run_id=${pending.run_id}`)).items).toMatchObject(
    [
      {
        id: pending.id,
        decision: "allow_once",
        decided_by: human.id,
        allowed: true,
      },
    ],
  );

  // The worker occupies the department's only issue slot throughout this chat.
  const departmentId = issue.department_id;
  const home = (): Promise<DepartmentDetail> =>
    api(`departments/${departmentId}`);
  expect((await home()).department).toMatchObject({
    run_limit: 1,
    active_runs: 1,
  });
  await submit(page, "Message Backend", "Can I follow up here?");
  await expect(chat.getByText(reply)).toBeVisible();
  expect((await detail()).issue.latest_run).toMatchObject({
    id: pending.run_id,
    status: "running",
    ended_at: null,
  });

  await button("Stop").click();
  // Wait for the persisted stop request as well as the local button state.
  await expect(pane).toContainText(
    `${owner.account.name} requested a stop for ${worker.name}`,
  );
  await expect(button("Stopping")).toBeDisabled();
  await expect(button("Continue")).toBeHidden();
  expect((await detail()).issue.latest_run).toMatchObject({
    id: pending.run_id,
    status: "canceling",
    ended_at: null,
  });
  await expect(button("Continue")).toBeEnabled();
  await expect(summary).toContainText("Stopped");
  await expect(
    pane.getByText("Not delivered. Continue the work to pass it on."),
  ).toBeVisible();
  expect((await detail()).issue.latest_run?.status).toBe("canceled");

  const historyLoss = pane.getByText(/previous session couldn’t resume/);
  await expect(historyLoss).toBeHidden();
  await button("Continue").press("Enter");
  await expect(pane.getByText(result)).toBeVisible();
  await expect(historyLoss).toBeVisible();
  await expect(pane.getByText("Passed on with the next run")).toBeVisible();
  await expect(button("In review")).toBeVisible();
  await expect(pane).toContainText(
    `${worker.name} changed status to In review`,
  );
  const reviewed = await detail();
  expect(reviewed.issue.worker).toEqual(worker);
  expect(reviewed.thread.attempts.items).toMatchObject([
    {
      id: pending.run_id,
      actor: worker,
      status: "canceled",
      initiated_by: human,
    },
    { actor: worker, status: "succeeded", initiated_by: human },
  ]);
  const resumed = reviewed.thread.attempts.items[1];
  expect(resumed.id).not.toBe(pending.run_id);
  expect(reviewed.thread.messages.items.at(-1)).toMatchObject({
    actor: worker,
    kind: "result",
    run_id: resumed.id,
    body: result,
  });

  await pane.getByRole("link", { name: "Close issue" }).click();
  await expect(chat.locator("a.issue")).toHaveCount(1);
  await expect(chat.locator(".home-notice")).toContainText([
    `#1 · ${worker.name} · Stopped`,
    `#1 · ${worker.name} · Succeeded`,
  ]);
  const notice = chat.getByRole("link", { name: /Succeeded/ });
  await expect(notice).toContainText(worker.name);
  await expect(notice).toContainText(title);
  await notice.click();
  const target = href(workspace.id, {
    kind: "issue",
    departmentId,
    issueId: issue.id,
  });
  await expect(page).toHaveURL(new URL(target, page.url()).href);
  await expect(pane.getByText(result)).toBeVisible();
  await expect(historyLoss).toBeVisible();
  await expect(pane.getByText("Passed on with the next run")).toBeVisible();
  await page.screenshot({ path: info.outputPath("review.png") });

  const { thread } = await home();
  expect(thread.attempts.items).toMatchObject([
    { id: issue.run_id, status: "succeeded" },
    { status: "succeeded" },
  ]);
  expect(
    thread.messages.items.filter((m) => m.kind === "notice"),
  ).toMatchObject(
    [pending.run_id, resumed.id].map((source_run_id) => ({
      source_run_id,
      linked_issue_id: issue.id,
      actor: { kind: "system" },
    })),
  );
  expect(await readFile(join(daemon.repo, "draft"), "utf8")).toBe("owner edit");
  expect(git(daemon.repo, "status", "--porcelain", "--branch")).toBe(
    "## main\n M draft\n",
  );
});
