import { expect, ids, now, test, type Scene } from "./scene";

function edits(scene: Scene, failFirst = false) {
  const detail = scene.data.issues.find((d) => d.issue.id === ids.reconnect)!;
  const { issue, thread } = detail;
  detail.known_labels = ["Fix", "Backlog"];
  detail.labels = [];
  issue.priority = "none";
  const actor = issue.initiated_by;
  function log(action: string, before: string | null, after: string | null) {
    thread.activity.items.push({
      id: crypto.randomUUID(),
      issue_id: issue.id,
      actor,
      initiated_by: actor,
      run_id: null,
      action,
      before,
      after,
      created_at: now,
    });
  }
  scene.onPost = async (path, route) => {
    expect(path).toBe("actions");
    const input = route.request().postDataJSON();
    expect(input.issue_id).toBe(issue.id);
    if (failFirst && scene.posts.length === 1) return route.abort();
    switch (input.action) {
      case "update_issue":
        if (input.title !== undefined) {
          log("title_changed", issue.title, input.title);
          issue.title = input.title;
        }
        if (input.body !== undefined) {
          log("body_changed", null, null);
          detail.body = input.body;
        }
        break;
      case "set_priority":
        log("priority_changed", issue.priority!, input.priority);
        issue.priority = input.priority;
        break;
      case "add_label":
        log("label_added", null, input.label);
        detail.labels!.push(input.label);
        break;
      case "remove_label":
        log("label_removed", input.label, null);
        detail.labels = detail.labels!.filter((name) => name !== input.label);
        break;
      case "add_relation":
      case "remove_relation": {
        const other = scene.data.issues.find(
          (d) => d.issue.id === input.related_id,
        )!.issue;
        const title = `#${other.number} ${other.title}`;
        if (input.action === "add_relation") {
          log("relation_added", null, title);
          detail.related = [...(detail.related ?? []), other];
        } else {
          log("relation_removed", title, null);
          detail.related = detail.related!.filter((r) => r.id !== other.id);
        }
        break;
      }
      default:
        throw new Error("Unexpected action");
    }
    return route.fulfill({
      json: {
        issue_id: issue.id,
        department_id: issue.department_id,
        message_id: null,
        run_id: null,
        delivery: null,
      },
    });
  };
  return detail;
}

test("an uncertain edit keeps the draft and retry key, consecutive titles fold, description clears", async ({
  scene,
  page,
}) => {
  edits(scene, true);
  await scene.goto("issue");
  const title = page.getByLabel("Title", { exact: true });
  await title.fill("Reconnect");
  await title.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Couldn’t confirm");
  await expect(title).toHaveValue("Reconnect");
  await title.press("Enter");
  const changes = page
    .locator(".v-change")
    .filter({ hasText: "changed the title" });
  await expect(changes).toContainText("“Reconnect”");
  expect(scene.posts[0].headers()["idempotency-key"]).toBe(
    scene.posts[1].headers()["idempotency-key"],
  );
  await title.fill("Reconnect again");
  await title.press("Tab");
  await expect(changes).toHaveCount(1);
  await expect(changes).toContainText("“Reconnect again”");
  const body = page.getByLabel("Description", { exact: true });
  await body.fill("");
  await body.press("Control+Enter");
  await expect(page.locator(".v-page")).toContainText("edited the description");
  await expect(body).toHaveValue("");
  expect(scene.posts.at(-1)!.postDataJSON()).toEqual({
    action: "update_issue",
    issue_id: ids.reconnect,
    body: "",
  });
});

test("a closed issue keeps its text read-only until reopened", async ({
  scene,
  page,
}) => {
  const detail = edits(scene);
  const { issue } = detail;
  issue.status = "done";
  issue.priority = "high";
  detail.labels = ["Review"];
  detail.related = [scene.data.issues.find((d) => d.issue.number === 9)!.issue];
  await scene.goto("issue");
  await expect(page.locator(".v-title")).toHaveText(issue.title);
  await expect(page.locator(".v-edit")).toHaveCount(0);
  await expect(page.getByLabel("Priority")).toHaveCount(0);
  await expect(page.getByLabel("Change labels")).toHaveCount(0);
  await expect(page.getByLabel("Add a related issue")).toHaveCount(0);
  await expect(page.locator(".v-props")).toContainText("High");
  await expect(page.locator(".v-tag")).toHaveText("Review");
  await expect(page.locator(".v-related a")).toContainText("Expire pairing");
  await expect(page.getByLabel("Remove #9 from related issues")).toHaveCount(0);
  expect(scene.posts).toEqual([]);
});

