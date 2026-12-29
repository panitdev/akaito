import { randomUUID } from "node:crypto";
import type { Message, Receipt } from "../src/product/model";
import { expect, ids, now, test } from "./scene";

function receipt(message: Message, issue_id: string | null): Receipt {
  if (message.delivery === "included" || message.delivery === "missed")
    throw Error("Derived delivery is only available in message views");
  return {
    department_id: ids.backend,
    issue_id,
    message_id: message.id,
    run_id: message.delivery_run_id,
    delivery: message.delivery,
  };
}

test("older attempts and replies arrive separately without showing steps in chat", async ({
  page,
  scene,
}) => {
  const { attempts, messages } = scene.data.departments[0].thread;
  const [prompt, result] = messages.items;
  const [template] = attempts.items;
  attempts.items = [];
  messages.items = [];
  for (let n = 1; n <= 53; n++) {
    const id = randomUUID();
    const origin = randomUUID();
    const start = now - (54 - n) * 1000;
    attempts.items.push({
      ...template,
      id,
      origin_message_id: origin,
      created_at: start,
      started_at: start,
      ended_at: start + 2,
    });
    messages.items.push(
      {
        ...prompt,
        id: origin,
        delivery_run_id: id,
        body: "Ask " + n,
        created_at: start,
      },
      {
        ...result,
        id: randomUUID(),
        run_id: id,
        body: "Reply " + n,
        created_at: start + 2,
      },
    );
    scene.data.events.set(id, [
      {
        seq: 1,
        created_at: start + 1,
        event: { type: "text_delta", text: "Step " + n },
      },
    ]);
  }

  await scene.goto("home");
  const log = page.getByRole("log");
  const earlier = page.getByRole("button", { name: "Earlier runs" });
  await expect(earlier).toBeVisible();
  const request = page.waitForRequest(
    (r) =>
      new URL(r.url()).searchParams.get("attempts_before") ===
      attempts.items[3].id,
  );
  await earlier.press("Enter");
  await request;
  await expect(earlier).toHaveCount(0);
  await expect(log.getByText("Reply 4", { exact: true })).toHaveCount(0);
  // The first 50 messages cover only 25 of the 53 attempts.
  const older = page.getByRole("button", { name: "Earlier messages" });
  await older.click();
  await expect(log.getByText("Reply 4", { exact: true })).toBeVisible();
  await older.click();
  await expect(older).toHaveCount(0);
  await expect(log).not.toContainText("Step 4");
  await expect(log.getByText(/^Reply \d+$/)).toHaveText(
    Array.from({ length: 53 }, (_, i) => "Reply " + (i + 1)),
  );
});

for (const remount of [false, true]) {
  test(
    remount
      ? "a retry after returning to chat leaves an older message in its original page"
      : "retrying a lost chat receipt keeps one queued message even if refresh fails",
    async ({ page, scene }) => {
      const { attempts, messages } = scene.data.departments[0].thread;
      const run = attempts.items.at(-1)!;
      run.status = "running";
      run.ended_at = null;
      messages.items = messages.items.filter((m) => m.run_id !== run.id);
      scene.data.events.set(run.id, []);
      const sent: Message = {
        ...messages.items[0],
        id: randomUUID(),
        body: "Check the index too.",
        created_at: now,
        delivery: "queued",
        delivery_run_id: run.id,
      };
      scene.onPost = async (_, route) => {
        expect(route.request().postDataJSON()).toEqual({
          action: "chat",
          department_id: ids.backend,
          body: sent.body,
        });
        if (scene.posts.length === 1) {
          messages.items.push(sent);
          return route.abort();
        }
        return route.fulfill({ json: receipt(sent, null) });
      };
      await scene.goto("home");
      const chat = page.getByRole("region", { name: "Backend" });
      const draft = chat.getByRole("textbox");
      const log = chat.getByRole("log");
      const bubble = log.getByText(sent.body, { exact: true });
      await draft.fill(sent.body);
      await draft.press("Enter");
      await expect(chat.getByRole("alert")).toContainText("Couldn’t confirm");
      await expect(chat.getByText("Queued for delivery")).toBeVisible();
      await expect(draft).toHaveValue(sent.body);
      if (remount) {
        for (let i = 1; i <= 51; i++)
          messages.items.push({
            ...sent,
            id: randomUUID(),
            body: "Update " + i,
            created_at: now + i,
          });
        await page.evaluate(() => window.dispatchEvent(new Event("focus")));
        const newest = log.getByText("Update 51", { exact: true });
        await expect(newest).toBeVisible();
        await expect(bubble).toHaveCount(0);
        await page.getByRole("link", { name: /^Issues/ }).click();
        await expect(
          page.getByRole("heading", { name: "All issues" }),
        ).toBeVisible();
        await expect(chat).toHaveCount(0);
        await page.goBack();
        await expect(newest).toBeVisible();
        await draft.fill(sent.body);
      }
      expect(scene.posts).toHaveLength(1);
      const detail = scene.api + "/departments/" + ids.backend;
      await page.route(detail, (route) =>
        route.fulfill({ status: 503, json: { code: "internal" } }),
      );
      await draft.press("Enter");
      await expect(draft).toHaveValue("");
      await expect(chat.getByRole("alert")).toContainText("Couldn’t load");
      expect(scene.posts).toHaveLength(2);
      expect(scene.posts[1].headers()["idempotency-key"]).toBe(
        scene.posts[0].headers()["idempotency-key"],
      );
      if (remount) {
        await expect(bubble).toHaveCount(0);
        await page.unroute(detail);
        await chat.getByRole("button", { name: "Earlier messages" }).click();
      }
      await expect(bubble).toHaveCount(1);
      await expect(
        log.locator(".v-mine").filter({ hasText: sent.body }),
      ).toContainText("Queued for delivery");
    },
  );
}

