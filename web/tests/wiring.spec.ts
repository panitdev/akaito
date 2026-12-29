import { expect, ids, now, test } from "./scene";
import { href } from "../src/product/routes";

test("full issue keeps its source across tabs, quick expansion and direct entry", async ({
  page,
  scene,
}) => {
  await scene.goto("inbox");
  await page.locator(".v-row").filter({ hasText: "Resume runs" }).click();
  const back = page.getByRole("link", { name: "Back", exact: true });
  const log = page.getByRole("link", { name: /Work log/ });
  await log.click();
  await expect(back).toHaveAttribute(
    "href",
    href(scene.workspace.id, { kind: "inbox" }),
  );
  await back.click();
  await expect(page.locator(".v-issues")).toBeVisible();
  await scene.goto("home");
  await page
    .locator(".v-log .v-issue")
    .filter({ hasText: "Resume runs" })
    .click();
  const quick = page.url();
  await page.getByRole("link", { name: "Open the full issue" }).click();
  await log.click();
  await back.click();
  await expect(page).toHaveURL(quick);
  await page.getByRole("link", { name: "Close issue" }).click();
  await expect(page).toHaveURL(/\/home\/[a-f0-9-]+$/);
  await page.goto("about:blank");
  await scene.goto("log");
  await expect(back).toHaveAttribute(
    "href",
    href(scene.workspace.id, { kind: "home", departmentId: ids.backend }),
  );
});

test("the recipient moves the room draft into the right work log and leaves comments separate", async ({
  page,
  scene,
}) => {
  await scene.goto("home");
  const room = page.getByPlaceholder("Message Backend");
  await room.fill("Review the cursor");
  await page.getByRole("button", { name: "To Backend" }).click();
  await page.getByRole("menuitemradio", { name: /Tansy/ }).click();
  const log = page.getByPlaceholder("Message Tansy");
  await expect(log).toHaveValue("Review the cursor");
  await expect(room).toHaveValue("");
  await page.getByRole("link", { name: "Open the full issue" }).click();
  const comment = page.getByPlaceholder("Write a comment");
  await expect(comment).toHaveValue("");
  await comment.fill("Private note");
  await page.getByRole("link", { name: /Work log/ }).click();
  await expect(log).toHaveValue("Review the cursor");
  await page.getByRole("link", { name: /Comments/ }).click();
  await expect(comment).toHaveValue("Private note");
  expect(scene.posts).toHaveLength(0);
});

test("only worker mentions deliver activity, and work log sends carry their own retry keys", async ({
  page,
  scene,
}) => {
  const issue = scene.data.issues.find(
    (d) => d.issue.id === ids.reconnect,
  )!.issue;
  const run = issue.latest_run!;
  scene.onPost = async (_, route) => {
    const { action } = route.request().postDataJSON();
    const note = action === "thread_comment";
    if (scene.posts.length === 4) return route.abort();
    await route.fulfill({
      json: {
        department_id: ids.backend,
        issue_id: issue.id,
        message_id: crypto.randomUUID(),
        run_id: note ? null : run.id,
        delivery: note ? "none" : "queued",
      },
    });
  };
  await scene.goto("issue");
  const field = page.locator(".v-page textarea");
  for (const body of [
    "@Backend take a look",
    "@Tansy.example.com",
    "@Tansy please review",
  ]) {
    await field.fill(body);
    await field.press("Enter");
    await expect(field).toHaveValue("");
  }
  await page.getByRole("link", { name: /Work log/ }).click();
  await expect(field).toHaveAccessibleName("Message Tansy");
  expect(scene.posts).toHaveLength(3);
  await field.fill("@Tansy please review");
  await field.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Couldn’t confirm");
  await expect(field).toHaveValue("@Tansy please review");
  await field.press("Enter");
  await expect(field).toHaveValue("");
  expect(scene.posts.map((r) => r.postDataJSON())).toEqual([
    {
      action: "thread_comment",
      stream: "comments",
      issue_id: issue.id,
      body: "@Backend take a look",
    },
    {
      action: "thread_comment",
      stream: "comments",
      issue_id: issue.id,
      body: "@Tansy.example.com",
    },
    {
      action: "comment",
      stream: "comments",
      issue_id: issue.id,
      body: "@Tansy please review",
    },
    ...Array(2).fill({
      action: "comment",
      stream: "log",
      issue_id: issue.id,
      body: "@Tansy please review",
    }),
  ]);
  expect(scene.posts[2].headers()["idempotency-key"]).not.toBe(
    scene.posts[3].headers()["idempotency-key"],
  );
  expect(scene.posts[3].headers()["idempotency-key"]).toBe(
    scene.posts[4].headers()["idempotency-key"],
  );
});

