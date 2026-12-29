import { expect } from "@playwright/test";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { git, test } from "./daemon";
import { workspaceApi } from "./live";

const script = {
  coordinator: [
    [
      { type: "create_issue", title: "Check the draft", body: "" },
      { type: "start_issue" },
      { type: "finish", outcome: "succeeded", result: "Started" },
    ],
  ],
  worker: [
    [
      { type: "read_issue" },
      {
        type: "progress",
        summary: "Reading",
        update: "Checking",
        result: "Checked",
      },
      { type: "approval", summary: "Post findings?", timeout_ms: 60_000 },
      { type: "comment", body: "Looks good" },
      { type: "request_review" },
      { type: "finish", outcome: "succeeded", result: "Ready for review" },
    ],
  ],
  continued_worker: [
    [
      { type: "request_review" },
      { type: "finish", outcome: "succeeded", result: "Rechecked" },
    ],
  ],
};

test.use({ script });
test.setTimeout(60_000);

test("the CLI pairs once, runs the coordinator and worker, preserves edits and exits on revocation", async ({
  paired: { owner, other, daemon },
}) => {
  const api = workspaceApi(owner);
  const separate = workspaceApi(other);
  const foreign = workspaceApi(other, owner.workspace.id);
  const initiated_by = { id: owner.workspace.actor_id, kind: "human" };
  const timeout = 10_000;
  await expect
    .poll(() => api("machines"), { timeout })
    .toMatchObject({
      items: [
        {
          status: "online",
          name: "desktop",
          runtimes: ["fake"],
          repositories: [{ name: "drafts", default_branch: "main" }],
        },
      ],
    });
  const [machine] = (await api("machines")).items;
  const repository_id = machine.repositories[0].id;
  const revoke = `machines/${machine.id}/revoke`;
  expect((await separate("machines")).items).toEqual([]);
  await foreign("machines", undefined, 404);
  await separate(`machines/${machine.id}/repositories`, undefined, 404);
  await foreign(revoke, {}, 404);
  const create = {
    action: "create_department",
    settings: { name: "개발", repository_id, runtime: "fake" },
  };
  await separate("actions", create, 404);
  expect((await separate("departments")).items).toEqual([]);
  const { department_id } = await api("actions", create);
  const chat = await api("actions", {
    action: "chat",
    department_id,
    body: "Check the draft",
  });
  const home = `departments/${department_id}`;
  await expect
    .poll(() => api("approvals"), { timeout })
    .toMatchObject({
      items: [
        {
          department_id,
          kind: "simulation",
          summary: "Post findings?",
          decision: null,
        },
      ],
    });
  const [pending] = (await api("approvals")).items;
  const { issue_id, run_id } = pending;
  const issue = `issues/${issue_id}`;
  const events = `runs/${run_id}/events`;
  const decision = `approvals/${pending.id}/decision`;
  const grant = { decision: "allow_once" };
  expect((await separate("approvals")).items).toEqual([]);
  for (const denied of [separate, foreign]) {
    await denied(issue, undefined, 404);
    await denied(events, undefined, 404);
    await denied(decision, grant, 404);
  }
  expect((await api("approvals")).items).toEqual([pending]);

  const detail = await api(issue);
  const { worker, opened_by: coordinator } = detail.issue;
  expect(worker).toMatchObject({
    id: pending.actor_id,
    kind: "worker",
    name: expect.stringMatching(/\S/),
  });
  expect(coordinator).toMatchObject({
    kind: "coordinator",
    name: "개발",
  });
  expect(detail.issue).toMatchObject({
    department_id,
    title: "Check the draft",
    status: "in_progress",
    run_id: chat.run_id,
    origin_message_id: chat.message_id,
    initiated_by,
    latest_run: {
      id: run_id,
      status: "waiting_approval",
      actor: worker,
      parent_run_id: chat.run_id,
      initiated_by,
    },
  });
  expect(detail.thread.messages.items).toEqual([]);
  const progress = await api(events);
  expect(progress.items).toContainEqual(
    expect.objectContaining({
      event: { type: "tool_updated", summary: "Checking" },
    }),
  );
  expect(progress.items.at(-1).event).toMatchObject({
    type: "request_pending",
    approval_id: pending.id,
    summary: pending.summary,
  });
  await api(decision, grant);
  const completed = (id: string) =>
    expect
      .poll(async () => (await api(issue)).issue.latest_run, { timeout })
      .toMatchObject({
        id,
        actor: worker,
        initiated_by,
        status: "succeeded",
      });
  await completed(run_id);
  expect((await api(`approvals?run_id=${run_id}`)).items).toMatchObject([
    {
      id: pending.id,
      decision: "allow_once",
      decided_by: initiated_by.id,
      allowed: true,
    },
  ]);
  const result = { kind: "result", stream: "log", actor: worker, initiated_by };
  const first = { ...result, run_id, body: "Ready for review" };
  const comments = await api(issue + "?stream=comments");
  expect(comments.thread.messages.items).toMatchObject([
    { body: "Looks good", stream: "comments" },
  ]);
  expect(
    (await api(issue + "?stream=log")).thread.messages.items,
  ).toMatchObject([first]);
  const finished = await api(issue);
  expect(finished.issue.status).toBe("in_review");
  expect(finished.thread.messages.items).toMatchObject([
    {
      kind: "comment",
      stream: "comments",
      actor: worker,
      initiated_by,
      run_id,
      body: "Looks good",
    },
    first,
  ]);

  // The scripted fake never edits a file. Leave an edit between attempts.
  const branch: string = finished.branch;
  expect(branch).toMatch(
    /^akaito\/[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/,
  );
  const checkout = join(
    daemon.data,
    "worktrees",
    branch.slice("akaito/".length),
  );
  const draft = join(checkout, "draft");
  expect(await readFile(draft, "utf8")).toBe("base");
  await writeFile(draft, "retained edit");
  const start = { action: "start_issue", issue_id };
  const next = await api("actions", start);
  expect(next.run_id).not.toBe(run_id);
  await completed(next.run_id);
  const resumed = await api(issue);
  expect(resumed.branch).toBe(branch);
  expect(resumed.issue.worker).toEqual(worker);
  expect(resumed.thread.attempts.items).toMatchObject([
    { id: run_id, parent_run_id: chat.run_id },
    { id: next.run_id, parent_run_id: null },
  ]);
  expect(resumed.thread.messages.items.at(-1)).toMatchObject({
    ...result,
    run_id: next.run_id,
    body: "Rechecked",
  });
  expect(
    (await api(`runs/${next.run_id}/events`)).items[0].event,
  ).toMatchObject({
    type: "turn_started",
    history_lost: true,
  });
  const thread = (await api(home)).thread;
  expect(thread.attempts.items).toMatchObject([
    { id: chat.run_id, status: "succeeded" },
  ]);
  expect(thread.messages.items).toMatchObject([
    { id: chat.message_id, actor: initiated_by },
    {
      actor: coordinator,
      run_id: chat.run_id,
      body: "Started",
      initiated_by,
    },
    ...[run_id, next.run_id].map((source_run_id) => ({
      kind: "notice",
      actor: { kind: "system" },
      initiated_by,
      linked_issue_id: issue_id,
      source_run_id,
    })),
  ]);

  const receipt = await api(revoke, {});
  expect(receipt).toEqual({
    id: machine.id,
    revoked_at: expect.any(Number),
  });
  await daemon.expectRevoked();
  expect((await api("machines")).items).toMatchObject([
    { ...receipt, status: "revoked" },
  ]);
  await api("actions", start, 404);
  expect(await api(issue)).toEqual(resumed);
  for (const [dir, head, edit] of [
    [daemon.repo, "main", "owner edit"],
    [checkout, branch, "retained edit"],
  ]) {
    expect(await readFile(join(dir, "draft"), "utf8")).toBe(edit);
    expect(git(dir, "status", "--porcelain", "--branch")).toBe(
      `## ${head}\n M draft\n`,
    );
  }
});