test("an IME commit leaves the mention menu open and a posted mention follows a rename", async ({
  page,
  scene,
}) => {
  const { department } = scene.data.departments[0];
  department.name_overridden = true;
  department.coordinator.name = "지연 팀";
  const { issue, thread } = scene.data.issues.find(
    ({ issue }) => issue.id === ids.reconnect,
  )!;
  const run = issue.latest_run!;
  scene.data.events.get(run.id)![0].event = {
    type: "turn_started",
    can_steer: false,
    history_lost: true,
  };
  const message: Message = {
    ...thread.messages.items[0],
    id: randomUUID(),
    created_at: now,
    body: '🦉 @"지연 팀" 검토',
    delivery: "queued",
    mentions: [
      {
        kind: "coordinator",
        name: department.coordinator.name,
        actor_id: department.coordinator.id,
        // Offsets count the owl as one scalar and include both quotes.
        start: 2,
        end: 9,
      },
    ],
  };
  scene.onPost = async (_, route) => {
    expect(route.request().postDataJSON()).toEqual({
      action: "comment",
      stream: "log",
      issue_id: issue.id,
      body: message.body,
    });
    thread.messages.items.push(message);
    thread.activity.items.push({
      ...thread.activity.items.find((a) => a.action === "message_posted")!,
      id: randomUUID(),
      after: message.id,
      created_at: now,
    });
    return route.fulfill({ json: receipt(message, issue.id) });
  };
  await scene.goto("log");
  const pane = page.locator(".v-page");
  const draft = pane.getByRole("textbox");
  await expect(
    pane.getByText(/previous session couldn’t resume/),
  ).toBeVisible();
  await expect(draft).toHaveAccessibleDescription(/next turn/);
  await draft.fill("🦉 @지");
  const option = pane.getByRole("option", { selected: true });
  await expect(option).toContainText("지연 팀");
  await draft.dispatchEvent("compositionstart");
  await draft.dispatchEvent("keydown", { key: "Enter", isComposing: true });
  await draft.dispatchEvent("compositionend");
  await expect(option).toBeVisible();
  await expect(draft).toHaveValue("🦉 @지");
  await draft.press("Enter");
  await expect(draft).toHaveValue('🦉 @"지연 팀" ');
  expect(scene.posts).toHaveLength(0);
  await page.keyboard.insertText("검토");
  await draft.press("Enter");
  await expect(draft).toHaveValue("");
  await expect(pane.getByText("🦉 @지연 팀 검토")).toBeVisible();
  await expect(pane.getByText("Queued for the next turn")).toBeVisible();

  department.coordinator.name = "서연";
  message.mentions[0].name = department.coordinator.name;
  message.delivery = "delivered";
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(pane.getByText("🦉 @서연 검토")).toBeVisible();
  await expect(pane.getByText("Delivered", { exact: true })).toHaveCount(0);
  await expect(pane.getByText("Queued for the next turn")).toHaveCount(0);
  expect(scene.posts).toHaveLength(1);
});

