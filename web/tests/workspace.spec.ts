import { expect, test, type Route } from "@playwright/test";

const studio = {
  id: "2530ad24-122e-4712-a431-4b1601d2ef3e",
  name: "Studio",
  actor_id: "d26b47dd-1cae-4f79-a765-2e00bbe28fb4",
};
const second = {
  id: "c940691f-19cf-41a3-85a4-1314992bbc48",
  name: "스튜디오",
  actor_id: "288b0287-2e5e-4538-8187-0fb7ab375dab",
};
const account = {
  identity_id: "01943c4b-fdeb-74e6-b315-703e5601a857",
  name: "Mina",
  workspaces: [studio],
};
const other = {
  identity_id: "24d6fb76-349b-45eb-993c-6c413bb08c4f",
  name: "Daniel",
  workspaces: [second],
};

test.beforeEach(async ({ page, baseURL }) => {
  await page.route("**/*", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    expect(url.origin).toBe(baseURL);
    if (url.pathname === "/auth/v1/whoami") {
      return route.fulfill({
        json: {
          username: "mina",
          identity: { id: account.identity_id, display_name: account.name },
        },
        headers: { "Set-Cookie": "pyratite_session=test; Path=/; HttpOnly" },
      });
    }
    if (url.pathname === "/auth/v1/registration")
      return route.fulfill({ json: { enabled: true, domain: null } });
    if (url.pathname === "/auth/v1/login") {
      return route.fulfill({
        json: {
          flow_id: "flow",
          csrf_token: "token",
          registration_mode: "open",
        },
      });
    }
    if (url.pathname === "/api/session") {
      expect(url.search).toBe("");
      expect(request.method()).toBe("GET");
      expect(await request.headerValue("cookie")).toContain(
        "pyratite_session=test",
      );
      return route.fulfill({ json: account });
    }
    return route.continue();
  });
});

test("creates a workspace with only a trimmed name and selects it by keyboard", async ({
  page,
}) => {
  const workspaces = [studio];
  await page.route("**/api/session", (route) =>
    route.fulfill({ json: { ...account, workspaces } }),
  );
  await page.route("**/api/workspaces", async (route) => {
    const request = route.request();
    expect(request.method()).toBe("POST");
    expect(await request.headerValue("cookie")).toContain(
      "pyratite_session=test",
    );
    expect(request.headers()["x-pyratite-csrf"]).toBe("1");
    expect(request.headers()["x-akaito-expected-identity"]).toBe(
      account.identity_id,
    );
    expect(request.headers()["content-type"]).toBe("application/json");
    expect(request.postDataJSON()).toEqual({ name: second.name });
    workspaces.push(second);
    return route.fulfill({ status: 201, json: second });
  });
  await page.goto("/");
  const picker = page.getByRole("combobox", { name: "Current workspace" });
  await expect(picker).toHaveText("Studio");
  const field = page.getByLabel("New workspace name");
  await field.fill("　 스튜디오 \u0085");
  await field.press("Enter");
  await expect(picker).toHaveText(second.name);
  await expect(field).toHaveValue("");
  await expect(picker).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("option")).toHaveCount(2);
  await expect(page.getByRole("option", { name: second.name })).toBeFocused();
  await page.keyboard.press("Home");
  await expect(page.getByRole("option", { name: studio.name })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(picker).toHaveText("Studio");
  await expect(picker).toBeFocused();
  await expect(field).toBeVisible();
  expect(workspaces).toHaveLength(2);
});

test("same-name workspaces can be distinguished and selected", async ({
  page,
}) => {
  await page.route("**/api/session", (route) =>
    route.fulfill({
      json: {
        ...account,
        workspaces: [studio, { ...second, name: studio.name }],
      },
    }),
  );
  await page.goto("/");
  const picker = page.getByRole("combobox");
  await expect(picker).toContainText(studio.id.slice(-8));
  await picker.click();
  await page
    .getByRole("option")
    .filter({ hasText: second.id.slice(-8) })
    .click();
  await expect(picker).toContainText(second.id.slice(-8));
});

