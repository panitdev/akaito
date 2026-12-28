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
      await expect(page.locator(".issue-facts .chip")).toContainText([
        ko ? "Tansy 작업자 · 중지 중" : "Tansy worker · Stopping",
      ]);
      await expect(
        page.locator(".issue-facts").getByText("Tansy", { exact: true }),
      ).toBeVisible();
      await expect(page.locator(".issue-log summary")).toContainText(
        ko ? "중지 중" : "Stopping",
      );
      const opener = page.locator(".issue-who").first();
      await expect(opener).toContainText(
        ko ? "Backend 코디네이터 요청자 Mina" : "Backend coordinator for Mina",
      );
      await expect(opener.getByText("Backend")).toBeVisible();
      await expect(opener.getByText("Mina")).toBeVisible();
      await expect(page.locator(".issue-change")).toHaveText(
        ko
          ? [
              "코디네이터 · Backend님이 작업을 시작하고 Tansy님을 배정했습니다 · 요청자 Mina · 14분 전",
              "사용자 · Mina님이 Tansy님의 작업 중지를 요청했습니다 · 방금",
            ]
          : [
              "Coordinator · Backend started this and assigned Tansy · for Mina · 14 min ago",
              "Human · Mina requested a stop for Tansy · now",
            ],
        { useInnerText: true },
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
      await expect(page.locator(".issue-who").first()).toContainText(
        ko ? "Mina 사용자" : "Mina human",
        { useInnerText: true },
      );
      await expect(page.locator(".issue-change").last()).toHaveText(
        ko
          ? "작업자 · Sorrel님이 상태를 ‘검토 중’으로 변경했습니다 · 요청자 Mina · 1시간 전"
          : "Worker · Sorrel changed status to In review · for Mina · 1 h ago",
        { useInnerText: true },
      );
    });
  });
}