test("unknown work stays locked and an interruption requires an explicit restart", async ({
  page,
  scene,
}) => {
  const { issue, thread } = scene.data.issues.find(
    ({ issue }) => issue.id === ids.reconnect,
  )!;
  const run = issue.latest_run!;
  run.status = "unknown";
  const home = scene.data.departments[0];
  home.department.active_runs--;
  const comment = thread.messages.items[0];
  comment.delivery = "queued";
  const started = thread.activity.items.find(
    (a) => a.action === "run_started",
  )!;
  thread.activity.items.push({
    ...started,
    id: randomUUID(),
    action: "run_unknown",
    before: "running",
    after: "unknown",
    created_at: now - 1,
  });
  await scene.goto("log");
  const pane = page.locator(".v-page");
  await expect(pane.getByText(/Work may still be running/)).toBeVisible();
  await expect(pane.getByRole("textbox")).toHaveAccessibleDescription(
    /won’t start work.*Later runs/,
  );
  await expect(pane.getByText("Delivery unconfirmed")).toBeVisible();
  await expect(
    pane.getByRole("button", { name: /Start|Continue|Stop/ }),
  ).toHaveCount(0);

  run.status = "interrupted";
  run.ended_at = now;
  const result: Message = {
    ...comment,
    id: randomUUID(),
    kind: "result",
    body: "The connection dropped before the tests finished.",
    actor: run.actor,
    run_id: run.id,
    delivery: "none",
    delivery_run_id: null,
    created_at: now,
  };
  thread.messages.items.push(result);
  thread.activity.items.push({
    ...started,
    id: randomUUID(),
    action: "run_finished",
    before: "unknown",
    after: run.status,
    created_at: now,
  });
  const notices = home.thread.messages.items;
  notices.push({
    ...notices.find((m) => m.kind === "notice")!,
    id: randomUUID(),
    linked_issue_id: issue.id,
    source_run_id: run.id,
    created_at: now,
  });
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(pane.getByRole("button", { name: "Continue" })).toBeEnabled();
  await expect(pane.getByText("Delivery unconfirmed")).toBeVisible();
  const entries = pane.locator(".v-mine,.v-said");
  await expect(entries).toContainText([comment.body, result.body]);
  const worker = entries.filter({ hasText: result.body });
  await expect(worker).toContainText("interrupted");
  await expect(worker).toContainText(run.actor.name);
  await expect(worker).toContainText("worker");
  await expect(pane.locator(".v-event").first()).toContainText(
    run.initiated_by.name,
  );
  await pane.getByRole("link", { name: "Back", exact: true }).click();
  await expect(
    page.locator(".v-log .v-said").filter({ hasText: "interrupted" }),
  ).toContainText("Tansy");
  expect(scene.posts).toHaveLength(0);
});

test("a comment submitted while stopping stays in the thread on retry after Stop", async ({
  page,
  scene,
}, info) => {
  const { issue, thread } = scene.data.issues.find(
    ({ issue }) => issue.id === ids.reconnect,
  )!;
  const run = issue.latest_run!;
  run.status = "canceling";
  const message: Message = {
    ...thread.messages.items[0],
    id: randomUUID(),
    created_at: now,
    body: "@Tansy still here",
    delivery: "none",
    delivery_run_id: null,
  };
  scene.onPost = async (_, route) => {
    if (scene.posts.length === 1) {
      run.status = "canceled";
      run.ended_at = now;
      return route.abort();
    }
    return route.fulfill({ json: receipt(message, issue.id) });
  };
  await scene.goto("issue");
  const pane = page.locator(".v-page");
  const draft = pane.getByRole("textbox", { name: "Write a comment" });
  await expect(pane.locator(".v-notice")).toContainText("Stopping");
  await draft.fill(message.body);
  await page.screenshot({ path: info.outputPath("thread-comment.png") });
  await page.setViewportSize({ width: 390, height: 900 });
  await page.screenshot({ path: info.outputPath("thread-comment-phone.png") });
  await draft.press("Enter");
  await expect(pane.getByRole("alert")).toContainText("Couldn’t confirm");
  await expect(pane.getByRole("button", { name: "Continue" })).toBeEnabled();
  const payload = {
    action: "thread_comment",
    stream: "comments",
    issue_id: issue.id,
    body: message.body,
  };
  expect(scene.posts[0].postDataJSON()).toEqual(payload);
  await expect(draft).toHaveAccessibleDescription(/later.*history/i);
  await draft.press("Enter");
  await expect(draft).toHaveValue("");
  expect(scene.posts[1].postDataJSON()).toEqual(payload);
  expect(scene.posts[1].headers()["idempotency-key"]).toBe(
    scene.posts[0].headers()["idempotency-key"],
  );
  await expect(draft).toHaveAccessibleDescription(/Mention.*reach/);
});

test.describe("reply that starts streaming", () => {
  test.use({ reducedMotion: "no-preference" });
  test("a finished turn shows its answer at full width", async ({
    page,
    scene,
  }) => {
    const { attempts, messages } = scene.data.departments[0].thread;
    const run = attempts.items.at(-1)!;
    const reply = messages.items.find((m) => m.run_id === run.id)!;
    const done = { status: run.status, ended_at: run.ended_at };
    messages.items = messages.items.filter((m) => m !== reply);
    Object.assign(run, { status: "running", ended_at: null });
    await scene.goto("home");
    const answer = page.locator('[data-item="' + reply.id + '"] .v-bubble');
    await expect(page.locator(".v-live")).toContainText("Backend is working");
    await expect(answer).toBeHidden();

    reply.body = "The answer needs enough words to fill more than one line. "
      .repeat(4)
      .trim();
    Object.assign(run, done);
    messages.items.push(reply);
    await expect(answer).toContainText(reply.body, { timeout: 10_000 });
    // The bubble fills the space it has, and its padded text fits inside it.
    await expect
      .poll(() =>
        answer.evaluate((e: HTMLElement) => {
          const text = e.firstElementChild as HTMLElement;
          return {
            full: e.offsetWidth === Math.min(560, e.parentElement!.clientWidth),
            fits:
              e.offsetWidth === text.offsetWidth &&
              e.offsetHeight === text.offsetHeight &&
              text.scrollHeight <= text.clientHeight,
          };
        }),
      )
      .toEqual({ full: true, fits: true });
  });
});
