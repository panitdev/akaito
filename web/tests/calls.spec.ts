import { expect, ids, test } from "./scene";

for (const ko of [false, true]) {
  test.describe(ko ? "Korean calls" : "English calls", () => {
    test.use({ locale: ko ? "ko-KR" : "en-US" });

    test("an older question joins the open fold and each line links to its issue", async ({
      page,
      scene,
    }) => {
      scene.pageSize = 2;
      const { question, forward, answer } = scene.data.exchange();
      await scene.goto("home");
      const log = page.getByRole("log", { name: ko ? "메시지" : "Messages" });
      const fold = log
        .getByRole("button", { expanded: false })
        .filter({ hasText: ko ? "이야기 2개" : "2 messages" });
      await expect(fold).toBeVisible();
      await expect(log.getByText(answer.body)).toHaveCount(0);
      await fold.press("Enter");
      const lines = log.getByRole("listitem");
      await expect(lines).toHaveCount(2);
      const earlier = page.getByRole("button", {
        name: ko ? "이전 호출" : "Earlier calls",
      });
      const read = page.waitForRequest((r) => {
        const url = new URL(r.url());
        return (
          url.pathname.endsWith("/departments/" + ids.backend + "/calls") &&
          url.searchParams.get("before") === forward.id
        );
      });
      await earlier.click();
      await read;
      await expect(earlier).toHaveCount(0);
      const summary = ko
        ? "Tansy가 물어본 것을 Backend가 Juniper에게 전했어요"
        : "Backend passed Tansy’s question to Juniper";
      const open = log.getByRole("button", {
        name: new RegExp(summary),
        expanded: true,
      });
      await expect(open).toBeVisible();
      await expect(lines).toHaveCount(3);
      await expect(lines).toContainText([
        question.body,
        forward.body,
        answer.body,
      ]);
      await expect(lines.getByRole("link")).toHaveText(["#12", "#14", "#12"]);
      await expect(log.getByText(question.body)).toHaveCount(1);
      await lines.first().getByRole("link").click();
      const work = page.getByRole("log", {
        name: ko ? "작업 로그" : "Work log",
      });
      await expect(work.getByText(question.body)).toBeVisible();
      await expect(work.getByText(answer.body)).toBeVisible();
      await expect(work.getByText(forward.body)).toHaveCount(0);
      await expect(work.locator("bdi")).toHaveText([
        "Tansy",
        "Backend",
        "Backend",
        "Tansy",
      ]);
      await scene.goto("log");
      await expect(page.getByRole("log")).toHaveCount(1);
      await expect(work.locator("bdi")).toHaveText([
        "Tansy",
        "Backend",
        "Backend",
        "Tansy",
      ]);
      await expect(work.getByText(answer.body)).toHaveCount(1);
      await expect(work.getByText(question.body)).toHaveCount(1);
      expect(scene.posts).toHaveLength(0);
    });

    test("a pending call becomes visibly missed without expanding or duplicating it", async ({
      page,
      scene,
    }) => {
      const { answer } = scene.data.exchange();
      const recipient =
        scene.data.issues[2].thread.messages.items.at(-1)!.addressed_to![0];
      answer.state = recipient.state = "pending";
      await scene.goto("quick");
      const log = page.getByRole("log", { name: ko ? "메시지" : "Messages" });
      const work = page.getByRole("log", {
        name: ko ? "작업 로그" : "Work log",
      });
      const pending = ko ? "전달 대기 중" : "Pending delivery";
      const missed = ko ? "미전달" : "Missed call";
      await expect(log.getByText(new RegExp(pending))).toBeVisible();
      await expect(work.getByText(pending, { exact: true })).toBeVisible();
      answer.state = recipient.state = "missed";
      await expect(
        log.getByRole("button", {
          expanded: false,
          name: new RegExp(missed + " · Backend → Tansy #12"),
        }),
      ).toBeVisible();
      await expect(log.getByText(answer.body)).toHaveCount(0);
      await expect(work.getByText(missed, { exact: true })).toBeVisible();
      await expect(work.getByText(answer.body)).toHaveCount(1);
      await expect(page.getByText(new RegExp(pending))).toHaveCount(0);
    });
  });
}

test("a failed earlier page leaves chat and loaded calls usable, then older delivery changes refresh", async ({
  scene,
  page,
}) => {
  scene.pageSize = 2;
  const { question, answer } = scene.data.exchange();
  question.state = "pending";
  const endpoint = scene.api + "/departments/" + ids.backend + "/calls";
  await page.route(endpoint + "?*", (route) => route.fulfill({ status: 500 }), {
    times: 1,
  });
  await scene.goto("home");
  const earlier = page.getByRole("button", { name: "Earlier calls" });
  const chat = page.getByRole("region", { name: "Backend" });
  await chat.getByRole("button", { name: /2 messages/ }).click();
  await earlier.click();
  await expect(chat.getByRole("alert")).toContainText(
    "Couldn’t load agent calls.",
  );
  await expect(chat.getByText(answer.body)).toBeVisible();
  await expect(chat.getByText(/Added. Backend/)).toBeVisible();
  await chat.getByRole("textbox").fill("Keep my draft");
  await earlier.click();
  await expect(chat.getByText(question.body)).toBeVisible();
  await expect(
    chat.getByRole("button", { name: /Pending delivery/ }),
  ).toBeVisible();
  question.state = "delivered";
  await expect(
    chat.getByRole("button", { name: /Backend passed Tansy/ }),
  ).toBeVisible();
  await expect(chat.getByText(question.body)).toHaveCount(1);
  await expect(chat.getByRole("textbox")).toHaveValue("Keep my draft");
});

test("missing calls route and omitted recipients leave older conversations usable", async ({
  scene,
  page,
}) => {
  const endpoint = scene.api + "/departments/" + ids.backend + "/calls";
  await page.route(endpoint, (route) => route.fulfill({ status: 404 }));
  const read = page.waitForResponse(endpoint);
  await scene.goto("quick");
  expect((await read).status()).toBe(404);
  await expect(page.getByText(/Added. Backend/)).toBeVisible();
  await expect(page.getByText(/Test it with the network/)).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Earlier calls" })).toHaveCount(
    0,
  );
});

test("a first-page error leaves the conversation available and retry shows an unassigned miss", async ({
  scene,
  page,
}) => {
  const { answer } = scene.data.exchange();
  scene.data.calls.set(ids.backend, [
    { ...answer, target: null, state: "missed" },
  ]);
  const endpoint = scene.api + "/departments/" + ids.backend + "/calls";
  let failed = true;
  await page.route(endpoint, (route) =>
    failed ? route.fulfill({ status: 500 }) : route.fallback(),
  );
  await scene.goto("home");
  const chat = page.getByRole("region", { name: "Backend" });
  await expect(chat.getByRole("alert")).toContainText(
    "Couldn’t load agent calls.",
  );
  await expect(chat.getByText(/Added. Backend/)).toBeVisible();
  await chat.getByRole("textbox").fill("Still composing");
  failed = false;
  await chat.getByRole("button", { name: "Try again" }).click();
  await expect(
    chat.getByRole("button", {
      expanded: false,
      name: /Missed call · Backend → No worker assigned #12/,
    }),
  ).toBeVisible();
  await chat.getByRole("button", { name: /Missed call/ }).click();
  await expect(chat.locator(".v-exchange li")).toContainText(
    "Backend → No worker assigned #12",
  );
  await expect(chat.getByRole("textbox")).toHaveValue("Still composing");
  await expect(chat.getByRole("alert")).toHaveCount(0);
});
