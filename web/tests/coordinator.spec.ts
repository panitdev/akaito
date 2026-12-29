import { providerFailure } from "../src/product/labels";
import { mkdirSync, writeFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { expect, ids, now, test, type Scene } from "./scene";
test.describe.configure({ mode: "parallel" });
const config = { provider: "anthropic", model: "claude-opus-5-6" } as const;
const wake = {
  request_id: ids.web,
  daemon_id: "",
  outcome: null,
  ended_at: null,
  run_id: null,
};
async function mock(page: Page, scene: Scene) {
  const data = {
    available: true,
    openai: { configured: false },
    anthropic: { configured: true },
  };
  const calls: string[] = [];
  const api = { data, calls, models: [config.model as string], fail: false };
  await page.route("**/providers**", async (route) => {
    const req = route.request();
    const url = new URL(req.url());
    expect(url.search).toBe("");
    const path = url.pathname.slice(scene.api.length);
    const method = req.method();
    calls.push(method + " " + path);
    if (path === "/providers") return route.fulfill({ json: data });
    if (path.endsWith("/models"))
      return api.fail
        ? route.abort()
        : route.fulfill({ json: { models: api.models } });
    expect(req.headers()).toMatchObject({
      "x-pyratite-csrf": "1",
      "x-akaito-expected-identity": scene.data.account.identity_id,
    });
    const provider = path.endsWith("openai") ? "openai" : "anthropic";
    if (method === "PUT") {
      expect(req.postDataJSON()).toEqual({ key: "test-only-secret" });
      if (api.fail)
        return route.fulfill({
          status: 502,
          json: { code: "test-only-secret" },
        });
    } else expect(method).toBe("DELETE");
    data[provider].configured = method === "PUT";
    return route.fulfill({ json: data[provider] });
  });
  scene.onPost = async (_, route) =>
    route.fulfill({ status: 400, json: { code: "invalid_input" } });
  return api;
}
test("new department keeps edits across a separate key check, filters and accepts unlisted IDs", async ({
  page,
  scene,
}) => {
  const api = await mock(page, scene);
  api.fail = true;
  api.models = [
    "gpt-chat",
    "another",
    "tts-1",
    "whisper-1",
    "gpt-4o-transcribe",
    "text-embedding-3-small",
    "gpt-image-1",
    "omni-moderation-latest",
    "gpt-realtime",
    "dall-e-3",
  ];
  await scene.goto({ kind: "new" });
  await page.locator("#department-name").fill("Orders");
  await page.getByRole("radio", { name: /Run on desktop/ }).press("ArrowDown");
  const password = page.getByLabel("OpenAI API key", { exact: true });
  await expect(password).toHaveAttribute("type", "password");
  await expect(password).toHaveAttribute("autocomplete", "off");
  expect(
    await password.evaluate((el: HTMLInputElement) => el.form === null),
  ).toBe(true);
  await password.fill("test-only-secret");
  await password.press("Enter");
  await expect(page.getByRole("alert")).toContainText("verify");
  await expect(page.locator("body")).not.toContainText("test-only-secret");
  api.fail = false;
  await page
    .getByRole("button", { name: "Check and save", exact: true })
    .click();
  const model = page.locator("#model");
  await expect(model).toBeFocused();
  await expect(model).toHaveValue("");
  await expect(password).toHaveCount(0);
  expect(scene.posts).toHaveLength(0);
  await model.click();
  await expect(page.getByRole("option")).toHaveText(["gpt-chat", "another"]);
  await model.fill("chat");
  await expect(page.getByRole("option")).toHaveCount(1);
  await model.press("ArrowDown");
  await model.press("Enter");
  await expect(model).toHaveValue("gpt-chat");
  await model.fill("custom-id");
  await page.getByRole("button", { name: "Create department" }).click();
  await expect.poll(() => scene.posts.length).toBe(1);
  expect(scene.posts[0].postDataJSON().settings).toMatchObject({
    name: "Orders",
    coordinator: { provider: "openai", model: "custom-id" },
  });
  expect(
    await page.evaluate(() =>
      JSON.stringify([localStorage, sessionStorage, location.href]),
    ),
  ).not.toContain("test-only-secret");
});
for (const fail of [true, false])
  test(
    "saved selection survives " + (fail ? "a failed list" : "a missing model"),
    async ({ page, scene }) => {
      const api = await mock(page, scene);
      api.models = ["other"];
      api.fail = fail;
      const d = scene.data.departments[0].department;
      d.coordinator_config = config;
      await scene.goto("settings");
      await expect(page.locator("#model")).toHaveValue(config.model);
      await expect(page.locator("#model-info")).toContainText(
        fail ? "Couldn’t load" : "not listed",
      );
      await page.locator("#department-name").fill("Orders");
      await page.getByRole("button", { name: "Save changes" }).click();
      await expect.poll(() => scene.posts.length).toBe(1);
      expect(scene.posts[0].postDataJSON()).toMatchObject({
        settings: { coordinator: config },
        expected_settings: { coordinator: config },
      });
      d.coordinator_config = { ...config, model: "elsewhere" };
      await expect(page.getByText(/Settings changed elsewhere/)).toBeVisible();
      await expect(page.locator("#model")).toHaveValue(config.model);
    },
  );
test("disabled instance hides choices except to switch back", async ({
  page,
  scene,
}) => {
  const api = await mock(page, scene);
  api.data.available = false;
  await scene.goto("settings");
  await expect(page.locator("#department-name")).toBeVisible();
  await expect(page.getByRole("radio")).toHaveCount(0);
  scene.data.departments[0].department.coordinator_config = config;
  await page.reload();
  await expect(page.getByText(/disabled on this instance/)).toContainText(
    config.model,
  );
  await page.getByRole("radio", { name: /Run on desktop/ }).check();
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect.poll(() => scene.posts.length).toBe(1);
  expect(scene.posts[0].postDataJSON()).toMatchObject({
    settings: { coordinator: null },
    expected_settings: { coordinator: config },
  });
});
test("manage keys without submitting, name every affected department and confirm removal", async ({
  page,
  scene,
}) => {
  const { calls } = await mock(page, scene);
  for (const d of scene.data.departments)
    d.department.coordinator_config = config;
  await scene.goto("settings");
  const open = page.getByRole("button", {
    name: "Manage API keys",
    exact: true,
  });
  await open.click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: /Add · OpenAI/ }).click();
  await dialog.locator("input").fill("test-only-secret");
  await dialog
    .getByRole("button", { name: "Check and save", exact: true })
    .click();
  await expect(
    dialog.getByRole("button", { name: /Replace · OpenAI/ }),
  ).toBeVisible();
  await dialog.getByRole("button", { name: /Replace · Anthropic/ }).click();
  await dialog.locator("input").fill("test-only-secret");
  await dialog
    .getByRole("button", { name: "Check and save", exact: true })
    .click();
  await expect(page.locator("#model")).toBeFocused();
  await expect
    .poll(() => calls.filter((c) => c.endsWith("/models")).length)
    .toBe(2);
  await open.click();
  await dialog.getByRole("button", { name: /Delete · Anthropic/ }).click();
  await expect(dialog.getByRole("alert")).toContainText(
    "Backend, Web, Infrastructure",
  );
  expect(calls).not.toContain("DELETE /providers/anthropic");
  await dialog
    .getByRole("button", { name: "Confirm deletion", exact: true })
    .click();
  await expect(
    dialog.getByRole("button", { name: /Add · Anthropic/ }),
  ).toBeVisible();
  await dialog.getByRole("button", { name: "Close", exact: true }).click();
  await expect(page.getByText("Model: " + config.model)).toBeVisible();
  expect(scene.posts).toHaveLength(0);
});
test("offline server chat, cancellation by request ID and wake outcomes", async ({
  page,
  scene,
}) => {
  const d = scene.data.departments[0];
  d.department.coordinator_config = config;
  scene.data.machines[0].status = "offline";
  const request = { ...wake, daemon_id: d.department.repository.daemon_id };
  d.pending_wakeup = request;
  scene.onPost = async (_, route) => {
    d.pending_wakeup = null;
    await route.fulfill({
      json: {
        department_id: ids.backend,
        issue_id: null,
        message_id: null,
        run_id: null,
        delivery: null,
      },
    });
  };
  await scene.goto("home");
  await expect(page.getByPlaceholder("Message Backend")).toBeVisible();
  await expect(page.locator("main")).not.toContainText(config.model);
  await expect(page.getByText(/Will resume when desktop/)).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByText(/Workers can start/)).toBeVisible();
  expect(scene.posts[0].postDataJSON()).toEqual({
    action: "cancel_wakeup",
    department_id: ids.backend,
    request_id: ids.web,
  });
  await page.getByPlaceholder("Message Backend").fill("Hello");
  for (const outcome of ["expired", "revoked", "fired"] as const) {
    d.last_wakeup = {
      ...request,
      outcome,
      ended_at: now,
      run_id: outcome === "fired" ? d.thread.attempts.items[1].id : null,
    };
    await expect(
      page.getByText(
        {
          expired: /Wake-up expired/,
          revoked: /Wake-up canceled/,
          fired: /machine reconnected and work resumed/,
        }[outcome],
      ),
    ).toBeVisible();
  }
});

