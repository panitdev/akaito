import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";

const firstIdentity = "01943c4b-fdeb-74e6-b315-703e5601a857";
const secondIdentity = "24d6fb76-349b-45eb-993c-6c413bb08c4f";
const user = {
  username: "local-user",
  identity: { id: firstIdentity, display_name: "민아" },
};
const password = "test-only-phrase";
const cookie = "pyratite_session=browser-fixture";
const endpoint = "/auth/v1/";
const { seconds } = JSON.parse(
  readFileSync(new URL("../src/brand/wordmark.json", import.meta.url), "utf8"),
);

test.beforeEach(async ({ page, baseURL }) => {
  let number = 0;
  await page.route("**/*", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    expect(url.origin).toBe(baseURL);
    if (url.pathname === "/api/session") {
      expect(request.method()).toBe("GET");
      expect(await request.headerValue("cookie")).toContain(cookie);
      return route.fulfill({
        json: {
          identity_id: user.identity.id,
          name: user.identity.display_name,
          workspaces: [],
        },
      });
    }
    if (!url.pathname.startsWith(endpoint)) return route.continue();
    expect(url.search).toBe("");
    const path = url.pathname.slice(endpoint.length);
    const step = path.split("/").at(-1);
    if (step === "whoami") {
      return (await request.headerValue("cookie"))?.includes(cookie)
        ? route.fulfill({ json: user })
        : route.fulfill({ status: 401 });
    }
    if (step === "login") {
      expect(request.headers().accept).toBe("application/json");
      return route.fulfill({
        json: {
          flow_id: "flow" + ++number,
          csrf_token: "csrf" + number,
          registration_mode: "open",
        },
      });
    }
    if (step === "registration")
      return route.fulfill({ json: { enabled: true, domain: null } });

    expect(request.method()).toBe("POST");
    if (step === "logout") {
      expect(request.headers()["x-pyratite-csrf"]).toBe("1");
      return route.fulfill({
        status: 204,
        headers: {
          "Set-Cookie": cookie + "; Path=/; HttpOnly; Max-Age=0",
        },
      });
    }
    expect(path).toMatch(
      new RegExp(`^flows/flow${number}/(identify|password|register|totp)$`),
    );
    const body = request.postDataJSON();
    expect(body.csrf_token).toBe("csrf" + number);
    if (step === "identify") {
      return route.fulfill({
        json: { next: "password", identifier_display: body.identifier },
      });
    }
    expect(body).toEqual({
      csrf_token: "csrf" + number,
      ...(step === "totp" ? { code: "123456" } : { password }),
    });
    return route.fulfill({
      status: step === "register" ? 201 : 200,
      json: { session: user, return_to: null },
      headers: { "Set-Cookie": cookie + "; Path=/; HttpOnly; SameSite=Strict" },
    });
  });
});

async function submit(
  page: Page,
  label: string,
  value: string,
  action?: string,
) {
  const field = page.getByLabel(label, { exact: true });
  await field.fill(value);
  const post =
    action && page.waitForRequest((request) => request.method() === "POST");
  await field.press("Enter");
  if (post)
    expect(new URL((await post).url()).pathname).toBe(
      endpoint + "flows/" + action,
    );
}

test("registers with a local username, checks the cookie on reload and signs out", async ({
  page,
}) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Create account" }).press("Enter");
  await submit(page, "Username", "Local-User");
  await expect(page.getByText(user.username)).toBeVisible();
  await expect(page.getByLabel("New password")).toBeFocused();
  await submit(page, "New password", password, "flow1/register");
  await expect(page.getByRole("heading")).toHaveText(
    user.identity.display_name,
  );
  await page.reload();
  await expect(page.getByRole("heading")).toHaveText(
    user.identity.display_name,
  );
  expect(
    await page.evaluate(() => [
      document.cookie,
      localStorage.length,
      sessionStorage.length,
    ]),
  ).toEqual(["", 0, 0]);
  await page.getByRole("button", { name: "Sign out" }).press("Space");
  await expect(page.getByLabel("Username or email")).toBeVisible();
  await page.reload();
  await expect(page.getByLabel("Username or email")).toBeVisible();
});

