import { expect, ids, now, test } from "./scene";

for (const locale of ["en-US", "ko-KR"]) {
  test.describe(locale, () => {
    const ko = locale === "ko-KR";
    test.use({ locale, viewport: { width: 320, height: 844 } });

    test("the coordinator assigns a worker and the human asks to stop", async ({
      page,
      scene,
    }) => {
      const { issue, thread } = scene.data.issues.find(
        ({ issue }) => issue.id === ids.reconnect,
      )!;
      const run = issue.latest_run!;
      run.status = "canceling";
      thread.activity.items.push({
        id: crypto.randomUUID(),
        action: "run_stopping",
        issue_id: issue.id,
        actor: issue.initiated_by,
        initiated_by: issue.initiated_by,
        run_id: null,
        before: null,
        after: run.id,
        created_at: now,
      });
      await scene.goto("issue");
      await expect(page.locator(".v-folded")).toContainText("Tansy");
      await expect(page.locator(".v-notice")).toContainText(
        ko ? "중지 중" : "Stopping",
      );
      const changes = page.locator(".v-change");
      await expect(changes).toContainText(
        ko
          ? [
              "코디네이터 · Backend님이 이슈를 만들었어요 · 요청자 Mina",
              "코디네이터 · Backend님이 Tansy님에게 맡기고 시작했어요 · 요청자 Mina",
            ]
          : [
              "coordinator · Backend created this issue · for Mina",
              "coordinator · Backend started this with Tansy · for Mina",
            ],
      );
      await expect(changes.first().locator("time")).toHaveAttribute(
        "datetime",
        new Date(issue.created_at).toISOString(),
      );
      await page
        .getByRole("link", { name: ko ? /작업 로그/ : /Work log/ })
        .click();
      await expect(page.locator(".v-event").last()).toContainText(
        ko
          ? "사용자 · Mina님이 Tansy님의 작업 중지를 요청했어요"
          : "human · Mina requested a stop for Tansy",
      );
      await expect(
        page.locator(".v-event").last().locator("time"),
      ).toHaveAttribute("datetime", new Date(now).toISOString());
      await expect(page.locator(".v-live")).toContainText(
        ko ? "중지 중" : "Stopping",
      );
    });

    test("the worker changes status for the initiating human", async ({
      page,
      scene,
    }) => {
      const { issue } = scene.data.issues.find(
        ({ issue }) => issue.status === "in_review",
      )!;
      await scene.goto({
        kind: "issue",
        departmentId: ids.backend,
        issueId: issue.id,
      });
      await expect(page.locator(".v-change").first()).toContainText(
        ko
          ? "사용자 · Mina님이 이슈를 만들었어요"
          : "human · Mina created this issue",
      );
      await expect(page.locator(".v-change").last()).toContainText(
        ko
          ? "작업자 · Sorrel님이 상태를 검토 중으로 바꿨어요 · 요청자 Mina"
          : "worker · Sorrel moved this to In review · for Mina",
      );
      await expect(
        page.locator(".v-change").last().locator("time"),
      ).toHaveAttribute("datetime", new Date(issue.updated_at).toISOString());
    });
  });
}
