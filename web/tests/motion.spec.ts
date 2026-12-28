import { mkdirSync, writeFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { expect, ids, now, test } from "./scene";

test.use({
  reducedMotion: "no-preference",
  viewport: { width: 1440, height: 900 },
});
const link = '.home a[href$="' + ids.reconnect + '"]';
const row = 'a.li[href$="' + ids.reconnect + '"]';
const output = "../.akaito/runs/web-ux/motion";

// Sample geometry independently of the optional compositor frame stream.
async function record(
  page: Page,
  name: string,
  action: string,
  selector = link,
  reverse = false,
) {
  const cdp = process.env.AKAITO_FRAMES
    ? await page.context().newCDPSession(page)
    : null;
  const frames: string[] = [];
  if (cdp) {
    mkdirSync(output, { recursive: true });
    cdp.on("Page.screencastFrame", ({ data, sessionId }) => {
      frames.push(data);
      void cdp.send("Page.screencastFrameAck", { sessionId });
    });
    await cdp.send("Page.startScreencast", {
      format: "jpeg",
      quality: 85,
      everyNthFrame: 1,
    });
  }
  const samples = await page.evaluate(
    async ({ action, selector, reverse, row }) => {
      const get = (q: string) => document.querySelector<HTMLElement>(q);
      const rect = (q: string) => get(q)?.getBoundingClientRect();
      const header = get(".issue-bar"),
        input = get(".issue-compose textarea"),
        original = get(row);
      const begin = performance.now();
      function read() {
        const pane = rect(".detail"),
          chat = rect(".home .scroll"),
          button = get(".issue-filter"),
          item = get(row),
          fold = rect(".detail .fold");
        const arrow = get(".detail summary .shrink-0");
        return {
          t: Math.round(performance.now() - begin),
          x: pane?.x ?? innerWidth,
          chat: chat && chat.x + chat.width / 2,
          privateCheck: !!get(".workspace-shell[inert]"),
          reading: rect(".home-user")?.y,
          messages: document.querySelectorAll(".home-user").length,
          w: get(".home .scroll")?.clientWidth,
          same:
            header === get(".issue-bar") &&
            input === get(".issue-compose textarea"),
          bar: rect(".issue-bar")?.y,
          composer: rect(".issue-compose")?.y,
          y: rect(row)?.y,
          retained: original === item,
          status: item?.querySelector("svg")?.dataset.status,
          nav: rect(".selection")?.y,
          top: rect("main")?.y,
          page: !!get(".issue-filter"),
          height: fold?.height,
          angle: arrow
            ? new DOMMatrix(getComputedStyle(arrow).transform).b
            : undefined,
          card: rect(".run-approval")?.height,
          actions: !!get(".decision button"),
          result: rect(".run-approval [role=status]")?.y,
          tint: item && getComputedStyle(item).backgroundColor,
          width: rect(row)?.width,
          scale: button && getComputedStyle(button).scale,
          loading: !!get(".detail article > [role=status]"),
          ready: !!get(".detail .issue-log"),
        };
      }
      const samples = [read()];
      // Let the real poll deliver index and transcript changes. A synthetic
      // visibility change would also start a private session check.
      if (action === "click" || action === "fold") get(selector)!.click();
      do {
        await new Promise(requestAnimationFrame);
        const s = read();
        samples.push(s);
        if (
          action === "fold" &&
          reverse &&
          s.height! < samples[0].height! * 0.65
        ) {
          get(selector)!.click();
          reverse = false;
        } else if (
          action === "click" &&
          reverse &&
          s.x < innerWidth - (rect(".detail")?.width ?? 0) * 0.35 &&
          !!get(".detail")
        ) {
          get(".issue-close")!.click();
          reverse = false;
        }
      } while (samples.at(-1)!.t < (action === "poll" ? 1800 : 500));
      return samples;
    },
    { action, selector, reverse, row },
  );
  if (cdp) {
    await cdp.send("Page.stopScreencast");
    await cdp.detach();
    writeFileSync(
      output + "/" + name + ".json",
      JSON.stringify(samples, null, 2),
    );
    frames.forEach((data, i) =>
      writeFileSync(
        output + "/" + name + "-" + String(i).padStart(3, "0") + ".jpg",
        Buffer.from(data, "base64"),
      ),
    );
  }
  expect(samples.some((s) => s.privateCheck)).toBe(false);
  return samples;
}
type Sample = Awaited<ReturnType<typeof record>>[number];
function movement(frames: Sample[], field: keyof Sample) {
  const values = frames.map((s) => Number(s[field]));
  const a = values[0],
    b = values.at(-1)!;
  const progress = values.map((v) => (v - a) / (b - a));
  expect(
    progress.some((p) => p > 0.01 && p < 0.99),
    field,
  ).toBe(true);
  expect(Math.min(...progress)).toBeGreaterThanOrEqual(-0.02);
  expect(Math.max(...progress)).toBeLessThanOrEqual(1.02);
}
for (const width of [1440, 1000, 390]) {
  test("pane travel and reversal " + width, async ({ page, scene }) => {
    await page.setViewportSize({ width, height: 844 });
    await scene.goto("home");
    await page.locator(link).waitFor();
    const open = await record(page, "open" + width, "click");
    expect(open.some((s) => s.loading)).toBe(false);
    const close = await record(page, "close" + width, "click", ".issue-close");
    for (const frames of [open, close]) {
      movement(frames, "x");
      expect(new Set(frames.map((s) => s.w)).size).toBeLessThanOrEqual(2);
      if (width > 1180) movement(frames, "chat");
    }
    if (width <= 820) expect(open.at(-1)!.x).toBe(0);
    const back = await record(page, "reverse" + width, "click", link, true);
    expect(back.at(-1)!.x).toBe(width);
    expect(Math.min(...back.map((s) => s.x))).toBeGreaterThan(open.at(-1)!.x);
    expect(back.filter((s) => s.x < width).length).toBeGreaterThan(1);
  });
}
test("switch preserves issue controls", async ({ page, scene }) => {
  await scene.goto("issue");
  await page.locator(".detail .run-steps").waitFor();
  await page.locator(".home a.issue").nth(1).waitFor();
  const frames = await record(
    page,
    "switch",
    "click",
    ".home .issue:nth-child(2)",
  );
  expect(
    frames.every(
      (s) => s.same && s.x === frames[0].x && s.composer === frames[0].composer,
    ),
  ).toBe(true);
  await expect(page.locator(".detail h2")).toContainText("Return 409");
});
test("page and selection", async ({ page, scene }) => {
  await scene.goto("home");
  await page.locator(link).waitFor();
  const frames = await record(page, "page", "click", 'nav a[href$="/issues"]');
  movement(frames, "nav");
  expect(frames.some((s) => s.page && s.top! > 0 && s.t <= 160)).toBe(true);
  expect(Math.max(...frames.map((s) => s.top!))).toBeLessThanOrEqual(8);
});
for (const insert of [false, true]) {
  test(
    insert ? "room for a new row" : "regroup status",
    async ({ page, scene }) => {
      await scene.goto("issues");
      await page.locator(row).waitFor();
      const entry = scene.data.issues.find(
        (i) => i.issue.id === ids.reconnect,
      )!;
      if (insert) {
        const copy = structuredClone(entry);
        Object.assign(copy.issue, {
          id: crypto.randomUUID(),
          title: "New task",
          number: 98,
          created_at: now,
          status: "in_review",
          latest_run: null,
        });
        scene.data.issues.unshift(copy);
      } else Object.assign(entry.issue, { status: "done", latest_run: null });
      const frames = await record(page, insert ? "insert" : "status", "poll");
      expect(frames.every((s) => s.retained)).toBe(true);
      movement(frames, "y");
      if (!insert) expect(frames.at(-1)!.status).toBe("done");
    },
  );
}
test("fold and chevron", async ({ page, scene }) => {
  await scene.goto("issue");
  await page.locator(".detail .run-steps").waitFor();
  for (const name of ["collapse", "expand"]) {
    const frames = await record(page, name, "click", ".detail summary");
    movement(frames, "height");
    movement(frames, "angle");
  }
  const back = await record(page, "fold-back", "fold", ".detail summary", true);
  const min = Math.min(...back.map((s) => s.height!));
  expect(min).toBeGreaterThan(0);
  expect(min).toBeLessThan(back[0].height!);
  expect(back.at(-1)!.height).toBe(back[0].height);
  expect(back.at(-1)!.angle).toBe(back[0].angle);
});
test("decision keeps controls during movement", async ({ page, scene }) => {
  const [request] = scene.data.approvals;
  scene.onPost = async (_, route) => {
    Object.assign(request, {
      decision: "allow_once",
      decided_at: now,
      decided_by: scene.workspace.actor_id,
    });
    await route.fulfill({ json: request });
  };
  await scene.goto({
    kind: "issue",
    departmentId: request.department_id,
    issueId: request.issue_id!,
  });
  await page.locator(".decision button").first().waitFor();
  const frames = await record(page, "approval", "click", ".decision button");
  expect(frames.some((s) => s.actions && s.result)).toBe(true);
  expect(frames.at(-1)!.actions).toBe(false);
  movement(frames, "card");
});
test("hover and press", async ({ page, scene }) => {
  await scene.goto("issues");
  await page.locator(row).waitFor();
  for (const [name, target] of [
    ["hover", row],
    ["press", ".issue-filter"],
  ]) {
    const box = (await page.locator(target).boundingBox())!;
    const run = record(page, name, "pointer");
    await page.waitForTimeout(65);
    await page.mouse.move(box.x + 10, box.y + 10);
    if (name === "press") await page.mouse.down();
    const frames = await run;
    expect(new Set(frames.map((s) => s.width)).size).toBe(1);
    if (name === "hover")
      expect(new Set(frames.map((s) => s.tint)).size).toBeGreaterThan(2);
    else expect(frames.some((s) => Number(s.scale) < 1)).toBe(true);
  }
});
test("loader delay and stable header", async ({ page, scene }) => {
  await scene.goto("home");
  await page.locator(link).waitFor();
  await page.route("**/issues/" + ids.reconnect, async (route) => {
    await page.waitForTimeout(265);
    await route.fallback();
  });
  const frames = await record(page, "loading", "click");
  expect(frames.find((s) => s.loading)!.t).toBeGreaterThanOrEqual(150);
  expect(frames.at(-1)!.ready).toBe(true);
  expect(
    new Set(frames.filter((s) => s.bar !== undefined).map((s) => s.bar)).size,
  ).toBe(1);
});

test("new message leaves a detached reader in place", async ({
  page,
  scene,
}) => {
  const messages = scene.data.departments[0].thread.messages.items;
  messages[3].body = (messages[3].body + "\n").repeat(32);
  await scene.goto("home");
  await page.locator(link).waitFor();
  await page.getByRole("log").evaluate((log) => {
    log.scrollTop = 0;
  });
  await page.getByRole("button", { name: "Jump to latest" }).waitFor();
  messages.push({
    ...messages[0],
    id: crypto.randomUUID(),
    created_at: now,
    body: "One more question",
  });
  const frames = await record(page, "history", "poll");
  expect(frames.at(-1)!.messages).toBe(frames[0].messages + 1);
  expect(new Set(frames.map((f) => f.reading)).size).toBe(1);
});
