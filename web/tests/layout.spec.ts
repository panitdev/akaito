import type { Page } from "@playwright/test";
import { compareLayout, inspectLayout } from "./comparison";
import { expect, test, type Scene, type Screen } from "./scene";

const screens: Screen[] = [
  "home",
  "issue",
  "issues",
  "inbox",
  "machines",
  "settings",
  "welcome",
];

async function openSample(
  page: Page,
  scene: Scene,
  screen: Screen,
  width: number,
  ko: boolean,
) {
  await scene.goto(screen);
  const main = page.getByRole("main");
  switch (screen) {
    case "home":
      await expect(
        main.getByPlaceholder(ko ? "Backend에게 메시지" : "Message Backend"),
      ).toBeVisible();
      await expect(main.locator(".v-log a.v-issue")).toHaveCount(3);
      await expect(main.locator(".v-log a.v-issue")).toContainText([
        ko ? "명령 실행 요청" : "Wants to run a command",
        ko ? "실행 자리가 나면 시작" : "Starts when a slot is free",
      ]);
      await expect(
        main.locator(".v-log .v-said").filter({ hasText: "Sorrel" }),
      ).toBeInViewport();
      await expect(
        main.getByRole("button", { name: ko ? /^이슈 [0-9]/ : /^Issues/ }),
      ).toBeVisible();
      if (width <= 1180) await expect(main.locator(".v-panel")).toBeHidden();
      else {
        await expect(main.locator(".v-panel a.v-issue")).toHaveCount(5);
        await expect(main.locator(".v-panel")).toContainText(
          ko ? "Tansy님이 일하는 중" : "Tansy is working",
        );
      }
      await expect(main).not.toContainText("Running tests");
      break;
    case "issue":
      await expect(
        main.getByLabel(ko ? "제목" : "Title", { exact: true }),
      ).toHaveValue(/Resume runs/);
      await expect(main.locator(".v-change")).toHaveCount(2);
      await expect(
        main.getByPlaceholder(ko ? "댓글 쓰기" : "Write a comment"),
      ).toHaveAccessibleDescription(
        ko ? /^Backend에게 전달/ : /^To Backend\. Mention @Tansy/,
      );
      break;
    case "issues":
      await expect(
        main.getByRole("heading", { name: ko ? "모든 이슈" : "All issues" }),
      ).toBeVisible();
      await expect(main.locator(".v-row")).toHaveCount(
        scene.data.issues.length,
      );
      break;
    case "inbox":
      await expect(
        main.getByRole("button", { name: ko ? "이번만 허용" : "Allow once" }),
      ).toBeEnabled();
      await expect(main.locator(".v-ask pre")).toHaveText(
        scene.data.approvals[0].summary,
      );
      await expect(
        main.getByText(/Codes now expire after ten minutes/),
      ).toBeVisible();
      break;
    case "machines":
      await expect(main.locator("h2")).toHaveText(ko ? "머신" : "Machines");
      await expect(
        main.getByText("home-server", { exact: true }),
      ).toBeVisible();
      await expect(main.getByText("storefront", { exact: true })).toBeVisible();
      break;
    case "settings":
      await expect(main.locator("h2")).toHaveText(
        ko ? "Backend 설정" : "Backend settings",
      );
      await expect(main.locator("#department-name")).toHaveValue("Backend");
      await expect(main.locator("#repository")).toContainText("orders-api");
      await expect(main.locator("#agent")).toContainText("Codex");
      break;
    case "welcome":
      await scene.pair(
        main.getByRole("button", { name: ko ? "코드 생성" : "Generate code" }),
      );
      await expect(
        main.getByText(ko ? "연결 대기 중" : "Waiting for it to connect"),
      ).toBeVisible();
  }
  expect(scene.posts).toHaveLength(screen === "welcome" ? 1 : 0);
}