test("priority and rapid independent label toggles save to the timeline", async ({
  scene,
  page,
}) => {
  edits(scene);
  await scene.goto("issue");
  await page.getByLabel("Priority", { exact: true }).click();
  await page.getByRole("option", { name: "Urgent" }).click();
  const main = page.locator(".v-page");
  await expect(main).toContainText("changed priority to Urgent");
  const toggle = async (name: string) => {
    await page.getByLabel("Change labels").click();
    await page.getByRole("menuitemcheckbox", { name }).click();
  };
  await toggle("Fix");
  await toggle("Backlog");
  await expect(main).toContainText("added the “Fix” label");
  await expect(main).toContainText("added the “Backlog” label");
  await toggle("Fix");
  await expect(main).toContainText("removed the “Fix” label");
  await expect(page.locator(".v-tag")).toHaveText(["Backlog"]);
  expect(scene.posts.slice(1).map((r) => r.postDataJSON())).toEqual([
    { action: "add_label", issue_id: ids.reconnect, label: "Fix" },
    { action: "add_label", issue_id: ids.reconnect, label: "Backlog" },
    { action: "remove_label", issue_id: ids.reconnect, label: "Fix" },
  ]);
});

test.describe("Korean phone", () => {
  test.use({ locale: "ko-KR", viewport: { width: 390, height: 844 } });
  test("edited text and folded fields at 390 px", async ({ scene, page }) => {
    edits(scene);
    await scene.goto("issue");
    const title = page.getByLabel("제목", { exact: true });
    await title.fill("재연결");
    await title.press("Enter");
    const main = page.locator(".v-page");
    await expect(main).toContainText("님이 제목을 바꿨어요 · 재연결");
    await page.getByRole("button", { name: /속성/ }).click();
    await page.getByLabel("우선순위", { exact: true }).click();
    await page.getByRole("option", { name: "높음" }).click();
    await expect(main).toContainText("님이 우선순위를 높음으로 바꿨어요");
    await page.getByLabel("라벨 바꾸기").click();
    await page.getByRole("menuitem", { name: "새 라벨" }).click();
    const field = page.getByLabel("새 라벨", { exact: true });
    await field.fill("검토");
    await field.press("Enter");
    await expect(main).toContainText("님이 ‘검토’ 라벨을 추가했어요");
    await page.getByLabel("관련 이슈 더하기").click();
    await page.getByLabel("이슈 찾기").fill("#14");
    await page.getByRole("button", { name: /Return 409/ }).click();
    await expect(main).toContainText(
      "님이 관련 이슈를 추가했어요 · #14 Return 409",
    );
    await page.getByLabel("관련 이슈에서 #14 빼기").click();
    await expect(main).toContainText(
      "님이 관련 이슈를 뺐어요 · #14 Return 409",
    );
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth),
    ).toBe(390);
  });
});

test("keyboard-only picker excludes this issue and existing links, debounces, retries and unlinks", async ({
  scene,
  page,
}) => {
  const detail = edits(scene);
  detail.related = [scene.data.issues.find((d) => d.issue.number === 9)!.issue];
  const queries: string[] = [];
  await page.route("**/candidates?*", async (route) => {
    queries.push(new URL(route.request().url()).searchParams.get("q")!);
    if (queries.length === 1) return route.fulfill({ status: 500 });
    return route.fallback();
  });
  await scene.goto("issue");
  const open = page.getByLabel("Add a related issue");
  await open.press("Enter");
  const dialog = page.getByRole("dialog");
  const search = dialog.getByRole("searchbox");
  await expect(search).toBeFocused();
  await expect(dialog).not.toContainText("Resume runs");
  await expect(dialog).not.toContainText("Expire pairing");
  await expect(
    dialog.getByRole("button", { name: /Keep the reading position/ }),
  ).toContainText("Web ·");
  await page.keyboard.type("claimed");
  const retry = dialog.getByRole("button", { name: "Try again" });
  await expect(retry).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(retry).toBeFocused();
  await page.keyboard.press("Enter");
  const candidate = dialog.getByRole("button", { name: /Return 409/ });
  await expect(candidate).toBeVisible();
  expect(queries).toEqual(["claimed", "claimed"]);
  await search.press("Tab");
  await expect(candidate).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  const main = page.locator(".v-page");
  await expect(main).toContainText("linked #14 Return 409");
  await expect(main.getByRole("link", { name: /Return 409/ })).toBeVisible();
  await main.getByLabel("Remove #14 from related issues").press("Enter");
  await expect(main).toContainText("unlinked #14 Return 409");
  await expect(main.getByRole("link", { name: /Return 409/ })).toHaveCount(0);
  expect(scene.posts.map((r) => r.postDataJSON().action)).toEqual([
    "add_relation",
    "remove_relation",
  ]);
});