test("the two message histories page independently and details alone contain steps", async ({
  page,
  scene,
}) => {
  const detail = scene.data.issues.find((d) => d.issue.id === ids.reconnect)!;
  const { messages } = detail.thread;
  const template = messages.items[0];
  scene.pageSize = 2;
  messages.items = [];
  for (let i = 1; i <= 3; i++)
    for (const stream of ["comments", "log"] as const)
      messages.items.push({
        ...template,
        id: crypto.randomUUID(),
        body: stream + " " + i,
        stream,
      });
  const events = scene.data.events.get(detail.issue.latest_run!.id)!;
  events.push({
    seq: events.length + 1,
    created_at: now,
    event: { type: "usage", input_tokens: 1234, output_tokens: 4321 },
  });
  await scene.goto("issue");
  const main = page.locator("main");
  await expect(main.locator(".v-comment")).toContainText([
    "comments 2",
    "comments 3",
  ]);
  await expect(main).not.toContainText("log 2");
  await page.getByRole("button", { name: "Earlier comments" }).click();
  await expect(main.locator(".v-comment")).toContainText([
    "comments 1",
    "comments 2",
    "comments 3",
  ]);
  await page.getByRole("link", { name: /Work log/ }).click();
  await expect(main.locator(".v-mine")).toHaveCount(2);
  await expect(main).not.toContainText("comments 2");
  await page.getByRole("button", { name: "Earlier messages" }).click();
  await expect(main.locator(".v-mine")).toContainText([
    "log 1",
    "log 2",
    "log 3",
  ]);
  scene.pageSize = 50;
  await page.getByRole("button", { name: "Run details" }).click();
  await expect(page.getByRole("dialog")).toContainText(
    "cargo test -p daemon reconnect",
  );
  await expect(page.locator("body")).not.toContainText(/1234|4321|tokens/);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Run details" })).toBeFocused();
  await expect(main).not.toContainText("Running tests");
  await page.getByRole("link", { name: /Comments 3/ }).click();
  await expect(main.locator(".v-comment")).toHaveCount(3);
});

test("a human room message creates one linked issue before starting it", async ({
  page,
  scene,
}) => {
  const thread = scene.data.departments[0].thread;
  const message = {
    ...thread.messages.items[0],
    id: crypto.randomUUID(),
    body: "Look at this",
    delivery_run_id: null,
    delivery: "none" as const,
  };
  thread.messages.items.push(message);
  const issue_id = ids.reconnect;
  scene.onPost = async (_, route) => {
    await route.fulfill({
      json: {
        department_id: ids.backend,
        issue_id,
        message_id: null,
        run_id: scene.posts.length === 1 ? null : crypto.randomUUID(),
        delivery: null,
      },
    });
  };
  await scene.goto("home");
  await page.getByRole("button", { name: "Make an issue" }).click();
  await expect(page.locator(".v-quick")).toBeVisible();
  expect(scene.posts.map((r) => r.postDataJSON())).toEqual([
    {
      action: "create_issue",
      department_id: ids.backend,
      origin_message_id: message.id,
      title: message.body,
      body: message.body,
    },
    { action: "start_issue", issue_id, fresh: false },
  ]);
});

test("previous decisions load into the work log without offering another choice", async ({
  page,
  scene,
}) => {
  const { issue, thread } = scene.data.issues.find(
    (d) => d.issue.id === ids.reconnect,
  )!;
  const old = {
    ...issue.latest_run!,
    id: crypto.randomUUID(),
    status: "succeeded" as const,
    ended_at: now,
  };
  thread.attempts.items.unshift(old);
  scene.data.events.set(old.id, []);
  const request = {
    ...scene.data.approvals[0],
    id: crypto.randomUUID(),
    run_id: old.id,
    actor_id: old.actor.id,
    issue_id: issue.id,
    summary: "Earlier command",
    decision: "deny" as const,
    decided_at: now,
    decided_by: scene.workspace.actor_id,
    responded_at: now,
    allowed: false,
  };
  scene.data.approvals.push(request);
  await scene.goto("log");
  await page.getByRole("button", { name: "Earlier approvals" }).click();
  const card = page.locator(".v-said").filter({ hasText: request.summary });
  await expect(card).toContainText("You denied this request.");
  await expect(card.getByRole("button")).toHaveCount(0);
  expect(scene.posts).toHaveLength(0);
});
