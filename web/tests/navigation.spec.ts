import type { Route } from "@playwright/test";
import { href } from "../src/product/routes";
import { expect, ids, test } from "./scene";

const home = { kind: "home", departmentId: ids.backend } as const;
const board = { kind: "board", departmentId: ids.backend } as const;
const issue = {
  kind: "issue",
  departmentId: ids.backend,
  issueId: ids.reconnect,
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
    const chat = page.getByRole("region", { name: "Chat with Backend" });
    const draft = chat.getByRole("textbox");
    const card = chat.getByRole("link", { name: title });
    const anchor = chat.getByText(prompt.body, { exact: true });
    const jump = chat.getByRole("button", { name: "Jump to latest" });
    const list = page.getByRole("complementary", { name: "Backend issues" });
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

    if (width <= 820) {
      await expect(list).toBeHidden();
      await chat
        .getByRole("link", { name: "Issues", exact: true })
        .press("Enter");
      await expect(page).toHaveURL("/" + href(id, board));
      await expect(chat).toBeHidden();
    }
    const open = list.getByRole("link", { name: title });
    await expect(open).toHaveAttribute("href", href(id, issue));
    await open.press("Enter");
    await expect(page).toHaveURL("/" + href(id, issue));
    await expect(page.getByRole("heading", { name: title })).toBeVisible();
    await expect(list).toBeHidden();
    if (width > 1180) {
      await expect(card).toHaveAttribute("aria-current", "true");
      await checkChat();
    } else await expect(chat).toBeHidden();

    if (width <= 820) {
      await page.goBack();
      await expect(page).toHaveURL("/" + href(id, board));
      await list.getByRole("link", { name: "Back to chat" }).press("Enter");
    } else {
      await page.getByRole("link", { name: "Close issue" }).press("Enter");
    }
    await expect(page).toHaveURL("/" + href(id, home));
    await expect(list).toBeVisible({ visible: width > 820 });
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
  const nav = page.getByRole("navigation", { name: "Departments" });
  const link = nav.locator(`a[href="${hash}"]`);
  await expect(link).toHaveAttribute("aria-current", "page");
  await link.focus();
  const mark = link.locator(".mark.coordinator");
  const original = await mark.evaluateHandle((node) => ({
    mark: node,
    link: node.closest("a"),
  }));
  async function checkRow(initial: string) {
    const label = link.getByText(department.name, { exact: true });
    await expect(label).toBeVisible();
    await expect(
      link.getByText(String(department.active_runs), { exact: true }),
    ).toBeVisible();
    await expect(link).toBeFocused();
    await expect(mark).toHaveText(initial);
    expect(
      await mark.evaluate(
        (node, previous) =>
          node === previous.mark && node.closest("a") === previous.link,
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
  test("Escape closes one layer at a time and keyboard navigation closes the drawer", async ({
    page,
    scene,
  }) => {
    await scene.goto("home");
    const opener = page.getByRole("button", { name: "탐색 메뉴 열기" });
    const drawer = page.getByRole("dialog", { name: "탐색 메뉴" });
    const workspace = drawer.getByRole("button", {
      name: scene.workspace.name,
    });
    await opener.press("Enter");
    await expect(workspace).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(
      page.getByRole("menuitem", { name: scene.workspace.name }),
    ).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(
      page.getByRole("menuitem", { name: "계정 및 워크스페이스" }),
    ).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(workspace).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(drawer).toBeHidden();
    await expect(opener).toBeFocused();

    await page.keyboard.press("Enter");
    await expect(workspace).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(
      drawer.getByRole("button", { name: "탐색 메뉴 닫기" }),
    ).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(drawer.getByRole("link", { name: /확인 필요/ })).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(drawer).toBeHidden();
    await expect(page).toHaveURL(
      "/" + href(scene.workspace.id, { kind: "inbox" }),
    );
    await expect(
      page.getByRole("heading", { name: "확인 필요" }),
    ).toBeVisible();
    // If navigation replaced the old opener, Tab must reach the new one.
    if (await page.evaluate(() => document.activeElement === document.body))
      await page.keyboard.press("Tab");
    await expect(opener).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(workspace).toBeFocused();
    await page.goBack();
    await expect(page).toHaveURL("/" + href(scene.workspace.id, home));
    await expect(drawer).toBeHidden();
    await expect(opener).toBeFocused();
  });
});

for (const rapid of [false, true]) {
  test(`New issue receives focus after ${rapid ? "rapid" : "keyboard"} department filtering`, async ({
    page,
    scene,
  }) => {
    if (rapid) await page.emulateMedia({ reducedMotion: "no-preference" });
    await scene.goto("issues");
    const filter = page.getByRole("button", { name: "All departments" });
    // The closing filter still marks its siblings aria-hidden during the exit animation.
    const trigger = page.getByRole("button", {
      name: "New issue",
      includeHidden: rapid,
    });
    const menu = page.getByRole("menu", { includeHidden: true });
    const all = page.getByRole("menuitemradio", { name: "All departments" });
    const web = page.getByRole("menuitemradio", { name: "Web", exact: true });
    const dialog = page.getByRole("dialog", { name: "New issue" });
    const title = dialog.getByRole("textbox", { name: "Title" });
    await filter.press("Enter");
    await expect(all).toBeFocused();
    if (rapid) {
      // Hold the exit animation until focus has moved into the new dialog.
      const pause = await page.addStyleTag({
        content:
          '.issue-filters[data-state="closed"] { animation-play-state: paused !important; }',
      });
      await web.press("Enter");
      await trigger.press("Enter");
      await expect(title).toBeFocused();
      await expect(menu).toHaveAttribute("data-state", "closed");
      await pause.evaluate((style) => style.parentNode!.removeChild(style));
    } else {
      await page.keyboard.press("Escape");
      await expect(filter).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(all).toBeFocused();
      await page.keyboard.press("ArrowDown");
      await expect(
        page.getByRole("menuitemradio", { name: "Backend" }),
      ).toBeFocused();
      await page.keyboard.press("ArrowDown");
      await expect(web).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(
        page.getByRole("button", { name: "Web", exact: true }),
      ).toBeFocused();
      await page.keyboard.press("Tab");
      await expect(trigger).toBeFocused();
      await page.keyboard.press("Enter");
    }
    await expect(dialog.getByRole("combobox")).toHaveText("Web");
    await expect(menu).toHaveCount(0);
    await expect(title).toBeFocused();
    await page.keyboard.type("Follow up");
    await expect(title).toHaveValue("Follow up");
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
    await page
      .getByRole("link", { name: "Issues", exact: true })
      .press("Enter");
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
    source_status: "canceled",
    source_worker_name: "Juniper",
  });
  await scene.goto("home");
  const log = page.getByRole("log");
  const notice = log.locator(".home-notice");
  await expect(notice).toBeInViewport();
  await expect(notice).toContainText("#9 · Juniper · Stopped");
  const frame = () =>
    page.getByRole("main").evaluate((main) => ({
      document: document.scrollingElement!.scrollTop,
      main: main.scrollTop,
      panes: [...main.querySelectorAll(".pane")].map((pane) => pane.scrollTop),
      headers: [...main.querySelectorAll(".bar")].map(
        (header) => header.getBoundingClientRect().top,
      ),
      composer: main.querySelector("textarea")!.getBoundingClientRect().top,
    }));
  const initial = await frame();
  expect(initial).toMatchObject({ document: 0, main: 0, panes: [0, 0] });
  await log.evaluate((node) => (node.scrollTop = 0));
  await expect(
    log.getByRole("button", { name: "Jump to latest" }),
  ).toBeVisible();
  await expect(log).toHaveJSProperty("scrollTop", 0);
  await notice
    .locator(".sr-only")
    .last()
    .evaluate((label) => label.scrollIntoView());
  expect(await frame()).toEqual(initial);
  expect(await log.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);

  await page.getByRole("link", { name: "Issues", exact: true }).press("Enter");
  const list = page
    .getByRole("complementary", { name: "Backend issues" })
    .locator(".scroll");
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