for (const locale of ["ko-KR", "en-US"])
  test.describe(locale, () => {
    test.use({ locale });
    const ko = locale === "ko-KR";
    test("failures are actionable and replace only failed result messages", async ({
      page,
      scene,
    }) => {
      const d = scene.data.departments[0];
      d.department.coordinator_config = config;
      const run = d.thread.attempts.items[1];
      run.status = "failed";
      const result = d.thread.messages.items.find((m) => m.run_id === run.id)!;
      for (const [code, body] of Object.entries({
        key_rejected: "API key rejected. API 키가 거부되었습니다.",
        limit_reached: "Limit reached. 사용 한도에 도달했습니다.",
        model_unavailable: "Model unavailable. 모델을 사용할 수 없습니다.",
        provider_unreachable:
          "Provider unreachable. 제공업체에 연결할 수 없습니다.",
      })) {
        result.body = body;
        await scene.goto("home");
        const line = page.locator(".v-said").filter({
          hasText: providerFailure(body, ko ? "ko" : "en")!.message,
        });
        await expect(line).toBeVisible();
        await expect(line).toContainText(ko ? /[가-힣]/ : /[a-z]/);
        await expect(page.locator("main")).not.toContainText(body);
        if (code === "key_rejected" || code === "model_unavailable")
          await expect(
            line.getByRole("link", {
              name: ko ? "부서 설정" : "Department settings",
            }),
          ).toHaveAttribute("href", /settings/);
      }
    });
    if (ko)
      for (const width of [390, 1280])
        for (const colorScheme of ["light", "dark"] as const)
          test(
            "draft screens " + width + " " + colorScheme,
            async ({ page, scene }) => {
              await page.setViewportSize({ width, height: 900 });
              await page.emulateMedia({ colorScheme });
              const { data } = await mock(page, scene);
              const d = scene.data.departments[0];
              d.department.coordinator_config = config;
              const shot = async (name: string) => {
                await page.evaluate(() => document.fonts.ready);
                expect(
                  await page.evaluate(() =>
                    [
                      ...document.querySelectorAll(".scroll, .key-dialog,body"),
                    ].every((el) => el.scrollWidth <= el.clientWidth),
                  ),
                ).toBe(true);
                await page.screenshot({
                  path:
                    "../.akaito/runs/coordinator3/app-" +
                    width +
                    "-" +
                    colorScheme +
                    "-" +
                    name +
                    ".png",
                });
              };
              await scene.goto("settings");
              await expect(page.locator("#model")).toHaveValue(config.model);
              await shot("settings");
              await page
                .getByRole("button", { name: "API 키 관리", exact: true })
                .click();
              await expect(page.getByRole("dialog")).toBeVisible();
              await shot("keys");
              await page
                .getByRole("button", { name: "닫기", exact: true })
                .click();
              await page.locator("#provider").click();
              await page.getByRole("option", { name: "OpenAI" }).click();
              await expect(
                page.locator('input[type="password"]'),
              ).toBeVisible();
              await shot("settings-key");
              await page.locator(".place").first().click();
              await expect(page.locator(".server-fields")).toHaveCSS(
                "height",
                "0px",
              );
              await shot("settings-machine");
              expect(data.openai.configured).toBe(false);
              d.pending_wakeup = {
                ...wake,
                daemon_id: d.department.repository.daemon_id,
              };
              scene.data.machines[0].status = "offline";
              await scene.goto("home");
              await expect(
                page.locator(".v-notice").filter({ hasText: "desktop" }),
              ).toContainText("desktop");
              await shot("wake");
            },
          );
  });
