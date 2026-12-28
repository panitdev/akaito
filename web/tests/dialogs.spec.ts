import { expect, test } from "./scene";

for (const locale of ["en-US", "ko-KR"]) {
  test.describe(locale, () => {
    test.use({ locale });
    const ko = locale === "ko-KR";
    const cancel = ko ? "취소" : "Cancel";
    const fresh = ko ? "새로 시작" : "Start fresh";
    const pair = ko ? "머신 연결" : "Pair a machine";
    const close = ko ? "닫기" : "Close";
    const generate = ko ? "코드 생성" : "Generate code";

    for (const width of [390, 1440]) {
      test(`machine and worker dialogs keep keyboard focus at ${width}px`, async ({
        page,
        scene,
      }) => {
        await page.setViewportSize({
          width,
          height: width === 390 ? 480 : 900,
        });

        const dialog = page.getByRole("dialog");
        const button = (name: string) =>
          dialog.getByRole("button", { name, exact: true });

        async function check(trigger: string, first: string, second: string) {
          const opener = page.getByRole("button", {
            name:
              trigger === fresh
                ? ko
                  ? "Sorrel 작업자"
                  : "Sorrel worker"
                : trigger,
            exact: true,
          });
          await opener.press("Enter");
          if (trigger === fresh)
            await page.getByRole("menuitem", { name: fresh }).press("Enter");
          await expect(button(first)).toBeFocused();
          await expect(button(first)).toBeInViewport({ ratio: 1 });
          await expect(dialog.getByRole("heading")).toBeInViewport({
            ratio: 1,
          });
          for (const key of ["Tab", "Shift+Tab"]) {
            for (const name of [second, first]) {
              await page.keyboard.press(key);
              await expect(button(name)).toBeFocused();
              await expect(button(name)).toBeInViewport({ ratio: 1 });
            }
          }
          await page.keyboard.press("Escape");
          await expect(dialog).toHaveCount(0);
          await expect(opener).toBeFocused();
          expect(scene.posts).toHaveLength(0);
        }

        await scene.goto("machines");
        await check(pair, generate, close);
        await check(
          ko ? "desktop 옵션" : "Options for desktop",
          cancel,
          ko ? "연결 해제" : "Revoke access",
        );
        const { issue } = scene.data.issues.find(
          ({ issue }) => issue.status === "in_review",
        )!;
        await scene.goto({
          kind: "issue",
          departmentId: issue.department_id,
          issueId: issue.id,
        });
        await check(fresh, cancel, fresh);
      });
    }

    for (const width of [390, 1000]) {
      test(`pairing keeps Hide code under the pointer at ${width}×480`, async ({
        page,
        scene,
      }) => {
        await page.setViewportSize({ width, height: 480 });
        await scene.goto("machines");
        const opener = page.getByRole("button", { name: pair });
        const dialog = page.getByRole("dialog", { name: pair });
        const issueCode = dialog.getByRole("button", { name: generate });
        const dismiss = dialog.getByRole("button", { name: close });
        await opener.click();
        await expect(dialog.getByRole("heading")).toBeInViewport({ ratio: 1 });
        await expect(issueCode).toBeInViewport({ ratio: 1 });
        await scene.pair(issueCode);
        const hide = dialog.getByRole("button", {
          name: ko ? "코드 숨기기" : "Hide code",
        });
        await expect(hide).toBeInViewport({ ratio: 1 });
        const box = (await hide.boundingBox())!;
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
        await page.mouse.down();
        const pressed = await hide.boundingBox();
        await page.mouse.up();
        expect(pressed).toEqual(box);
        await expect(
          page.getByText(scene.data.pairing.code, { exact: false }),
        ).toHaveCount(0);
        await expect(issueCode).toBeFocused();
        await expect(issueCode).toBeInViewport({ ratio: 1 });
        await page.keyboard.press("Shift+Tab");
        await expect(dismiss).toBeFocused();
        await expect(dismiss).toBeInViewport({ ratio: 1 });
        await page.keyboard.press("Enter");
        await expect(opener).toBeFocused();
        expect(scene.posts).toHaveLength(1);
      });
    }
  });
}