async function checkColumns(page: Page, screen: Screen, width: number) {
  const room = screen === "home";
  const rail = width > 820 ? 76 : 0;
  const rooms = room && rail ? (width > 1180 ? 304 : 264) : 0;
  const content = width - rail - rooms;
  const main = page.locator(".v-content > main");
  const frame = await main.evaluate((el) => {
    const { left, width, top, bottom } = el.getBoundingClientRect();
    return {
      left,
      width,
      top,
      bottom,
      height: innerHeight,
      columns: [...el.children]
        .filter((child) => child.checkVisibility({ visibilityProperty: true }))
        .map((child) => Math.round(child.getBoundingClientRect().width)),
    };
  });
  expect(frame.left).toBe(rail + rooms);
  expect(frame.width).toBe(content);
  expect(frame.top).toBe(0);
  const fullHeight = width > 820 || room || screen === "issue";
  await expect(page.locator(".v-rail")).toBeVisible({
    visible: width > 820 || !fullHeight,
  });
  if (fullHeight) expect(frame.bottom).toBe(frame.height);
  else expect(frame.bottom).toBeLessThan(frame.height);
  const side = width > 1180 ? (room ? 340 : screen === "issue" ? 320 : 0) : 0;
  expect(frame.columns).toEqual(
    side
      ? [content - side, side]
      : screen === "issues" || screen === "inbox"
        ? [content, content]
        : [content],
  );
  if (room || screen === "issue") {
    await expect(main.locator(".v-main")).toBeVisible();
    if (room || width > 820)
      await expect(main.locator(".v-main > .v-bar")).toHaveCSS(
        "height",
        "64px",
      );
  } else if (screen === "issues" || screen === "inbox") {
    await expect(main.locator(".v-column")).toHaveCSS("max-width", "1080px");
  } else
    await expect(main.locator(".page")).toHaveCSS(
      "width",
      Math.min(screen === "settings" ? 560 : 720, content) + "px",
    );
}

test.describe.configure({ mode: "parallel" });

test.afterEach(async ({ page }) => {
  expect(await page.pageErrors({ filter: "all" })).toEqual([]);
});

for (const locale of ["en-US", "ko-KR"]) {
  for (const colorScheme of ["light", "dark"] as const) {
    test.describe(`${locale} ${colorScheme}`, () => {
      test.use({ locale, colorScheme, timezoneId: "UTC" });
      const ko = locale === "ko-KR";
      for (const width of [1440, 1000, 390]) {
        test(`compare all seven screens with the design at ${width}px`, async ({
          page,
          scene,
        }) => {
          await page.setViewportSize({
            width,
            height: width === 390 ? 844 : 900,
          });
          for (const screen of screens) {
            await test.step(screen, async () => {
              await openSample(page, scene, screen, width, ko);
              const root = page.locator("html");
              await expect(root).toHaveAttribute("lang", ko ? "ko" : "en");
              await expect(root).toHaveCSS("color-scheme", colorScheme);
              expect(
                await root.evaluate((html) => html.classList.contains("dark")),
              ).toBe(colorScheme === "dark");
              if (screen === "home")
                await expect(
                  page.getByRole("link", {
                    name: ko ? "모든 대화방" : "All rooms",
                  }),
                ).toHaveCount(width <= 820 ? 1 : 0);
              if (screen === "settings")
                await expect(
                  page.getByRole("link", {
                    name: ko ? "뒤로" : "Back",
                    exact: true,
                  }),
                ).toBeVisible();
              await checkColumns(page, screen, width);
              // Inspects motion, overflow and touch targets before capture.
              await compareLayout(page, screen);
              if (screen === "issue") {
                for (const view of ["log", "quick"] as const) {
                  await scene.goto(view);
                  await expect(
                    page.getByPlaceholder(
                      ko ? "Tansy에게 메시지" : "Message Tansy",
                    ),
                  ).toHaveAccessibleDescription(
                    ko
                      ? "Tansy님에게 바로 전달할 수 있습니다."
                      : "Tansy can receive this right away.",
                  );
                  await expect(page.locator("main")).not.toContainText(
                    "cargo test -p daemon reconnect",
                  );
                  if (view === "quick") {
                    await expect(
                      page.locator(".v-log .v-issue[aria-current]"),
                    ).toContainText("Resume runs");
                    await expect(page.locator(".v-quick")).toHaveCSS(
                      "width",
                      width <= 820 ? width + "px" : "420px",
                    );
                  }
                  expect.soft(await inspectLayout(page)).toEqual([]);
                  await page.screenshot({
                    path:
                      "../.akaito/runs/web-ux/" +
                      view +
                      "-" +
                      width +
                      "-" +
                      locale +
                      "-" +
                      colorScheme +
                      ".png",
                  });
                }
              }
            });
          }
        });
      }
    });
  }
}

test("chat, board and issue switch columns at 820px and 1180px", async ({
  page,
  scene,
}) => {
  for (const width of [820, 821, 1180, 1181]) {
    await page.setViewportSize({ width, height: 900 });
    for (const screen of ["home", "issue"] as const) {
      await test.step(`${screen} at ${width}px`, async () => {
        await openSample(page, scene, screen, width, false);
        await checkColumns(page, screen, width);
        expect.soft(await inspectLayout(page)).toEqual([]);
      });
    }
  }
});