test("a late search cannot replace a newer partial result", async ({
  scene,
  page,
}) => {
  const detail = edits(scene);
  const old = scene.data.issues.find((d) => d.issue.number === 9)!.issue;
  const current = scene.data.issues.find((d) => d.issue.number === 14)!.issue;
  let release!: () => void;
  let answered!: () => void;
  const staleAnswered = new Promise<void>((resolve) => {
    answered = resolve;
  });
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/candidates?*", async (route) => {
    const stale =
      new URL(route.request().url()).searchParams.get("q") === "old";
    if (stale) await held;
    const items = stale ? [old] : [detail.issue, current];
    await route.fulfill({
      json: { items, next_before: stale ? null : current.id },
    });
    if (stale) answered();
  });
  await scene.goto("issue");
  await page.getByLabel("Add a related issue").click();
  const search = page.getByRole("searchbox");
  const requested = page.waitForRequest("**/candidates?q=old");
  await search.fill("old");
  await requested;
  await search.fill("new");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("Type to find more issues.");
  release();
  await staleAnswered;
  await expect(dialog).toContainText("Return 409");
  await expect(dialog).not.toContainText("Resume runs");
  await expect(dialog).not.toContainText("Expire pairing");
});

test("a rejected new label keeps its text for correction", async ({
  page,
  scene,
}) => {
  edits(scene);
  const save = scene.onPost!;
  scene.onPost = async (path, route) =>
    scene.posts.length === 1
      ? route.fulfill({ status: 409, json: { code: "label_limit_reached" } })
      : save(path, route);
  await scene.goto("issue");
  await page.getByLabel("Change labels").click();
  await page.getByRole("menuitem", { name: "New label" }).click();
  const field = page.getByLabel("New label", { exact: true });
  await field.fill("Audit");
  await field.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Remove a label first");
  await expect(field).toHaveValue("Audit");
  await field.press("Enter");
  await expect(page.locator(".v-tag")).toHaveText("Audit");
});

function holdFirstEdit(scene: Scene, fail = false) {
  const detail = edits(scene, fail);
  const save = scene.onPost!;
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  scene.onPost = async (path, route) => {
    if (scene.posts.length === 1) await held;
    await save(path, route);
  };
  return { detail, release };
}

test("the latest blurred edit follows an in-flight save on its original issue", async ({
  scene,
  page,
}) => {
  const { detail, release } = holdFirstEdit(scene);
  await scene.goto("issue");
  const title = page.getByLabel("Title", { exact: true });
  for (const value of ["First", "Intermediate", "Last"]) {
    await title.fill(value);
    await title.press("Enter");
  }
  await expect.poll(() => scene.posts.length).toBe(1);
  const other = scene.data.issues.find((d) => d.issue.number === 14)!.issue;
  await scene.goto({
    kind: "issue",
    departmentId: other.department_id,
    issueId: other.id,
  });
  await expect(title).toHaveValue(other.title);
  release();
  await expect.poll(() => detail.issue.title).toBe("Last");
  expect(scene.posts.map((r) => r.postDataJSON().title)).toEqual([
    "First",
    "Last",
  ]);
});

