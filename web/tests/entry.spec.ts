import type { Page, Route } from "@playwright/test";
import { href } from "../src/product/routes";
import { inspectLayout } from "./comparison";
import { expect, ids, now, test } from "./scene";

const second = {
  id: "c940691f-19cf-41a3-85a4-1314992bbc48",
  name: "Workshop",
  actor_id: "288b0287-2e5e-4538-8187-0fb7ab375dab",
};
const focus = (page: Page) =>
  page.evaluate(() => window.dispatchEvent(new Event("focus")));

async function holdSession(page: Page) {
  let hold!: (route: Route) => void;
  const received = new Promise<Route>((resolve) => (hold = resolve));
  await page.route("**/api/session", hold, { times: 1 });
  return { received };
}

function workspaceRequests(page: Page) {
  const requests: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith("/api/workspaces")) requests.push(path);
  });
  return requests;
}

for (const ko of [false, true]) {
  test.describe(ko ? "Korean" : "English", () => {
    test.use({
      locale: ko ? "ko-KR" : "en-US",
      colorScheme: ko ? "dark" : "light",
      viewport: { width: ko ? 390 : 1440, height: 900 },
    });

    test("keyboard entry replaces Open with home and Back restores chat and the picker", async ({
      page,
      scene,
    }) => {
      await page.goto("/");
      const picker = page.getByRole("combobox");
      const open = page.getByRole("link", {
        name: ko ? "워크스페이스 열기" : "Open workspace",
      });
      await expect(open).toHaveAttribute(
        "href",
        href(scene.workspace.id, { kind: "open" }),
      );
      await expect(page.locator("main")).toHaveCount(1);
      expect(await inspectLayout(page)).toEqual([]);
      await page.screenshot({
        path:
          "../test-results/web-layout/picker-" +
          (ko ? "390-ko-dark" : "1440-en-light") +
          ".png",
      });
      await picker.focus();
      await page.keyboard.press("Tab");
      await expect(open).toBeFocused();
      await page.keyboard.press("Enter");
      if (ko) await page.locator(".v-roomlink").first().press("Enter");
      const chat = page.getByPlaceholder(
        ko ? "Backend에게 메시지" : "Message Backend",
      );
      await expect(chat).toBeVisible();
      await expect(page).toHaveURL(
        "/" +
          href(scene.workspace.id, { kind: "home", departmentId: ids.backend }),
      );
      await expect(page.locator("main")).toHaveCount(1);
      const reconnect = page
        .locator(".v-room > .v-main")
        .getByRole("link", { name: /Resume runs/ });
      await expect(reconnect).toBeVisible();
      await chat.fill("Keep this draft");
      await reconnect.press("Enter");
      await expect(
        page.getByRole("heading", { name: /Resume runs/ }),
      ).toBeVisible();
      await expect(page.locator("main")).toHaveCount(1);
      await page.goBack();
      await expect(chat).toBeVisible();
      await expect(chat).toHaveValue("Keep this draft");
      await page.goBack();
      if (ko) await page.goBack();
      await expect(picker).toHaveText(scene.workspace.name);
      expect(scene.posts).toEqual([]);
    });

    const chunk = ko ? "entry" : "workspace";
    test(`failed ${chunk} download offers a private, read-only reload of the original link`, async ({
      page,
      scene,
    }) => {
      const requests = workspaceRequests(page);
      const errors: Error[] = [];
      page.on("pageerror", (error) => errors.push(error));
      const asset = `**/assets/${chunk}-*.js`;
      let documents = 0;
      page.on("request", (request) => {
        if (request.resourceType() === "document") documents++;
      });
      await page.route(asset, (route) => route.abort());
      await scene.goto("home");
      await expect(page.getByRole("alert")).toHaveText(
        ko
          ? "Akaito를 불러올 수 없습니다. 페이지를 새로고침해 주세요."
          : "Couldn’t load Akaito. Reload the page to try again.",
      );
      await expect(page.locator("body")).not.toContainText(
        /Mina|Studio|Backend/,
      );
      expect(requests).toEqual([]);
      expect(documents).toBe(1);
      await page.unroute(asset);
      await page
        .getByRole("button", { name: ko ? "다시 시도" : "Try again" })
        .press("Enter");
      await expect(
        page.getByPlaceholder(ko ? "Backend에게 메시지" : "Message Backend"),
      ).toBeVisible();
      expect(documents).toBe(2);
      expect(errors).toEqual([]);
      expect(scene.posts).toEqual([]);
    });
  });
}