test.describe("spring", () => {
  test.use({ reducedMotion: "no-preference" });
  test("server fields reverse from intermediate height", async ({
    page,
    scene,
  }) => {
    await mock(page, scene);
    await scene.goto("settings");
    await expect(page.getByRole("radio")).toHaveCount(2);
    const dir = "../.akaito/runs/coordinator3/height";
    const cdp = process.env.AKAITO_FRAMES
      ? await page.context().newCDPSession(page)
      : null;
    if (cdp) {
      mkdirSync(dir, { recursive: true });
      let i = 0;
      cdp.on("Page.screencastFrame", ({ data, sessionId }) => {
        void cdp.send("Page.screencastFrameAck", { sessionId });
        writeFileSync(
          dir + "/" + String(i++).padStart(3, "0") + ".jpg",
          Buffer.from(data, "base64"),
        );
      });
      await cdp.send("Page.startScreencast", {
        format: "jpeg",
        quality: 85,
        everyNthFrame: 1,
      });
    }
    const samples = await page.evaluate(async () => {
      const [local, remote] =
        document.querySelectorAll<HTMLInputElement>(".place input");
      const fields = document.querySelector<HTMLElement>(".server-fields")!;
      const values: number[] = [];
      for (const [target, ms] of [
        [remote, 90],
        [local, 80],
        [remote, 380],
      ] as const) {
        target.click();
        const start = performance.now();
        do {
          await new Promise(requestAnimationFrame);
          values.push(fields.offsetHeight);
        } while (performance.now() - start < ms);
      }
      return values;
    });
    if (cdp) {
      await cdp.send("Page.stopScreencast");
      await cdp.detach();
      writeFileSync(dir + "/samples.json", JSON.stringify(samples));
    }
    const full = samples.at(-1)!;
    expect(
      samples.some((h, i) => h > 0 && h < full && h < samples[i - 1]),
    ).toBe(true);
    expect(
      samples.some((h, i) => h > 0 && h < full && h > samples[i - 1]),
    ).toBe(true);
  });
});

