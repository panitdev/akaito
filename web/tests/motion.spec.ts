import { mkdirSync, writeFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { expect, ids, now, test } from "./scene";

test.use({
  reducedMotion: "no-preference",
  viewport: { width: 1440, height: 900 },
});
const link = '.v-room > .v-main .v-log a[href$="' + ids.reconnect + '"]';
const row = 'a.v-row[href$="' + ids.reconnect + '"]';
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
  const acknowledged: Promise<unknown>[] = [];
  let recording = true;
  if (cdp) {
    mkdirSync(output, { recursive: true });
    cdp.on("Page.screencastFrame", ({ data, sessionId }) => {
      if (!recording) return;
      frames.push(data);
      acknowledged.push(cdp.send("Page.screencastFrameAck", { sessionId }));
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
      const header = get(".v-quick > header"),
        input = get(".v-quick .v-compose textarea"),
        original = get(row);
      const begin = performance.now();
      // A reversal is two movements. Capture both and check each separately.
      const duration = reverse ? 700 : action === "poll" ? 1800 : 500;
      let pointerAt: number | undefined;
      if (action === "hover" || action === "press") {
        get(selector)!.addEventListener(
          action === "press" ? "pointerdown" : "pointerenter",
          () => {
            pointerAt = performance.now();
          },
          { once: true },
        );
      }
      function read() {
        const pane = rect(".v-quick"),
          chat = rect(".v-room > .v-main .v-log"),
          button = get(".v-issues > header button"),
          item = get(row),
          fold = rect(".v-folded .v-fold");
        const arrow = get(".v-folded .v-more > span");
        return {
          t: Math.round(performance.now() - begin),
          sincePointer:
            pointerAt === undefined ? undefined : performance.now() - pointerAt,
          x: pane?.x ?? innerWidth,
          chat: chat && chat.x + chat.width / 2,
          privateCheck: !!get(".workspace-shell[inert]"),
          reading: rect(".v-room > .v-main .v-mine")?.y,
          messages: document.querySelectorAll(".v-room > .v-main .v-mine")
            .length,
          w: get(".v-room > .v-main .v-log")?.clientWidth,
          same:
            header === get(".v-quick > header") &&
            input === get(".v-quick .v-compose textarea"),
          bar: rect(".v-quick > header")?.y,
          composer: rect(".v-quick .v-compose")?.y,
          y: rect(row)?.y,

          glyph: rect(row + " svg")?.x,
          alpha: item && getComputedStyle(item.querySelector("svg g")!).opacity,
          retained: original === item,
          status: item?.querySelector("svg")?.dataset.status,
          nav: rect(".v-rail .v-selected")?.y,
          top: rect("main")?.y,
          page: !!get(".v-issues > header button"),
          height: fold?.height ?? 0,
          angle: arrow
            ? new DOMMatrix(getComputedStyle(arrow).transform).a
            : undefined,
          card: rect(".v-said:has(pre)")?.height,
          actions: !!get(".v-said:has(pre) .v-replies button"),
          result: get(".v-said:has(pre)")?.textContent?.includes(
            "You allowed this once",
          ),
          tint: item && getComputedStyle(item).backgroundColor,
          width: rect(row)?.width,
          scale: button && getComputedStyle(button).scale,
          loading: !!get(".v-quick .v-log [role=status]:not(.v-quiet)"),
          ready: !!get(".v-quick .v-log [data-item]"),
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
          s.x < innerWidth - (rect(".v-quick")?.width ?? 0) * 0.35 &&
          !!get(".v-quick")
        ) {
          get(".v-quick a[aria-label='Close issue']")!.click();
          reverse = false;
        }
      } while (samples.at(-1)!.t < duration);
      return samples;
    },
    { action, selector, reverse, row },
  );
  if (cdp) {
    await cdp.send("Page.stopScreencast");
    recording = false;
    await Promise.all(acknowledged);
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
  const first = progress.findIndex((v) => v > 0.01);
  const last =
    progress.length - 1 - [...progress].reverse().findIndex((v) => v < 0.99);
  expect(frames[last].t - frames[Math.max(0, first - 1)].t).toBeLessThanOrEqual(
    350,
  );
  expect(Math.min(...progress)).toBeGreaterThanOrEqual(-0.02);
  expect(Math.max(...progress)).toBeLessThanOrEqual(1.02);
}
for (const width of [1440, 1000, 390]) {
  test("pane travel and reversal " + width, async ({ page, scene }) => {
    await page.setViewportSize({ width, height: 844 });
    await scene.goto("home");
    await page.locator(link).waitFor();
    if (width > 1180) {
      await page.locator(".v-main > header button[aria-pressed=true]").click();
      await page.locator(".v-side").waitFor({ state: "detached" });
    }
    const open = await record(page, "open" + width, "click");
    expect.soft(open.some((s) => s.loading)).toBe(false);
    const close = await record(
      page,
      "close" + width,
      "click",
      ".v-quick a[aria-label='Close issue']",
    );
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
    const turn = back.findIndex(
      (s) => s.x === Math.min(...back.map((f) => f.x)),
    );
    movement(back.slice(turn), "x");
    expect(back[turn].t).toBeLessThanOrEqual(350);
  });
}
test("switch preserves issue controls", async ({ page, scene }) => {
  await scene.goto("quick");
  await page.locator(".v-quick textarea").waitFor();
  await page.locator(".v-main .v-card a.v-issue").nth(1).waitFor();
  const frames = await record(
    page,
    "switch",
    "click",
    ".v-main .v-card .v-issue:nth-child(2)",
  );
  expect(
    frames.every(
      (s) => s.same && s.x === frames[0].x && s.composer === frames[0].composer,
    ),
  ).toBe(true);
  await expect(page.locator(".v-quick h2")).toContainText("Return 409");
});
test("page and selection", async ({ page, scene }) => {
  await scene.goto("home");
  await page.locator(link).waitFor();
  const frames = await record(page, "page", "click", 'nav a[href$="/issues"]');
  movement(frames, "nav");
  // Count frames, not time: a busy machine draws the first one late.
  const drawn = frames.filter((s) => s.page).slice(0, 3);
  expect(drawn.some((s) => s.top! > 0)).toBe(true);
  expect(Math.max(...frames.map((s) => s.top!))).toBeLessThanOrEqual(8);
});
for (const insert of [false, true]) {
  test(
    insert ? "room for a new row" : "regroup status",
    async ({ page, scene }) => {
      await scene.goto("issues");
      await page.locator(row).waitFor();
      await page.waitForTimeout(350);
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
      expect.soft(frames.every((s) => s.retained)).toBe(true);
      if (!insert) {
        expect(frames.at(-1)!.status).toBe("done");
        expect(new Set(frames.map((s) => s.glyph)).size).toBe(1);
        expect
          .soft(
            frames.some(
              (s) =>
                s.status === "done" &&
                Number(s.alpha) > 0 &&
                Number(s.alpha) < 1,
            ),
          )
          .toBe(true);
      }
      movement(frames, "y");
    },
  );
}
test("fold and chevron", async ({ page, scene }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await scene.goto("issue");
  const toggle = ".v-folded > button";
  await page.locator(toggle).click();
  await expect(page.locator(".v-folded .v-fold")).toHaveCSS("opacity", "1");
  await page.waitForTimeout(350);
  for (const name of ["collapse", "expand"]) {
    const frames = await record(page, name, "click", toggle);
    movement(frames, "height");
    movement(frames, "angle");
  }
  const back = await record(page, "fold-back", "fold", toggle, true);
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
    view: "log",
  });
  await page.locator(".v-said:has(pre) .v-replies button").first().waitFor();
  const frames = await record(
    page,
    "approval",
    "click",
    ".v-said:has(pre) .v-replies button",
  );
  expect.soft(frames.some((s) => s.actions && s.result)).toBe(true);
  expect(frames.at(-1)!.result).toBe(true);
  expect(frames.at(-1)!.actions).toBe(false);
  movement(frames, "card");
});
test("hover and press", async ({ page, scene }) => {
  await scene.goto("issues");
  await page.locator(row).waitFor();
  for (const [name, target] of [
    ["hover", row],
    ["press", ".v-issues > header button"],
  ]) {
    const box = (await page.locator(target).boundingBox())!;
    const run = record(page, name, name, target);
    await page.waitForTimeout(50);
    await page.mouse.move(box.x + 10, box.y + 10);
    if (name === "press") await page.mouse.down();
    const frames = await run;
    expect(new Set(frames.map((s) => s.width)).size).toBe(1);
    const start = frames.find((s) =>
      name === "hover" ? s.tint !== frames[0].tint : Number(s.scale) < 1,
    );
    expect(start!.sincePointer).toBeLessThanOrEqual(100);
    if (name === "hover")
      expect(new Set(frames.map((s) => s.tint)).size).toBeGreaterThan(2);
    else expect(frames.some((s) => Number(s.scale) < 1)).toBe(true);
  }
});
test("loader delay and stable header", async ({ page, scene }) => {
  await scene.goto("home");
  await page.locator(link).waitFor();
  await page.route(
    "**/issues/" + ids.reconnect + "?stream=log",
    async (route) => {
      await page.waitForTimeout(265);
      await route.fallback();
    },
  );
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
  await page.waitForTimeout(350);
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

test("a new message moves the tail in one movement", async ({
  page,
  scene,
}) => {
  const messages = scene.data.departments[0].thread.messages.items;
  messages[3].body = (messages[3].body + "\n").repeat(32);
  await scene.goto("home");
  await page.locator(link).waitFor();
  await page
    .locator(".v-said")
    .filter({ hasText: /Codes now expire/ })
    .waitFor();
  await page.waitForTimeout(350);
  messages.push({
    ...messages[0],
    id: crypto.randomUUID(),
    created_at: now,
    body: "A new question",
  });
  const frames = await record(page, "tail", "poll");
  expect(frames.at(-1)!.messages).toBe(frames[0].messages + 1);
  movement(frames, "reading");
});