test("a signed-out issue link waits for the matching account and supports sign-out from the shell", async ({
  page,
  scene,
}) => {
  const requests = workspaceRequests(page);
  const account = scene.data.account;
  await page.route("**/whoami", (route) => route.fulfill({ status: 401 }), {
    times: 1,
  });
  await page.route("**/identify", (route) =>
    route.fulfill({ json: { next: "password", identifier_display: "mina" } }),
  );
  await page.route("**/password", (route) =>
    route.fulfill({
      json: {
        session: { username: "mina", identity: { id: account.identity_id } },
        return_to: null,
      },
    }),
  );
  const { received } = await holdSession(page);
  await scene.goto("issue");
  const identifier = page.getByLabel("Username or email");
  await identifier.fill("mina");
  await identifier.press("Enter");
  const password = page.getByLabel("Password");
  await password.fill("local-test-only");
  await password.press("Enter");
  const request = await received;
  expect(requests).toEqual([]);
  await request.fulfill({ json: account });
  await expect(page.getByLabel("Title", { exact: true })).toHaveValue(
    /Resume runs/,
  );
  await page.route("**/logout", (route) => route.fulfill({ status: 204 }));
  await page.route("**/whoami", (route) => route.fulfill({ status: 401 }));
  await page.getByRole("button", { name: "Account: Mina" }).press("Enter");
  await page.getByRole("menuitem", { name: "Sign out" }).press("Enter");
  await expect(identifier).toBeVisible();
  await expect(page.locator(".product")).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText(/Backend|Studio|Mina/);
});

test("unowned or malformed links cannot start workspace requests, including after a delayed session", async ({
  page,
  scene,
}) => {
  const requests = workspaceRequests(page);
  const { received } = await holdSession(page);
  await scene.goto("issue");
  const stale = await received;
  const picker = page.getByRole("combobox");
  await page.goto("/" + href(second.id, { kind: "open" }));
  await expect(picker).toHaveText(scene.workspace.name);
  await stale.fulfill({ json: scene.data.account });
  await expect
    .poll(() => stale.request().failure()?.errorText)
    .toContain("ABORTED");
  for (const hash of [
    href(second.id, { kind: "machines" }),
    "#/" + scene.workspace.id + "/home/..",
    "#issue",
  ]) {
    await page.goto("about:blank");
    await page.goto("/" + hash);
    await expect(picker).toHaveText(scene.workspace.name);
  }
  expect(requests).toEqual([]);
});

test("matching malformed identity IDs cannot expose the picker or workspace creation at the root", async ({
  page,
  scene,
}) => {
  // The fixture returns the same ID from whoami and the owned account.
  scene.data.account.identity_id = "person-a";
  const requests = workspaceRequests(page);
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText("check your session");
  await expect(page.getByRole("combobox")).toHaveCount(0);
  await expect(page.getByRole("textbox")).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText(/Mina|Studio/);
  expect(requests).toEqual([]);
});

test("visibility without focus keeps the workspace private and polling paused until the session is verified", async ({
  page,
  scene,
}) => {
  const requests = workspaceRequests(page);
  await scene.goto("welcome");
  const heading = page.getByRole("heading", { name: "Set up Akaito" });
  await expect(heading).toBeVisible();
  const hidden = (value: boolean) =>
    page.evaluate((value) => {
      Object.defineProperty(document, "hidden", { value, configurable: true });
      document.dispatchEvent(new Event("visibilitychange"));
    }, value);
  await hidden(true);
  await page.clock.pauseAt(now + 60_000);
  const before = requests.length;
  const { received } = await holdSession(page);
  await hidden(false);
  const request = await received;
  await expect(page.locator(".workspace-shell[inert]")).toHaveCount(1);
  await expect(heading).toBeHidden();
  await page.clock.runFor(4000);
  expect(requests).toHaveLength(before);
  await request.fulfill({ json: scene.data.account });
  await expect(heading).toBeVisible();
  await page.clock.runFor(1);
  await expect.poll(() => requests[before]).toBe(scene.api + "/departments");
  expect(scene.posts).toEqual([]);
});

test("a focus check hides the entire shell and dialog, then restores the same drafts and selection", async ({
  page,
  scene,
}) => {
  await scene.goto("home");
  const chat = page.getByPlaceholder("Message Backend");
  await chat.fill("Private chat");
  await page.getByRole("button", { name: "New issue" }).press("Enter");
  const title = page.getByLabel("Title", { exact: true });
  await title.fill("Private title");
  await title.press("Home");
  await title.press("Shift+ArrowRight");
  const { received } = await holdSession(page);
  await focus(page);
  const recheck = await received;
  await expect(page.locator(".workspace-shell[inert]")).toHaveCount(1);
  await expect(chat).toBeHidden();
  await expect(title).toBeHidden();
  await expect(page.getByText("Checking your session…")).toBeVisible();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await recheck.fulfill({ json: scene.data.account });
  await expect(title).toBeFocused();
  await expect(title).toHaveValue("Private title");
  await expect(title).toHaveJSProperty("selectionStart", 0);
  await expect(title).toHaveJSProperty("selectionEnd", 1);
  await page.keyboard.press("Escape");
  await expect(chat).toHaveValue("Private chat");
  expect(scene.posts).toEqual([]);
});

