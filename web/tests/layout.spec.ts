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
  if (screen === "home" || screen === "issue") {
    // The transcript and workspace index arrive separately. Wait for the
    // linked cards and resolved notice even when the chat is behind an issue.
    await expect(main.locator(".home a.issue")).toHaveCount(4);
    const notice = main.locator(".home a.issue").last();
    await expect(notice).toContainText("Sorrel");
    if (screen === "home" || width > 1180)
      await expect(notice).toBeInViewport();
  }
  switch (screen) {
    case "home":
      await expect(
        main.getByPlaceholder(
          ko ? "Backend님에게 메시지 보내기" : "Message Backend",
        ),
      ).toBeVisible();
      await expect(main.locator(".home .issue")).toContainText([
        ko ? "명령 실행 요청" : "Wants to run a command",
        ko ? "실행 자리가 나면 시작" : "Starts when a slot is free",
      ]);
      if (width <= 820) {
        await expect(
          main.getByRole("link", { name: ko ? "이슈" : "Issues", exact: true }),
        ).toBeVisible();
        await expect(main.locator(".issues")).toBeHidden();
      } else {
        await expect(main.locator(".board a.issue")).toHaveCount(5);
        await expect(
          main.locator(".board").getByText(/Running tests/),
        ).toBeVisible();
      }
      break;
    case "issue":
      await expect(main.locator(".home .issue[aria-current]")).toContainText(
        "Resume runs",
      );
      await expect(
        main
          .locator(".issue-log .run-steps")
          .getByText("cargo test -p daemon reconnect"),
      ).toBeVisible();
      await expect(
        main.getByPlaceholder(
          ko ? "댓글을 쓰거나 @로 멘션하세요" : "Comment, or @ someone",
        ),
      ).toHaveAccessibleDescription(
        ko
          ? "Tansy님에게 바로 전달할 수 있습니다."
          : "Tansy can receive this right away.",
      );
      break;
    case "issues":
      await expect(main.locator("h2")).toHaveText(
        ko ? "모든 이슈" : "All issues",
      );
      await expect(main.locator(".issue-row-title")).toHaveCount(
        scene.data.issues.length,
      );
      break;
    case "inbox":
      await expect(
        main.getByRole("button", { name: ko ? "한 번 허용" : "Allow once" }),
      ).toBeEnabled();
      await expect(main.locator(".run-approval pre")).toHaveText(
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
  const side = width <= 820 ? 0 : 232;
  const content = width - side;
  const board = width > 1180 ? 320 : 280;
  let columns = [content];
  if (screen === "home" && width > 820) columns = [content - board, board];
  if (screen === "issue" && width > 1180)
    columns = [
      Math.round(Math.max(380, content * 0.4)),
      Math.round(Math.min(content - 380, content * 0.6)),
    ];
  const main = page.locator(".workspace-shell > main");
  const frame = await main.evaluate((element) => {
    const { left, width, top, bottom } = element.getBoundingClientRect();
    return {
      left,
      width,
      fullHeight: top === 0 && bottom === innerHeight,
      columns: [...element.children]
        .filter((child) => child.checkVisibility({ visibilityProperty: true }))
        .map((child) => Math.round(child.getBoundingClientRect().width)),
    };
  });
  expect(frame).toEqual({
    left: side,
    width: content,
    fullHeight: true,
    columns,
  });
  await expect(page.locator(".workspace-side")).toBeVisible({
    visible: side > 0,
  });
  if (screen === "home" || screen === "issue") {
    await expect(main.locator(".home")).toBeVisible({
      visible: screen === "home" || width > 1180,
    });
    await expect(
      main.locator(screen === "home" ? ".home .bar" : ".issue-bar"),
    ).toHaveCSS("height", "52px");
  } else {
    await expect(main.locator(".page")).toHaveCSS(
      "width",
      Math.min(
        screen === "issues" ? 880 : screen === "settings" ? 560 : 720,
        content,
      ) + "px",
    );
  }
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
              await expect(
                page.getByRole("button", {
                  name: ko ? "탐색 메뉴 열기" : "Open navigation",
                }),
              ).toHaveCount(width <= 820 && screen !== "settings" ? 1 : 0);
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
        expect(await inspectLayout(page)).toEqual([]);
      });
    }
  }
});
