import type { Route } from "@playwright/test";
import { href } from "../src/product/routes";
import { expect, ids, test } from "./scene";

const home = { kind: "home", departmentId: ids.backend } as const;
const board = { kind: "board", departmentId: ids.backend } as const;
const issue = {
  kind: "issue",
  departmentId: ids.backend,
  issueId: ids.reconnect,
  view: "quick",
} as const;

for (const width of [1181, 1180, 821, 820]) {
  test(`opening an issue preserves the draft and reading position at ${width}px`, async ({
    page,
    scene,
  }) => {
    const { id } = scene.workspace;
    const { title } = scene.data.issues.find(
      ({ issue }) => issue.id === ids.reconnect,
    )!.issue;
    // Read the second prompt while a much longer answer continues below it.
    const [, , prompt, reply] = scene.data.departments[0].thread.messages.items;
    reply.body = (reply.body + "\n").repeat(24);
    await page.setViewportSize({ width, height: 720 });
    await scene.goto("home");
    const chat = page.getByRole("region", { name: "Backend" });
    const draft = chat.getByRole("textbox");
    const card = chat.getByRole("link", { name: title });
    const anchor = chat.getByText(prompt.body, { exact: true });
    const jump = chat.getByRole("button", { name: "Jump to latest" });
    const list = page.getByRole("complementary", {
      name: "Issues in this room",
    });
    await expect(card).toBeVisible();
    await draft.fill("Check the reconnect path");
    // Scroll only the chat, leaving the prompt at the top.
    await anchor.evaluate((node) => {
      const log = node.closest('[role="log"]')!;
      log.scrollTop +=
        node.getBoundingClientRect().top - log.getBoundingClientRect().top;
    });
    await expect(jump).toBeVisible();
    // Compare the prompt, since wrapping changes scrollTop in split view.
    const top = () =>
      anchor.evaluate((node) => node.getBoundingClientRect().top);
    const start = await top();
    async function checkChat() {
      await expect(draft).toHaveValue("Check the reconnect path");
      await expect(draft).toBeEditable();
      await expect(anchor).toBeInViewport();
      await expect(jump).toBeVisible();
      await expect
        .poll(async () => Math.abs((await top()) - start))
        .toBeLessThanOrEqual(1);
    }

    if (width <= 1180) {
      await expect(list).toBeHidden();
      await chat.getByRole("button", { name: /^Issues/ }).press("Enter");
      await expect(page).toHaveURL("/" + href(id, board));
      await expect(chat).toBeVisible({ visible: width > 820 });
    }
    const open = list.getByRole("link", { name: title });
    await expect(open).toHaveAttribute("href", href(id, issue));
    await open.press("Enter");
    await expect(page).toHaveURL("/" + href(id, issue));
    await expect(page.getByRole("heading", { name: title })).toBeVisible();
    await expect(list).toBeHidden();
    if (width > 820) {
      await expect(card).toHaveAttribute("aria-current", "true");
      await checkChat();
    } else await expect(chat).toBeVisible({ visible: width > 820 });

    if (width <= 1180) {
      await page.goBack();
      await expect(page).toHaveURL("/" + href(id, board));
      await list.getByRole("button", { name: "Close issues" }).press("Enter");
    } else {
      await page.getByRole("link", { name: "Close issue" }).press("Enter");
    }
    await expect(page).toHaveURL("/" + href(id, home));
    await expect(list).toBeVisible({ visible: width > 1180 });
    await checkChat();
  });
}