test("phone key replacement restores model focus and leaving clears an unsaved password", async ({
  page,
  scene,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mock(page, scene);
  scene.data.departments[0].department.coordinator_config = config;
  await scene.goto("settings");
  await page.getByRole("button", { name: "Manage API keys" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: /Replace · Anthropic/ }).click();
  await dialog.locator("input").fill("test-only-secret");
  await dialog.getByRole("button", { name: "Check and save" }).click();
  await expect(page.locator("#model")).toBeFocused();
  await page.locator("#provider").click();
  await page.getByRole("option", { name: "OpenAI" }).click();
  const field = page.locator('input[type="password"]');
  await field.fill("not-submitted");
  const old = await field.elementHandle();
  await page.getByRole("link", { name: "Back", exact: true }).click();
  await expect(field).toHaveCount(0);
  expect(await old!.evaluate((el) => (el as HTMLInputElement).value)).toBe("");
});

test("switching back restores the saved model and empty IDs focus the model", async ({
  page,
  scene,
}) => {
  const api = await mock(page, scene);
  api.data.openai.configured = true;
  scene.data.departments[0].department.coordinator_config = config;
  await scene.goto("settings");
  const model = page.locator("#model");
  for (const provider of ["OpenAI", "Anthropic"]) {
    await page.locator("#provider").click();
    await page.getByRole("option", { name: provider }).click();
    await expect(model).toHaveValue(provider === "OpenAI" ? "" : config.model);
  }
  await model.fill(" ");
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(model).toBeFocused();
  await expect(model).toHaveAccessibleDescription(/Enter a model ID/);
  expect(scene.posts).toHaveLength(0);
});