test("failed title and unsaved description survive tabs and issues until Escape", async ({
  scene,
  page,
}) => {
  const detail = edits(scene, true);
  await scene.goto("issue");
  const title = page.getByLabel("Title", { exact: true });
  const body = page.getByLabel("Description", { exact: true });
  await title.fill("x".repeat(241));
  await title.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Couldn’t confirm");
  await body.fill("");
  await scene.goto("log");
  await expect(title).toHaveCount(0);
  await scene.goto("issue");
  await expect(title).toHaveValue("x".repeat(241));
  await expect(body).toHaveValue("");
  const other = scene.data.issues.find((d) => d.issue.number === 14)!;
  await scene.goto({
    kind: "issue",
    departmentId: other.issue.department_id,
    issueId: other.issue.id,
  });
  await expect(title).toHaveValue(other.issue.title);
  await expect(body).toHaveValue(other.body);
  await scene.goto("issue");
  await expect(title).toHaveValue("x".repeat(241));
  await expect(body).toHaveValue("");
  await title.press("Escape");
  await body.press("Escape");
  await expect(title).toHaveValue(detail.issue.title);
  await expect(body).toHaveValue(detail.body);
});

test("Escape discards a waiting edit without canceling the in-flight request", async ({
  scene,
  page,
}) => {
  const { detail, release } = holdFirstEdit(scene);
  await scene.goto("issue");
  const title = page.getByLabel("Title", { exact: true });
  await title.fill("Keep");
  await title.press("Enter");
  await expect.poll(() => scene.posts.length).toBe(1);
  await title.fill("Discard");
  await title.press("Enter");
  await title.press("Escape");
  release();
  await expect(
    page.locator(".v-change").filter({ hasText: "changed the title" }),
  ).toContainText("Keep");
  expect(scene.posts).toHaveLength(1);
  expect(detail.issue.title).toBe("Keep");
});

test("a waiting description is sent after failure and repeated blurs coalesce", async ({
  scene,
  page,
}) => {
  const { detail, release } = holdFirstEdit(scene, true);
  await scene.goto("issue");
  const body = page.getByLabel("Description", { exact: true });
  await body.fill("First");
  await body.press("Control+Enter");
  await expect.poll(() => scene.posts.length).toBe(1);
  await body.fill("Second");
  for (let i = 0; i < 3; i++) await body.press("Control+Enter");
  release();
  await expect(page.locator(".v-page")).toContainText("edited the description");
  expect(detail.body).toBe("Second");
  expect(scene.posts).toHaveLength(2);
  await expect(page.getByRole("alert")).toHaveCount(0);
  detail.body = "Updated elsewhere";
  await scene.goto("issues");
  await expect(body).toHaveCount(0);
  await scene.goto("issue");
  await expect(body).toHaveValue(detail.body);
});

test("a draft stays in its workspace even with matching issue and actor IDs", async ({
  scene,
  page,
}) => {
  const detail = edits(scene);
  const other = { ...scene.workspace, name: "Other", id: crypto.randomUUID() };
  scene.data.account.workspaces.push(other);
  await page.route("**/api/workspaces/" + other.id + "/**", (route) => {
    const url = route.request().url().replace(other.id, scene.workspace.id);
    return route.fallback({ url });
  });
  await scene.goto("issue");
  const url = page.url();
  const title = page.getByLabel("Title", { exact: true });
  await title.fill("Private");
  await page.goto(url.replace(scene.workspace.id, other.id));
  await expect(title).toHaveValue(detail.issue.title);
  await title.fill("Other draft");
  await page.goto(url);
  await expect(title).toHaveValue("Private");
  expect(scene.posts).toHaveLength(0);
});

test("reverting to the original title is saved even before the refresh arrives", async ({
  scene,
  page,
}) => {
  const { detail, release } = holdFirstEdit(scene);
  const original = detail.issue.title;
  await scene.goto("issue");
  const title = page.getByLabel("Title", { exact: true });
  await title.fill("Changed");
  await title.press("Enter");
  await expect.poll(() => scene.posts.length).toBe(1);
  await title.fill(original);
  let resume!: () => void;
  const refresh = new Promise<void>((resolve) => {
    resume = resolve;
  });
  await page.route("**/issues/" + ids.reconnect + "?*", async (route) => {
    await refresh;
    await route.fallback();
  });
  const receipt = page.waitForResponse("**/actions");
  release();
  await receipt;
  await title.press("Enter");
  try {
    await expect
      .poll(() => scene.posts.map((r) => r.postDataJSON().title))
      .toEqual(["Changed", original]);
  } finally {
    resume();
  }
});