test("a department link keeps focus and its mark through a rename, run count change and insertion", async ({
  page,
  scene,
}) => {
  const { departments } = scene.data;
  const added = departments.pop()!;
  const { department } = departments[0];
  await scene.goto({ kind: "open" });
  const hash = href(scene.workspace.id, home);
  await expect(page).toHaveURL("/" + hash);
  const nav = page.getByRole("complementary", { name: "Rooms" });
  const link = nav.locator(`a[href="${hash}"]`);
  await expect(link).toHaveAttribute("aria-current", "page");
  await link.focus();
  const mark = link.locator(".mark.coordinator");
  const original = await mark.evaluateHandle((node) => ({
    mark: node,
    hue: getComputedStyle(node).getPropertyValue("--h"),
    link: node.closest("a"),
  }));
  async function checkRow(initial: string) {
    const label = link.getByText(department.name, { exact: true });
    await expect(label).toBeVisible();
    await expect(link.locator(".v-count")).toContainText("2");
    await expect(link).toBeFocused();
    await expect(mark).toHaveText(initial);
    expect(
      await mark.evaluate(
        (node, previous) =>
          node === previous.mark &&
          node.closest("a") === previous.link &&
          !!previous.hue &&
          previous.hue === getComputedStyle(node).getPropertyValue("--h"),
        original,
      ),
    ).toBe(true);
    const box = (await mark.boundingBox())!;
    expect(box.x + box.width).toBeLessThan((await label.boundingBox())!.x);
  }
  await checkRow("B");
  department.name = department.coordinator.name = "개발";
  department.active_runs = 1;
  await checkRow("개");
  const before = (await link.boundingBox())!;
  departments.unshift(added);
  await expect(
    nav.getByRole("link", { name: added.department.name }),
  ).toBeVisible();
  await checkRow("개");
  expect((await link.boundingBox())!.y).toBeGreaterThan(before.y);
});

test.describe("Korean mobile navigation", () => {
  test.use({ locale: "ko-KR", viewport: { width: 390, height: 844 } });
  test("Escape closes the account menu and keyboard navigation switches tabs", async ({
    page,
    scene,
  }) => {
    await scene.goto("home");
    await page.getByRole("link", { name: "모든 대화방" }).press("Enter");
    const account = page.getByRole("button", { name: /계정/ });
    await account.press("Enter");
    await expect(page.getByRole("menuitem", { name: "머신" })).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(
      page.getByRole("menuitem", { name: scene.workspace.name }),
    ).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(account).toBeFocused();
    await page
      .getByRole("navigation")
      .getByRole("link", { name: /이슈/ })
      .press("Enter");
    await expect(page).toHaveURL(
      "/" + href(scene.workspace.id, { kind: "issues" }),
    );
    await expect(
      page.getByRole("heading", { name: "확인 필요", exact: true }),
    ).toBeVisible();
    await page.goBack();
    await expect(account).toBeVisible();
    await page.locator(".v-roomlink").first().press("Enter");
    await expect(page).toHaveURL("/" + href(scene.workspace.id, home));
    await expect(page.locator(".v-panel")).toBeHidden();
  });
});

for (const rapid of [false, true]) {
  test(`New issue receives focus after ${rapid ? "rapid" : "keyboard"} grouping by room`, async ({
    page,
    scene,
  }) => {
    if (rapid) await page.emulateMedia({ reducedMotion: "no-preference" });
    await scene.goto("issues");
    const group = page.getByRole("button", { name: "Room", exact: true });
    const trigger = page.getByRole("button", { name: "New issue" });
    await group.press("Enter");
    if (!rapid) {
      await expect(group).toBeFocused();
      await expect(group).toHaveAttribute("aria-pressed", "true");
      await expect(page.locator(".v-groups h3")).toContainText([
        "Backend",
        "Web",
      ]);
    }
    await trigger.press("Enter");
    const dialog = page.getByRole("dialog", { name: "New issue" });
    const title = dialog.getByRole("textbox", { name: "Title" });
    await expect(title).toBeFocused();
    await page.keyboard.type("Follow up");
    await expect(title).toHaveValue("Follow up");
    const department = dialog.getByRole("combobox");
    await department.press("Enter");
    await page.getByRole("option", { name: "Web", exact: true }).press("Enter");
    await expect(department).toHaveText("Web");
    await expect(department).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(trigger).toBeFocused();
    expect(scene.posts).toHaveLength(0);
  });
}

