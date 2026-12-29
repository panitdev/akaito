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