test("sign-out during creation clears the draft and list before another login", async ({
  page,
}) => {
  const first = {
    id: "2530ad24-122e-4712-a431-4b1601d2ef3e",
    name: "First workspace",
    actor_id: "d26b47dd-1cae-4f79-a765-2e00bbe28fb4",
  };
  await page.route("**/api/session", (route) =>
    route.fulfill({
      json: {
        identity_id: user.identity.id,
        name: user.identity.display_name,
        workspaces: [first],
      },
    }),
  );
  await page.goto("/");
  await submit(page, "Username or email", user.username);
  await submit(page, "Password", password, "flow1/password");
  await expect(page.getByRole("combobox")).toHaveText(first.name);
  let release!: () => void;
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/api/workspaces", async (route) => {
    expect(route.request().headers()["x-akaito-expected-identity"]).toBe(
      user.identity.id,
    );
    await pending;
    await route.fulfill({ status: 401 });
  });
  const posting = page.waitForRequest("**/api/workspaces");
  await submit(page, "New workspace name", "A private draft");
  await posting;
  await expect(
    page.getByRole("button", { name: "Creating workspace…" }),
  ).toBeDisabled();
  await page.getByRole("button", { name: "Sign out" }).press("Enter");
  await expect(page.getByLabel("Username or email")).toBeVisible();
  await expect(page.locator("body")).not.toContainText(/민아|First workspace/);

  const nextUser = {
    username: "daniel",
    identity: { id: secondIdentity, display_name: "Daniel" },
  };
  const nextCookie = "pyratite_session=second-fixture";
  await page.route("**/flow2/password", (route) =>
    route.fulfill({
      json: { session: nextUser, return_to: null },
      headers: {
        "Set-Cookie": nextCookie + "; Path=/; HttpOnly; SameSite=Strict",
      },
    }),
  );
  await page.route("**/whoami", async (route) => {
    expect(await route.request().headerValue("cookie")).toBe(nextCookie);
    return route.fulfill({ json: nextUser });
  });
  await page.route("**/api/session", async (route) => {
    expect(await route.request().headerValue("cookie")).toBe(nextCookie);
    return route.fulfill({
      json: {
        identity_id: nextUser.identity.id,
        name: nextUser.identity.display_name,
        workspaces: [
          {
            id: "c940691f-19cf-41a3-85a4-1314992bbc48",
            name: "Second workspace",
            actor_id: "288b0287-2e5e-4538-8187-0fb7ab375dab",
          },
        ],
      },
    });
  });
  await submit(page, "Username or email", nextUser.username);
  await submit(page, "Password", password, "flow2/password");
  await expect(page.getByRole("heading")).toHaveText(
    nextUser.identity.display_name,
  );
  release();
  await expect(page.getByLabel("New workspace name")).toHaveValue("");
  await page.getByRole("combobox").press("Enter");
  await expect(page.getByRole("option")).toHaveText(["Second workspace"]);
  await expect(page.locator("body")).not.toContainText(/민아|First workspace/);
});

test("disabled registration hides sign-up and accepts a bare username", async ({
  page,
}) => {
  await page.route("**/v1/registration", (route) =>
    route.fulfill({ json: { domain: "panit.so", enabled: false } }),
  );
  await page.goto("/");
  await expect(page.getByText("Registration is closed.")).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Create account" }),
  ).toHaveCount(0);
  const identify = page.waitForRequest("**/flows/flow1/identify");
  await submit(page, "Username or email", user.username);
  expect((await identify).postDataJSON().identifier).toBe(user.username);
  await submit(page, "Password", password, "flow1/password");
  await expect(page.getByRole("heading")).toHaveText(
    user.identity.display_name,
  );
});

test("sign-in survives closed registration and clears invalid credentials", async ({
  page,
}) => {
  await page.route("**/v1/login", (route) =>
    route.fulfill({
      json: {
        flow_id: "flow0",
        csrf_token: "csrf0",
        registration_mode: "closed",
      },
    }),
  );
  await page.route(
    "**/password",
    (route) =>
      route.fulfill({
        status: 401,
        json: { error: "invalid_credentials", message: "raw server error" },
      }),
    { times: 1 },
  );
  await page.goto("/");
  await expect(page.getByText("Registration is closed.")).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Create account" }),
  ).toHaveCount(0);
  await submit(page, "Username or email", user.username);
  await submit(page, "Password", "invalid", "flow0/password");
  await expect(page.getByRole("alert")).toHaveText(
    "Incorrect username or password.",
  );
  await expect(page.getByLabel("Password")).toHaveValue("");
  await expect(page.getByLabel("Password")).toBeFocused();
  await submit(page, "Password", password, "flow0/password");
  await expect(page.getByRole("heading")).toHaveText(
    user.identity.display_name,
  );
});

test("expired bindings restart identification and a second factor completes sign-in", async ({
  page,
}) => {
  await page.route("**/flow1/password", (route) =>
    route.fulfill({ status: 401, json: { error: "invalid_token" } }),
  );
  await page.route("**/flow2/password", (route) =>
    route.fulfill({ json: { status: "totp_required" } }),
  );
  await page.goto("/");
  await submit(page, "Username or email", user.username);
  await submit(page, "Password", password);
  await expect(page.getByLabel("Username or email")).toHaveValue("");
  await submit(page, "Username or email", user.username);
  await submit(page, "Password", password);
  await submit(page, "Authenticator code", "123456");
  await expect(page.getByRole("heading")).toHaveText(
    user.identity.display_name,
  );
});