test("enforces Unicode name limits, explains 422, and keeps the draft editable", async ({
  page,
}) => {
  const name = "𠮷".repeat(120);
  let requests = 0;
  await page.route("**/api/workspaces", (route) => {
    requests++;
    expect(route.request().postDataJSON()).toEqual({ name });
    return route.fulfill({ status: 422, body: "raw error" });
  });
  await page.goto("/");
  const field = page.getByLabel("New workspace name");
  await field.fill("　 ");
  await expect(
    page.getByRole("button", { name: "Create workspace" }),
  ).toBeDisabled();
  for (const invalid of [name + "a", "no\tcontrol"]) {
    await field.fill(invalid);
    await field.press("Enter");
    await expect(page.getByRole("alert")).toContainText("1–120");
    await expect(field).toBeFocused();
  }
  expect(requests).toBe(0);
  await field.fill(name);
  await field.press("Enter");
  await expect(page.getByRole("alert")).toHaveText(
    "Use 1–120 characters without control characters.",
  );
  await expect(field).toBeFocused();
  await expect(field).toHaveValue(name);
  await field.press("Home");
  await field.press("Delete");
  await field.press("a");
  await expect(field).toHaveValue("a" + name.slice(2));
  expect(requests).toBe(1);
});

for (const stage of ["initial", "before creation", "after creation"]) {
  test(
    "hides both identities when the session changes " + stage,
    async ({ page }) => {
      let changed = stage === "initial";
      let reads = 0;
      let requests = 0;
      await page.route("**/api/session", (route) => {
        reads++;
        return route.fulfill({ json: changed ? other : account });
      });
      await page.route("**/api/workspaces", (route) => {
        requests++;
        expect(route.request().headers()["x-akaito-expected-identity"]).toBe(
          account.identity_id,
        );
        if (changed) return route.fulfill({ status: 412 });
        changed = true;
        return route.fulfill({ status: 201, json: second });
      });
      await page.goto("/");
      if (!changed) {
        const field = page.getByLabel("New workspace name");
        await field.fill(second.name);
        changed = stage === "before creation";
        await field.press("Enter");
      }
      await expect(page.getByRole("alert")).toContainText("different account");
      expect(requests).toBe(stage === "initial" ? 0 : 1);
      expect(reads).toBe(stage === "after creation" ? 2 : 1);
      await expect(page.getByRole("heading")).toHaveCount(0);
      await expect(page.getByRole("textbox")).toHaveCount(0);
      await expect(page.locator("body")).not.toContainText(
        /Mina|Daniel|Studio|스튜디오/,
      );
      await expect(
        page.getByRole("button", { name: "Sign out" }),
      ).toBeEnabled();
    },
  );
}

for (const stage of ["initial read", "creation", "confirmation"]) {
  test(
    "focus supersedes a delayed " + stage + " without repeating a write",
    async ({ page }) => {
      let changed = false;
      let reads = 0;
      let writes = 0;
      let hold!: (route: Route) => void;
      const delayed = new Promise<Route>((resolve) => {
        hold = resolve;
      });
      await page.route("**/api/session", (route) => {
        reads++;
        if (changed) return route.fulfill({ json: other });
        if (stage === "initial read" || (stage === "confirmation" && writes))
          return hold(route);
        return route.fulfill({ json: account });
      });
      await page.route("**/api/workspaces", (route) => {
        writes++;
        if (stage === "creation") return hold(route);
        return route.fulfill({ status: 201, json: second });
      });
      await page.goto("/");
      if (stage !== "initial read") {
        const field = page.getByLabel("New workspace name");
        await field.fill(second.name);
        await field.press("Enter");
      }
      const stale = await delayed;
      if (stage === "initial read")
        await expect(page.getByRole("status")).toContainText(
          "Loading your workspaces",
        );
      changed = true;
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      const alert = page.getByRole("alert");
      await expect(alert).toContainText("different account");
      await stale.fulfill(
        stage === "creation"
          ? { status: 201, json: second }
          : { json: { ...account, workspaces: [studio, second] } },
      );
      await expect
        .poll(() => stale.request().failure()?.errorText)
        .toContain("ABORTED");
      await expect(alert).toContainText("different account");
      await expect(page.getByRole("textbox")).toHaveCount(0);
      await expect(page.locator("body")).not.toContainText(
        /Mina|Daniel|Studio|스튜디오/,
      );
      expect(writes).toBe(stage === "initial read" ? 0 : 1);
      expect(reads).toBe(stage === "confirmation" ? 3 : 2);
    },
  );
}

