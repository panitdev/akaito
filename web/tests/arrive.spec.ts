import { expect, now, test } from "./scene";

test.use({ reducedMotion: "no-preference" });

test("another room replaces this one after it has left", async ({
  page,
  scene,
}) => {
  await scene.goto("home");
  await expect(page.locator(".v-room .v-bubble").first()).toBeVisible();
  await page.evaluate(() => {
    const seen: { left: number; came: number; inert: boolean }[] = [];
    Object.assign(window, { seen });
    const read = () => {
      const old = document.querySelector<HTMLElement>("main[data-left]");
      const main = document.querySelector("main:not([data-left])");
      if (old && main)
        seen.push({
          left: +getComputedStyle(old).opacity,
          came: +getComputedStyle(main).opacity,
          inert: old.inert,
        });
      requestAnimationFrame(read);
    };
    read();
  });
  await page.locator(".v-roomlink:not([aria-current])").first().click();
  await page.waitForFunction(
    () => (window as unknown as { seen: unknown[] }).seen.length > 1,
  );
  await expect(page.locator("main")).toHaveCount(1);
  const seen = await page.evaluate(
    () =>
      (
        window as unknown as {
          seen: { left: number; came: number; inert: boolean }[];
        }
      ).seen,
  );
  expect(seen.every((frame) => frame.inert)).toBe(true);
  // Two rooms are never readable on top of each other.
  expect(
    Math.max(...seen.map((frame) => Math.min(frame.left, frame.came))),
  ).toBeLessThan(0.3);
  await expect(page.locator("main")).toHaveCSS("opacity", "1");
});

test("a reply stays one bubble from its first words until it is saved", async ({
  page,
  scene,
}) => {
  const { attempts, messages } = scene.data.departments[0].thread;
  const run = attempts.items.at(-1)!;
  const reply = messages.items.find((m) => m.run_id === run.id)!;
  const done = { status: run.status, ended_at: run.ended_at };
  messages.items = messages.items.filter((m) => m !== reply);
  Object.assign(run, { status: "running", ended_at: null });
  scene.data.events.set(run.id, [
    {
      seq: 1,
      created_at: now,
      event: { type: "text_delta", text: "The first words" },
    },
  ]);
  await scene.goto("home");
  const bubble = page.locator('[data-item="' + run.id + '"] .v-bubble');
  await expect(bubble).toContainText("The first words");
  await bubble.evaluate((e) => Object.assign(window, { bubble: e }));
  reply.body = "The first words and the rest.";
  Object.assign(run, done);
  messages.items.push(reply);
  await expect(
    page.locator('[data-item="' + reply.id + '"] .v-bubble'),
  ).toContainText("and the rest.", { timeout: 10_000 });
  expect(
    await page.evaluate(
      () => (window as unknown as { bubble: Element }).bubble.isConnected,
    ),
  ).toBe(true);
});

for (const waiting of [false, true])
  test(`a reply comes up whole${waiting ? " above a waiting approval" : ""}`, async ({
    page,
    scene,
  }) => {
    const { messages } = scene.data.departments[0].thread;
    const reply = {
      ...messages.items.find((m) => m.run_id && m.kind === "result")!,
      id: crypto.randomUUID(),
      run_id: null,
      created_at: now,
      body: "The latest reply",
    };
    if (!waiting) scene.data.approvals = [];
    await scene.goto("home");
    await expect(page.locator(".v-room .v-bubble").first()).toBeVisible();
    await page.waitForTimeout(350);
    await page.evaluate((id) => {
      const rows: Record<string, number>[] = [];
      Object.assign(window, { rows });
      const sample = () => {
        const turn = document.querySelector('[data-item="' + id + '"]');
        const log = document.querySelector(".v-room .v-log")!;
        const box = (q: string) =>
          turn!.querySelector(q)!.getBoundingClientRect();
        if (turn)
          rows.push({
            top: turn.getBoundingClientRect().top,
            avatar: box(".v-avatar").top,
            name: box(".v-said > .v-quiet").top,
            bubble: box(".v-bubble").top,
            cut:
              box(".v-theirs").bottom -
              Math.min(
                turn.getBoundingClientRect().bottom,
                log.getBoundingClientRect().bottom,
              ),
            left: log.scrollHeight - log.clientHeight - log.scrollTop,
          });
      };
      // Read where it starts, then what each frame has drawn after the log
      // followed its end.
      const start = new MutationObserver(() => {
        sample();
        if (rows.length) start.disconnect();
      });
      start.observe(document.body, { childList: true, subtree: true });
      const read = () => {
        sample();
        requestAnimationFrame(() => setTimeout(read));
      };
      read();
    }, reply.id);
    messages.items.push(reply);
    await page.waitForFunction(
      () => (window as unknown as { rows: unknown[] }).rows.length > 40,
    );
    const rows = await page.evaluate(
      () => (window as unknown as { rows: Record<string, number>[] }).rows,
    );
    const last = rows.at(-1)!;
    expect(rows[0].top - last.top).toBeGreaterThan(8);
    rows.forEach((row, i) => {
      if (i) expect(row.top).toBeLessThanOrEqual(rows[i - 1].top + 1);
      for (const part of ["avatar", "name", "bubble"])
        expect(
          Math.abs(row[part] - row.top - (last[part] - last.top)),
        ).toBeLessThan(1.5);
      expect(row.cut).toBeLessThan(1);
      expect(row.left).toBeLessThan(2);
    });
  });