test("a blocked cookie cannot display a signed-in user", async ({ page }) => {
  await page.route("**/password", (route) =>
    route.fulfill({ json: { session: user, return_to: null } }),
  );
  await page.goto("/");
  await submit(page, "Username or email", user.username);
  await submit(page, "Password", password);
  await expect(page.getByRole("alert")).toContainText("Allow cookies");
  await expect(page.getByRole("button", { name: "Sign out" })).toHaveCount(0);
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByLabel("Username or email")).toBeVisible();
});

test("failed session lookup and logout can be retried", async ({ page }) => {
  await page.route("**/whoami", (route) => route.abort(), { times: 1 });
  await page.route("**/logout", (route) => route.abort(), { times: 1 });
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText("check your session");
  await page.getByRole("button", { name: "Try again" }).click();
  await submit(page, "Username or email", user.username);
  await submit(page, "Password", password);
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("alert")).toContainText("confirm sign-out");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByLabel("Username or email")).toBeVisible();
});

test("editing a rejected username keeps the caret in place", async ({
  page,
}) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Create account" }).click();
  await submit(page, "Username", "a--b");
  await expect(page.getByRole("alert")).toContainText("Single hyphens");
  await expect(page.getByLabel("Username")).toBeFocused();
  for (const key of ["Home", "ArrowRight", "Delete", "x"])
    await page.keyboard.press(key);
  await expect(page.getByLabel("Username")).toHaveValue("ax-b");
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("New password")).toBeFocused();
});

for (const status of [401, 204]) {
  test(`a logout response of ${status} must not hide an active session`, async ({
    page,
  }) => {
    await page.route("**/logout", (route) => route.fulfill({ status }), {
      times: 1,
    });
    await page.goto("/");
    await submit(page, "Username or email", user.username);
    await submit(page, "Password", password);
    const signOut = page.getByRole("button", { name: "Sign out" });
    await signOut.click();
    await expect(page.getByRole("alert")).toContainText("confirm sign-out");
    await expect(page.getByRole("heading")).toHaveText(
      user.identity.display_name,
    );
    await signOut.click();
    await expect(page.getByLabel("Username or email")).toBeVisible();
  });
}

test("malformed session responses offer retries instead of entering an account", async ({
  page,
}) => {
  await page.route("**/whoami", (route) => route.fulfill({ json: {} }), {
    times: 1,
  });
  await page.route("**/password", (route) => route.fulfill({ json: {} }), {
    times: 1,
  });
  await page.goto("/");
  for (let attempt = 0; attempt < 2; attempt++) {
    await expect(page.getByRole("alert")).toContainText("check your session");
    await page.getByRole("button", { name: "Try again" }).click();
    await submit(page, "Username or email", user.username);
    await submit(page, "Password", password);
  }
  const signOut = page.getByRole("button", { name: "Sign out" });
  await expect(signOut).toBeVisible();
  for (const json of [{ identity: { id: " " } }, null]) {
    await page.route("**/whoami", (route) => route.fulfill({ json }), {
      times: 1,
    });
    await signOut.click();
    await expect(signOut).toBeEnabled();
    await expect(page.getByRole("alert")).toContainText("confirm sign-out");
  }
  await signOut.click();
  await expect(page.getByLabel("Username or email")).toBeVisible();
});

test("an account change during sign-out hides both names and allows recovery", async ({
  page,
}) => {
  const sessions = [
    {
      username: "alice",
      identity: { id: firstIdentity, display_name: "Alice" },
    },
    { username: "bob", identity: { id: secondIdentity, display_name: "Bob" } },
  ];
  await page.route(
    "**/whoami",
    (route) => route.fulfill({ json: sessions.shift() }),
    { times: 2 },
  );
  await page.route("**/api/session", (route) =>
    route.fulfill({
      json: { identity_id: firstIdentity, name: "Alice", workspaces: [] },
    }),
  );
  await page.goto("/");
  await expect(page.getByRole("heading")).toHaveText("Alice");
  const signOut = page.getByRole("button", { name: "Sign out" });
  await signOut.click();
  await expect(page.getByRole("alert")).toContainText("different account");
  await expect(page.getByRole("heading")).toHaveCount(0);
  await signOut.click();
  await expect(page.getByLabel("Username or email")).toBeVisible();
});

