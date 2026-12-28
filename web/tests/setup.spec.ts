import { href } from "../src/product/routes";
import { expect, ids, now, test } from "./scene";

test("welcome issues a private command on request and removes it at the server deadline", async ({
  page,
  scene,
  baseURL,
}) => {
  await scene.goto("welcome");
  const generate = page.getByRole("button", { name: "Generate code" });
  await expect(generate).toBeVisible();
  await expect(page.getByRole("button", { name: "Create" })).toBeDisabled();
  // Resume the scene’s fixed Date one minute into the lifetime of the code.
  const start = now + 60_000;
  await page.clock.pauseAt(start);
  await page.clock.setSystemTime(start);
  await scene.pair(generate);

  const { code, expires_at } = scene.data.pairing;
  expect(await page.locator("main pre").allTextContents()).toEqual([
    `AKAITO_SERVER='${baseURL}' akaito pair --stdin`,
    "akaito repo add .",
    "akaito service install",
    'AKAITO_CODEX_BIN="$(command -v codex)" akaito service install',
    "akaito run",
  ]);
  await expect(page.getByRole("status")).toContainText("Single use · Expires");
  expect(
    await page.evaluate(
      (secret) =>
        JSON.stringify([localStorage, sessionStorage]).includes(secret),
      code,
    ),
  ).toBe(false);
  const secret = page.getByText(code, { exact: false });
  await page.clock.fastForward(expires_at - start - 1);
  await expect(secret).toBeVisible();
  await page.clock.fastForward(1);
  await expect(page.getByRole("status")).toContainText("Code expired.");
  await expect(secret).toHaveCount(0);
  await expect(generate).toBeEnabled();
  expect(scene.posts).toHaveLength(1);
});

test("welcome clears the code on pairing and waits for a repository before creation", async ({
  page,
  scene,
}) => {
  const [desktop] = scene.data.machines.splice(0);
  scene.data.departments = [];
  scene.data.issues = [];
  scene.data.approvals = [];
  await scene.goto({ kind: "welcome" });
  await scene.pair(page.getByRole("button", { name: "Generate code" }));

  // Pairing precedes registration and the daemon's first connection.
  desktop.paired_at = now;
  scene.data.machines.push({
    ...desktop,
    status: "offline",
    last_seen_at: null,
    repositories: [],
    runtimes: [],
  });
  const status = page.getByRole("status");
  await expect(status).toHaveText("desktop · Offline");
  await expect(
    page.getByText(scene.data.pairing.code, { exact: false }),
  ).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Create" })).toBeDisabled();

  desktop.runtimes = ["fake"];
  scene.data.machines[0] = desktop;
  await expect(status).toHaveText("desktop · Online");
  await page.getByRole("link", { name: "Create" }).click();
  await expect(page).toHaveURL("/" + href(scene.workspace.id, { kind: "new" }));
  await expect(page.getByRole("combobox", { name: "Repository" })).toHaveText(
    "orders-api on desktop",
  );
  await expect(page.getByRole("combobox", { name: "Agent" })).toHaveText(
    "Simulation",
  );
  expect(scene.posts).toHaveLength(1);
});

test.describe("Korean mobile setup", () => {
  test.use({
    locale: "ko-KR",
    hasTouch: true,
    viewport: { width: 390, height: 480 },
  });

  test("the pairing dialog discards the code on dismissal and account change", async ({
    page,
    scene,
  }) => {
    await scene.goto("machines");
    const pair = page.getByRole("button", { name: "머신 연결" });
    const dialog = page.getByRole("dialog", { name: "머신 연결" });
    const generate = dialog.getByRole("button", { name: "코드 생성" });
    await pair.tap();
    await expect(dialog).toContainText(
      "한 번만 사용할 수 있는 코드는 10분 후 만료됩니다.",
    );
    await scene.pair(generate);
    const secret = page.getByText(scene.data.pairing.code, { exact: false });
    await expect(dialog.getByRole("status")).toContainText("일회용 · 만료");
    const run = dialog.getByText("akaito run", { exact: true });
    const close = dialog.getByRole("button", { name: "닫기" });
    await expect(close).not.toBeInViewport();
    await dialog.hover();
    await page.mouse.wheel(0, 900);
    await expect(run).toBeInViewport({ ratio: 0.99 });
    await expect(close).toBeInViewport({ ratio: 0.99 });
    await close.tap();
    await expect(secret).toHaveCount(0);
    await expect(pair).toBeFocused();

    await pair.tap();
    await expect(generate).toBeVisible();
    await expect(secret).toHaveCount(0);
    expect(scene.posts).toHaveLength(1);
    scene.data.pairing.code = "ABCD-EFGH";
    await generate.tap();
    const replacement = page.getByText(scene.data.pairing.code, {
      exact: false,
    });
    await expect(replacement).toBeVisible();
    scene.data.account.identity_id = crypto.randomUUID();
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(page.getByRole("alert")).toContainText("다른 계정");
    await expect(dialog).toHaveCount(0);
    await expect(replacement).toHaveCount(0);
    expect(scene.posts).toHaveLength(2);
  });

  test("creation validates the limit before writing and keeps the draft after a collision", async ({
    page,
    scene,
  }) => {
    await scene.goto({ kind: "new" });
    const name = page.getByLabel("부서 이름", { exact: true });
    const limit = page.getByLabel("동시에 실행할 이슈 수");
    const create = page.getByRole("button", { name: "부서 만들기" });
    await name.fill("Web");
    await limit.fill("256");
    await create.tap();
    await expect(page.getByRole("alert")).toContainText("1부터 255까지");
    await expect(limit).toBeFocused();
    expect(scene.posts).toHaveLength(0);

    await limit.fill("2");
    scene.onPost = async (path, route) => {
      expect(path).toBe("actions");
      expect(route.request().postDataJSON()).toEqual({
        action: "create_department",
        settings: {
          name: "Web",
          coordinator_name: null,
          coordinator: null,
          repository_id: scene.data.machines[0].repositories[0].id,
          runtime: "codex",
          run_limit: 2,
        },
      });
      await route.fulfill({
        status: 409,
        json: { code: "department_name_taken" },
      });
    };
    await create.tap();
    await expect(page.getByRole("alert")).toContainText(
      "이미 사용 중인 부서 이름",
    );
    await expect(name).toHaveValue("Web");
    await expect(create).toBeEnabled();
    expect(scene.posts).toHaveLength(1);
  });
});