for (const pending of [false, true]) {
  test(`Back from the phone board dismisses a ${pending ? "pending" : "draft"} issue and stays in chat`, async ({
    page,
    scene,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await scene.goto("home");
    const composer = page.getByRole("textbox", { name: "Message Backend" });
    await composer.fill("Keep this draft");
    await page.getByRole("button", { name: /^Issues/ }).press("Enter");
    await expect(page).toHaveURL("/" + href(scene.workspace.id, board));
    await page.getByRole("button", { name: "New issue" }).press("Enter");
    const dialog = page.getByRole("dialog", { name: "New issue" });
    await dialog
      .getByRole("textbox", { name: "Title" })
      .fill("Review the change");
    let pendingAction: Route | undefined;
    if (pending) {
      const submitted = new Promise<Route>((resolve) => {
        scene.onPost = async (path, route) => {
          expect(path).toBe("actions");
          resolve(route);
        };
      });
      await dialog.getByRole("button", { name: "Create issue" }).press("Enter");
      pendingAction = await submitted;
      expect(pendingAction.request().postDataJSON()).toMatchObject({
        action: "create_issue",
        department_id: ids.backend,
        title: "Review the change",
      });
    }
    await page.goBack();
    const url = "/" + href(scene.workspace.id, home);
    await expect(page).toHaveURL(url);
    await expect(dialog).toHaveCount(0);
    await expect(composer).toHaveValue("Keep this draft");
    if (pendingAction) {
      const request = pendingAction.request();
      await pendingAction.fulfill({
        json: {
          department_id: ids.backend,
          issue_id: crypto.randomUUID(),
          message_id: null,
          run_id: null,
          delivery: null,
        },
      });
      await expect
        .poll(() => request.failure()?.errorText)
        .toContain("ABORTED");
      await expect(page).toHaveURL(url);
      await expect(composer).toBeEditable();
    }
    expect(scene.posts).toHaveLength(pending ? 1 : 0);
  });
}

test("a clipped notice label and Tab to an offscreen issue scroll only their panes", async ({
  page,
  scene,
}) => {
  // Compact rows truncate titles. Populate enough real rows to require scrolling.
  for (let i = 0; i < 5; i++) {
    const item = structuredClone(scene.data.issues.at(-1)!);
    item.issue.id = crypto.randomUUID();
    item.issue.number = 100 + i;
    scene.data.issues.push(item);
  }
  await page.setViewportSize({ width: 320, height: 568 });
  const messages = scene.data.departments[0].thread.messages.items;
  messages.push({
    ...messages.at(-1)!,
    id: crypto.randomUUID(),
    source_run_id: crypto.randomUUID(),
    source_status: "canceled",
    source_worker_name: "Juniper",
  });
  await scene.goto("home");
  const log = page.getByRole("log");
  const notice = log.locator(".v-event").last();
  await expect(notice).toBeInViewport();
  await expect(notice).toContainText("Juniper · Stopped · #9");
  const frame = () =>
    page.getByRole("main").evaluate((main) => ({
      document: document.scrollingElement!.scrollTop,
      main: main.scrollTop,
      panes: [...main.querySelectorAll(".v-main")].map(
        (pane) => pane.scrollTop,
      ),
      headers: [...main.querySelectorAll(".v-main > .v-bar")].map(
        (header) => header.getBoundingClientRect().top,
      ),
      composer: main.querySelector("textarea")!.getBoundingClientRect().top,
    }));
  const initial = await frame();
  expect(initial).toMatchObject({ document: 0, main: 0, panes: [0] });
  await log.evaluate((node) => (node.scrollTop = 0));
  await expect(
    log.getByRole("button", { name: "Jump to latest" }),
  ).toBeVisible();
  await expect(log).toHaveJSProperty("scrollTop", 0);
  await notice
    .locator("a")
    .last()
    .evaluate((label) => label.scrollIntoView());
  expect(await frame()).toEqual(initial);
  expect(await log.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);

  await page.getByRole("button", { name: /^Issues/ }).press("Enter");
  const list = page
    .getByRole("complementary", { name: "Issues in this room" })
    .locator(".v-panel");
  const cards = list.getByRole("link");
  await cards.nth(-2).evaluate((node) => node.focus({ preventScroll: true }));
  await expect(list).toHaveJSProperty("scrollTop", 0);
  await expect(cards.last()).not.toBeInViewport();
  await page.keyboard.press("Tab");
  await expect(cards.last()).toBeFocused();
  await expect(cards.last()).toBeInViewport();
  expect(await list.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);
  expect(await frame()).toEqual(initial);
});