for (const stage of ["creation", "confirmation"]) {
  test(
    "same-account focus during " + stage + " preserves the write outcome",
    async ({ page }) => {
      let reads = 0;
      let writes = 0;
      let hold!: (route: Route) => void;
      const delayed = new Promise<Route>((resolve) => {
        hold = resolve;
      });
      await page.route("**/api/session", (route) => {
        reads++;
        if (reads === 1) return route.fulfill({ json: account });
        if (stage === "confirmation" && reads === 2) return hold(route);
        return route.fulfill({
          json: { ...account, workspaces: [studio, second] },
        });
      });
      await page.route("**/api/workspaces", (route) => {
        writes++;
        if (stage === "creation") return hold(route);
        return route.fulfill({ status: 201, json: second });
      });
      await page.goto("/");
      const field = page.getByLabel("New workspace name");
      await field.fill(second.name);
      await field.press("Enter");
      const stale = await delayed;
      const focus = () =>
        page.evaluate(() => window.dispatchEvent(new Event("focus")));
      await focus();
      const picker = page.getByRole("combobox");
      if (stage === "confirmation") {
        await expect(picker).toHaveText(second.name);
        await expect(picker).toBeFocused();
        await expect(field).toHaveValue("");
        await expect(
          page.getByRole("button", { name: "Create workspace" }),
        ).toBeDisabled();
        await stale.fulfill({ json: account });
        await expect(picker).toHaveText(second.name);
      } else {
        const alert = page.getByRole("alert");
        await expect(alert).toContainText("confirm creation");
        await expect(field).toHaveCount(0);
        await stale.fulfill({ status: 201, json: second });
        await focus();
        await expect.poll(() => reads).toBe(3);
        await expect(alert).toContainText("confirm creation");
        await page.getByRole("button", { name: "Try again" }).click();
        await expect(picker).toHaveText(studio.name);
        await picker.press("Enter");
        await expect(page.getByRole("option")).toHaveText([
          studio.name,
          second.name,
        ]);
      }
      expect(writes).toBe(1);
      expect(reads).toBe(stage === "confirmation" ? 3 : 4);
    },
  );
}

for (const path of ["session", "workspaces"]) {
  test(
    "an expired session on /api/" + path + " clears workspace state",
    async ({ page }) => {
      await page.route("**/api/" + path, (route) =>
        route.fulfill({ status: 401 }),
      );
      await page.goto("/");
      if (path === "workspaces") {
        const field = page.getByLabel("New workspace name");
        await field.fill("Private draft");
        await field.press("Enter");
      }
      await expect(page.getByLabel("Username or email")).toHaveValue("");
      await expect(page.locator("body")).not.toContainText(/Mina|Studio/);
      await expect(page.getByRole("combobox")).toHaveCount(0);
    },
  );
}

test("session failures hide names and offer read-only retries", async ({
  page,
}) => {
  await page.route(
    "**/api/session",
    (route) =>
      route.fulfill({ json: { ...account, workspaces: [{ name: "Hidden" }] } }),
    { times: 1 },
  );
  await page.route("**/api/session", (route) => route.abort(), { times: 1 });
  await page.goto("/");
  for (let attempt = 0; attempt < 2; attempt++) {
    await expect(page.getByRole("alert")).toContainText("load your workspaces");
    await expect(page.locator("body")).not.toContainText(/Mina|Studio|Hidden/);
    await page.getByRole("button", { name: "Try again" }).press("Enter");
  }
  await expect(page.getByRole("combobox")).toHaveText(studio.name);
  await page.route("**/api/session", (route) => route.fulfill({ json: other }));
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.getByRole("alert")).toContainText("different account");
  await expect(page.locator("body")).not.toContainText(
    /Mina|Daniel|Studio|스튜디오/,
  );
});