test("opening a selection after an account change sends nothing to the former workspace", async ({
  page,
  scene,
}) => {
  const requests = workspaceRequests(page);
  await page.goto("/");
  const open = page.getByRole("link", { name: "Open workspace" });
  await expect(open).toBeVisible();
  scene.data.account.identity_id = second.actor_id;
  scene.data.account.name = "Daniel";
  await open.press("Enter");
  await expect(page.getByRole("alert")).toContainText("different account");
  await expect(page.locator("body")).not.toContainText(/Studio|Mina|Daniel/);
  expect(requests).toEqual([]);
});

test("the workspace menu checks membership again and discards drafts on every workspace switch", async ({
  page,
  scene,
}) => {
  scene.data.account.workspaces.push(second);
  const requests = workspaceRequests(page);
  const api = "/api/workspaces/" + second.id;
  await page.route("**" + api + "/**", (route) => {
    expect(route.request().method()).toBe("GET");
    return route.fulfill({ json: { items: [], next_before: null } });
  });
  await scene.goto("home");
  const chat = page.getByPlaceholder("Message Backend");
  await chat.fill("Do not transfer");
  const { received } = await holdSession(page);
  await page.getByRole("button", { name: "Account: Mina" }).press("Enter");
  await page.getByRole("menuitem", { name: "Workshop" }).press("Enter");
  const check = await received;
  await expect(chat).toHaveCount(0);
  expect(requests.some((path) => path.startsWith(api))).toBe(false);
  await check.fulfill({ json: scene.data.account });
  await expect(
    page.getByRole("heading", { name: "Set up Akaito" }),
  ).toBeVisible();
  await expect(page).toHaveURL("/" + href(second.id, { kind: "welcome" }));
  await page.getByRole("button", { name: "Account: Mina" }).press("Enter");
  await page
    .getByRole("menuitem", { name: "Account and workspaces" })
    .press("Enter");
  const picker = page.getByRole("combobox");
  await expect(picker).toHaveText("Workshop");
  await picker.press("Enter");
  await expect(page.getByRole("option", { name: "Workshop" })).toBeFocused();
  await page.keyboard.press("Home");
  await expect(page.getByRole("option", { name: "Studio" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(picker).toHaveText("Studio");
  // The select restores focus after updating its displayed value.
  await expect(picker).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(
    page.getByRole("link", { name: "Open workspace" }),
  ).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(chat).toHaveValue("");
  expect(scene.posts).toEqual([]);
});

test("a changed actor clears pairing data and an obsolete session reply cannot restore it", async ({
  page,
  scene,
}) => {
  await scene.goto("welcome");
  const generate = page.getByRole("button", { name: "Generate code" });
  await scene.pair(generate);
  const original = structuredClone(scene.data.account);
  const { received } = await holdSession(page);
  await focus(page);
  const stale = await received;
  const code = page.getByText(scene.data.pairing.code, { exact: false });
  await expect(code).toBeHidden();
  scene.workspace.actor_id = second.actor_id;
  await focus(page);
  await expect(generate).toBeVisible();
  await stale.fulfill({ json: original });
  await expect
    .poll(() => stale.request().failure()?.errorText)
    .toContain("ABORTED");
  await expect(code).toHaveCount(0);
  expect(scene.posts).toHaveLength(1);
});

test("malformed memberships close the workspace and a read-only retry starts clean", async ({
  page,
  scene,
}) => {
  await scene.goto("home");
  const chat = page.getByPlaceholder("Message Backend");
  await chat.fill("Discard on failure");
  const workspace = scene.workspace;
  for (const workspaces of [
    [{ ...workspace, actor_id: "../other" }],
    [workspace, { ...workspace, actor_id: second.actor_id }],
  ]) {
    const { received } = await holdSession(page);
    await focus(page);
    const request = await received;
    await request.fulfill({ json: { ...scene.data.account, workspaces } });
    await expect(page.getByRole("alert")).toContainText("load your workspaces");
    await expect(page.locator(".product")).toHaveCount(0);
    await page.getByRole("button", { name: "Try again" }).press("Enter");
    await expect(chat).toHaveValue("");
  }
  scene.data.account.workspaces = [second];
  await focus(page);
  await expect(page.getByRole("combobox")).toHaveText(second.name);
  await expect(page.locator(".product")).toHaveCount(0);
  expect(scene.posts).toEqual([]);
});

test("session expiry in the background removes the active dialog and workspace", async ({
  page,
  scene,
}) => {
  await scene.goto("issues");
  await page.getByRole("button", { name: "New issue" }).press("Enter");
  await page.getByLabel("Title", { exact: true }).fill("Discard on expiry");
  await page.route("**" + scene.api + "/departments", (route) =>
    route.fulfill({ status: 401 }),
  );
  await expect(page.getByLabel("Username or email")).toBeVisible();
  await expect(page.locator(".product")).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(scene.posts).toEqual([]);
});

test("room and issue drafts stay separate across navigation", async ({
  page,
  scene,
}) => {
  await scene.goto("quick");
  const chat = page.getByPlaceholder("Message Backend");
  const comment = page.locator(".v-quick textarea");
  await chat.fill("Backend draft");
  await comment.fill("Only for this issue");
  await page
    .locator(".v-room > .v-main")
    .getByRole("link", { name: /Return 409/ })
    .press("Enter");
  await expect(page.getByRole("heading", { name: /Return 409/ })).toBeVisible();
  await expect(comment).toHaveValue("");
  await expect(chat).toHaveValue("Backend draft");
  await scene.goto({ kind: "home", departmentId: ids.web });
  await expect(page.getByPlaceholder("Message Web")).toHaveValue("");
  await page.goBack();
  await expect(chat).toHaveValue("Backend draft");
  expect(scene.posts).toEqual([]);
});

test("a transient session failure keeps drafts private and reuses a lost write's retry key", async ({
  page,
  scene,
}) => {
  scene.onPost = (_, route) => route.abort();
  await scene.goto("quick");
  const chat = page.getByPlaceholder("Message Backend");
  const comment = page.locator(".v-quick textarea");
  await comment.fill("Private comment");
  await chat.fill("Send only once");
  await chat.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Couldn’t confirm");
  const key = scene.posts[0].headers()["idempotency-key"];
  const { received } = await holdSession(page);
  await focus(page);
  await (await received).fulfill({ status: 503 });
  await expect(page.getByRole("alert")).toContainText("load your workspaces");
  await expect(chat).toBeHidden();
  await expect(comment).toBeHidden();
  const requests = workspaceRequests(page);
  await page.clock.pauseAt(now + 60_000);
  await page.clock.runFor(4000);
  expect(requests).toHaveLength(0);
  const retry = await holdSession(page);
  await page.getByRole("button", { name: "Try again" }).click();
  const check = await retry.received;
  await expect(chat).toBeHidden();
  expect(requests).toHaveLength(0);
  await page.clock.resume();
  await check.fulfill({ json: scene.data.account });
  await expect(chat).toBeVisible();
  expect.soft(await chat.inputValue()).toBe("Send only once");
  expect.soft(await comment.inputValue()).toBe("Private comment");
  expect(scene.posts).toHaveLength(1);
  await chat.fill("Send only once");
  await chat.press("Enter");
  await expect.poll(() => scene.posts.length).toBe(2);
  expect(scene.posts[1].headers()["idempotency-key"]).toBe(key);
});

test("a transient session failure allows keyboard and pointer retry over a private dialog", async ({
  page,
  scene,
}) => {
  await scene.goto("home");
  await page.getByRole("button", { name: "New issue" }).press("Enter");
  const title = page.getByLabel("Title", { exact: true });
  await title.fill("Private title");
  const first = await holdSession(page);
  await focus(page);
  await (await first.received).abort();
  const retry = page.getByRole("button", { name: "Try again" });
  await expect(retry).toBeVisible();
  await expect(title).toBeHidden();
  const next = await holdSession(page);
  await retry.click();
  await (await next.received).fulfill({ status: 503 });
  await expect(retry).toBeVisible();
  await expect(title).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(retry).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Sign out" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(retry).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(title).toBeFocused();
  await expect(title).toHaveValue("Private title");
  expect(scene.posts).toHaveLength(0);
});

test("a session retry with a different identity discards the suspended workspace", async ({
  page,
  scene,
}) => {
  await page.setViewportSize({ width: 390, height: 820 });
  await scene.goto("home");
  const chat = page.getByPlaceholder("Message Backend");
  await chat.fill("Private draft");
  const check = await holdSession(page);
  await focus(page);
  await (await check.received).abort();
  const retry = page.getByRole("button", { name: "Try again" });
  await expect(retry).toBeVisible();
  await expect(page.locator(".workspace-shell[inert]")).toHaveCount(1);
  const requests = workspaceRequests(page);
  scene.data.account.identity_id = second.actor_id;
  await retry.click();
  await expect(page.getByRole("alert")).toContainText("different account");
  await expect(page.locator(".product")).toHaveCount(0);
  expect(requests).toHaveLength(0);
  expect(scene.posts).toHaveLength(0);
});