test("keyboard revocation defaults to cancel and targets only the confirmed machine", async ({
  page,
  scene,
}) => {
  await scene.goto("machines");
  const options = page.getByRole("button", { name: "Options for home-server" });
  await options.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Revoke home-server?" });
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  await expect(dialog).toContainText("Work may still be running");
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(options).toBeFocused();
  expect(scene.posts).toHaveLength(0);

  const { id } = scene.data.machines[1];
  scene.onPost = async (path, route) => {
    expect(path).toBe(`machines/${id}/revoke`);
    expect(route.request().postDataJSON()).toEqual({});
    await route.fulfill({ json: { id, revoked_at: now } });
  };
  await page.keyboard.press("Enter");
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(
    dialog.getByRole("button", { name: "Revoke access" }),
  ).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(options).toHaveCount(0);
  await expect(page.getByText("Revoked.", { exact: false })).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Options for desktop" }),
  ).toBeEnabled();
  expect(scene.posts).toHaveLength(1);
});

test("retrying a rename with no coordinator override after a lost receipt", async ({
  page,
  scene,
}) => {
  const departmentId = ids.infrastructure;
  const { department } = scene.data.departments.find(
    (row) => row.department.id === departmentId,
  )!;
  const [, storefront] = scene.data.machines[0].repositories;
  const expected_settings = {
    name: department.name,
    coordinator_name: department.coordinator.name,
    coordinator: null,
    repository_id: department.repository.id,
    runtime: department.runtime,
    run_limit: department.run_limit,
  };
  await scene.goto({ kind: "settings", departmentId });
  const coordinator = page.getByLabel("Coordinator name");
  await expect(coordinator).toHaveValue("Atlas");
  await page.getByLabel("Department name", { exact: true }).fill("  개발  ");
  await coordinator.clear();
  await expect(coordinator).toHaveAttribute("placeholder", "개발");
  for (const [field, choice] of [
    ["Repository", "storefront on desktop"],
    ["Agent", "OpenCode"],
  ]) {
    const select = page.getByRole("combobox", { name: field });
    await select.press("Enter");
    await expect(page.getByRole("option", { selected: true })).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(page.getByRole("option", { name: choice })).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(select).toContainText(choice);
    // Radix restores trigger focus asynchronously after the value changes.
    await expect(select).toBeFocused();
  }
  await page.getByLabel("Issues running at once").fill("3");
  scene.onPost = async (path, route) => {
    expect(path).toBe("actions");
    if (scene.posts.length === 1) {
      // The next poll sees the saved values even though the receipt was lost.
      department.name = department.coordinator.name = "개발";
      department.name_overridden = false;
      department.repository.id = storefront.id;
      department.repository.name = storefront.name;
      department.runtime = "opencode";
      department.run_limit = 3;
      return route.abort();
    }
    await route.fulfill({
      json: {
        department_id: departmentId,
        issue_id: null,
        message_id: null,
        run_id: null,
        delivery: null,
      },
    });
  };
  const save = page.getByRole("button", { name: "Save changes" });
  await save.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Couldn’t confirm");
  await expect(
    page.getByRole("heading", { name: "개발 settings" }),
  ).toBeVisible();
  await expect(coordinator).toHaveValue("");
  expect(scene.posts).toHaveLength(1);
  await save.press("Enter");
  await expect(page).toHaveURL(
    "/" + href(scene.workspace.id, { kind: "home", departmentId }),
  );
  await expect(page.getByPlaceholder("Message 개발")).toBeVisible();
  expect(scene.posts).toHaveLength(2);
  for (const post of scene.posts)
    expect(post.postDataJSON()).toEqual({
      action: "save_department",
      expected_settings,
      department_id: departmentId,
      settings: {
        name: "개발",
        coordinator_name: null,
        coordinator: null,
        repository_id: storefront.id,
        runtime: "opencode",
        run_limit: 3,
      },
    });

  expect(scene.posts[1].headers()["idempotency-key"]).toBe(
    scene.posts[0].headers()["idempotency-key"],
  );
});