test("unconfirmed creation refreshes the owned list without repeating a POST", async ({
  page,
}) => {
  let requests = 0;
  await page.route("**/api/workspaces", (route) => {
    requests++;
    return route.fulfill({
      status: 201,
      json: { ...second, name: "Private draft" },
    });
  });
  await page.goto("/");
  const field = page.getByLabel("New workspace name");
  await field.fill("Private draft");
  await field.press("Enter");
  await expect(page.getByRole("alert")).toContainText("confirm creation");
  await expect(page.locator("body")).not.toContainText(/Mina|Studio|스튜디오/);
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByRole("combobox")).toHaveText("Studio");
  await expect(field).toHaveValue("Private draft");
  expect(requests).toBe(1);
});

for (const language of ["en", "ko"]) {
  test.describe(language, () => {
    test.use({ locale: language === "ko" ? "ko-KR" : "en-US" });
    test("empty and populated workspace settings match the screen size and language", async ({
      page,
    }) => {
      const korean = language === "ko";
      const screen = {
        ...account,
        name: korean ? "민아" : "Mina",
        workspaces: [] as typeof account.workspaces,
      };
      await page.route("**/api/session", (route) =>
        route.fulfill({ json: screen }),
      );
      const action = page.getByRole("button", {
        name: korean ? "워크스페이스 만들기" : "Create workspace",
      });
      for (const state of ["empty", "owned"]) {
        if (state === "owned")
          screen.workspaces = korean ? [second, studio] : [studio, second];
        await page.goto("/");
        await expect(page.getByRole("heading")).toHaveText(screen.name);
        await expect(action).toBeDisabled();
        if (state === "owned")
          await expect(
            page.getByRole("combobox", {
              name: korean ? "현재 워크스페이스" : "Current workspace",
            }),
          ).toHaveText(screen.workspaces[0].name);
        await page.evaluate(() => document.fonts.ready);
        for (const width of [1440, 1000, 390]) {
          await page.setViewportSize({ width, height: 900 });
          for (const colorScheme of ["light", "dark"] as const) {
            await page.emulateMedia({ colorScheme });
            await expect(page.locator("html")).toHaveCSS(
              "color-scheme",
              colorScheme,
            );
            expect(
              await page.evaluate(() => document.documentElement.scrollWidth),
            ).toBeLessThanOrEqual(width);
            if (width === 390) {
              const sizes = await page
                .locator("button, input")
                .evaluateAll((elements) =>
                  elements.map(
                    (element) => element.getBoundingClientRect().height,
                  ),
                );
              expect(Math.min(...sizes)).toBeGreaterThanOrEqual(44);
            }
            await page.screenshot({
              path: `../test-results/web-workspace/${state}-${language}-${colorScheme}-${width}.png`,
            });
          }
        }
      }
      screen.name = "M".repeat(100);
      const long = "A".repeat(120);
      screen.workspaces = [{ ...studio, name: long }, second];
      await page.reload();
      const picker = page.getByRole("combobox");
      await expect(picker).toHaveText(long);
      await picker.press("Enter");
      await expect(page.getByRole("option")).toHaveCount(2);
      for (const target of await page.getByRole("option").all()) {
        const box = await target.boundingBox();
        expect(box!.height).toBeGreaterThanOrEqual(44);
        expect(box!.x + box!.width).toBeLessThanOrEqual(390);
      }
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth),
      ).toBeLessThanOrEqual(390);
      await page.keyboard.press("Escape");
      await expect(picker).toBeFocused();
      await expect(picker).toHaveCSS("transition-duration", "0s");
    });
  });
}