for (const lookup of ["first check", "retry"]) {
  test(`session identities must match on the ${lookup}`, async ({ page }) => {
    await page.goto("/");
    await submit(page, "Username or email", user.username);
    await expect(page.getByLabel("Password")).toBeVisible();
    await page.route(
      "**/whoami",
      (route) =>
        route.fulfill({
          json: {
            username: "other",
            identity: { id: secondIdentity, display_name: "Other person" },
          },
        }),
      { times: 1 },
    );
    if (lookup === "retry")
      await page.route("**/whoami", (route) => route.abort(), { times: 1 });
    await submit(page, "Password", password);
    if (lookup === "retry")
      await page.getByRole("button", { name: "Try again" }).click();
    await expect(page.getByRole("alert")).toContainText("different account");
    await expect(page.getByRole("heading")).toHaveCount(0);
    await page.getByRole("button", { name: "Sign out" }).click();
    await expect(page.getByLabel("Username or email")).toBeVisible();
  });
}

for (const language of ["en", "ko"]) {
  test.describe(language, () => {
    test.use({ locale: language === "ko" ? "ko-KR" : "en-US" });
    test("sign-in and registration follow the system theme, screen size and language", async ({
      page,
    }) => {
      const create = language === "ko" ? "계정 만들기" : "Create account";
      const signIn = language === "ko" ? "로그인" : "Sign in";
      await page.goto("/");
      await expect(page.locator("html")).toHaveAttribute("lang", language);
      await expect(page.getByRole("button", { name: create })).toBeVisible();
      await page.evaluate(() => document.fonts.ready);
      for (const width of [1440, 1000, 390]) {
        await page.setViewportSize({ width, height: 900 });
        for (const colorScheme of ["light", "dark"] as const) {
          await page.emulateMedia({ colorScheme });
          await expect(page.locator("html")).toHaveCSS(
            "color-scheme",
            colorScheme,
          );
          for (const stage of ["sign-in", "register"]) {
            const name = stage === "sign-in" ? create : signIn;
            expect(
              await page.evaluate(() => document.documentElement.scrollWidth),
            ).toBeLessThanOrEqual(width);
            if (width === 390) {
              const sizes = await page
                .locator("button, input")
                .evaluateAll((elements) =>
                  elements.map((element) => element.clientHeight),
                );
              expect(Math.min(...sizes)).toBeGreaterThanOrEqual(44);
            }
            await page.screenshot({
              path: `../test-results/web-auth/${stage}-${language}-${colorScheme}-${width}.png`,
            });
            await page.getByRole("button", { name }).click();
            await expect(
              page.getByRole("button", {
                name: name === create ? signIn : create,
              }),
            ).toBeVisible();
          }
        }
      }
    });
  });
}

test("the logo is written once and never holds up the form", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.clock.install({ time: 0 });
  await page.clock.pauseAt(1000);
  await page.goto("/");
  const logo = page.getByRole("img", { name: "Akaito" });
  const canvas = page.locator(".wordmark canvas");
  const field = page.getByLabel("Username or email");
  await expect(field).toBeEditable();
  const place = await field.boundingBox();

  const ink = () =>
    canvas.evaluate((element: HTMLCanvasElement) => {
      const { data } = element
        .getContext("2d")!
        .getImageData(0, 0, element.width, element.height);
      let all = 0;
      let red = 0;
      for (let i = 0; i < data.length; i += 4) {
        if (data[i + 3] < 128) continue;
        all++;
        if (data[i] > 180 && data[i + 1] < 90) red++;
      }
      return { all, red };
    });
  const seen = [await ink()];
  // Steps are shares of the whole animation, however long it is set to take.
  const run = (share: number) => page.clock.runFor(share * seconds * 1000);
  const write = async (share: number) => {
    await run(share);
    seen.push(await ink());
  };

  await write(0.145);
  await field.fill(user.username);
  await write(0.145);
  expect(await field.boundingBox()).toEqual(place);
  // The next step of the form leaves the pen where it was.
  await field.press("Enter");
  await expect(page.getByLabel("Password")).toBeFocused();
  await write(0.145);
  await write(0.145);
  expect(seen.at(-1)!.red).toBe(0);
  await write(0.215);
  expect(seen.at(-1)!.red).toBeGreaterThan(50);
  for (let i = 1; i < seen.length; i++)
    expect(seen[i].all).toBeGreaterThan(seen[i - 1].all);
  await expect(logo).toHaveCSS("opacity", "0");

  await run(0.3);
  await expect(canvas).toHaveCount(0);
  await expect(logo).toHaveCSS("opacity", "1");
  await page.getByRole("button", { name: "Change account" }).click();
  await expect(field).toBeVisible();
  await expect(canvas).toHaveCount(0);
  expect(await field.boundingBox()).toEqual(place);
});

test("reduced motion shows the finished logo at once", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("img", { name: "Akaito" })).toHaveCSS(
    "opacity",
    "1",
  );
  await expect(page.locator(".wordmark canvas")).toHaveCount(0);
});
