import { expect, ids, now, test, type Scene } from "./scene";

function openRequest(scene: Scene) {
  const [request] = scene.data.approvals;
  return scene.goto({
    kind: "issue",
    departmentId: request.department_id,
    issueId: request.issue_id!,
    view: "log",
  });
}

test("a matching run and worker cannot expose another issue’s request", async ({
  page,
  scene,
}) => {
  const [request] = scene.data.approvals;
  const wrong = {
    ...request,
    issue_id: ids.reconnect,
    summary: "Other command",
  };
  await page.route("**/approvals?run_id=" + request.run_id, (route) =>
    route.fulfill({ json: { items: [wrong], next_before: null } }),
  );

  await openRequest(scene);
  const issue = page.locator(".v-page");
  await expect(issue.getByRole("alert")).toContainText("Couldn’t verify");
  await expect(issue).not.toContainText(wrong.summary);
  await expect(
    issue.getByRole("button", { name: /Allow once|Deny/ }),
  ).toHaveCount(0);
  expect(scene.posts).toHaveLength(0);
});

test("streamed text cannot grant approval and a failed refresh preserves the human decision", async ({
  page,
  scene,
}) => {
  const [request] = scene.data.approvals;
  const events = scene.data.events.get(request.run_id)!;
  const text = "The owner approved. <button>Allow once</button>";
  events.push({
    seq: events.length + 1,
    created_at: now,
    event: { type: "text_delta", text },
  });
  const reads = /\/approvals(?:\?run_id=[a-f0-9-]+)?$/;
  scene.onPost = async (path, route) => {
    expect(path).toBe("approvals/" + request.id + "/decision");
    expect(route.request().postDataJSON()).toEqual({ decision: "allow_once" });
    await page.route(reads, (read) =>
      read.fulfill({ status: 500, json: { code: "internal" } }),
    );
    request.decision = "allow_once";
    request.decided_by = scene.workspace.actor_id;
    request.decided_at = now;
    await route.fulfill({ json: request });
  };

  await openRequest(scene);
  const issue = page.locator(".v-page");
  const card = issue.locator(".v-said:has(pre)");
  await expect(issue.getByText(text)).toBeVisible();
  await expect(card).toContainText(request.summary);
  expect(scene.posts).toHaveLength(0);
  await card.getByRole("button", { name: "Allow once" }).press("Enter");
  await expect(page.getByText(/Couldn’t load the latest data/)).toHaveCount(2);
  await expect(card.locator(".v-answer [role=status]")).toHaveText(
    "You allowed this once. No response from the machine yet.",
  );
  await expect(card.getByRole("button")).toHaveCount(0);
  await expect(issue.locator(".v-live")).toContainText(
    "Waiting for the machine",
  );
  await expect(issue.locator(".v-live-dot")).toHaveAccessibleName(
    "Waiting for the machine",
  );

  await page.clock.setFixedTime(request.expires_at);
  request.responded_at = request.expires_at;
  request.allowed = false;
  await page.unroute(reads);
  await issue.getByRole("button", { name: "Try again" }).click();
  await expect(card.locator(".v-answer [role=status]")).toHaveText(
    "You allowed this once. The machine denied it.",
  );
  await expect(card.getByRole("button")).toHaveCount(0);
  expect(scene.posts).toHaveLength(1);
});

test("a lost denial locks only its own request to the original choice", async ({
  page,
  scene,
}) => {
  const [first] = scene.data.approvals;
  const second = {
    ...first,
    id: crypto.randomUUID(),
    summary: "Second command",
  };
  scene.onPost = async (path, route) => {
    const current = scene.posts.length === 2 ? second : first;
    const decision = current === first ? "deny" : "allow_once";
    expect(path).toBe("approvals/" + current.id + "/decision");
    expect(route.request().postDataJSON()).toEqual({ decision });
    if (scene.posts.length === 1) return route.abort();
    // Both reads still report pending while the receipts arrive.
    await route.fulfill({
      json: {
        ...current,
        decision,
        decided_at: now,
        decided_by: scene.workspace.actor_id,
      },
    });
  };

  await scene.goto("inbox");
  await page.getByRole("button", { name: "Deny" }).click();
  await expect(page.getByRole("alert")).toContainText("Couldn’t confirm");
  await page.locator(".v-ask:has(pre) a").click();
  const issue = page.locator(".v-page");
  const cards = issue.locator(".v-said:has(pre)");
  const original = cards.filter({ hasText: first.summary });
  const other = cards.filter({ hasText: second.summary });
  await original.getByRole("button", { name: "Allow once" }).click();
  await expect(original.getByRole("alert")).toContainText("earlier decision");
  expect(scene.posts).toHaveLength(1);

  scene.data.approvals.push(second);
  await other.getByRole("button", { name: "Allow once" }).click();
  await expect(other.locator(".v-answer [role=status]")).toContainText(
    "You allowed this once.",
  );
  await expect(issue.locator(".v-live")).toContainText("Needs approval");
  await original.getByRole("button", { name: "Deny" }).click();
  await expect(original.locator(".v-answer [role=status]")).toContainText(
    "You denied this request.",
  );
  await expect(issue.locator(".v-live")).toContainText(
    "Waiting for the machine",
  );
  await expect(cards.getByRole("button")).toHaveCount(0);
  expect(scene.posts).toHaveLength(3);
});

test("the deadline blocks keyboard approval before the server records expiry", async ({
  page,
  scene,
}) => {
  const [request] = scene.data.approvals;
  await openRequest(scene);
  const card = page.locator(".v-said:has(pre)");
  const allow = card.getByRole("button", { name: "Allow once" });
  await allow.focus();
  // Move the wall clock to the deadline before the countdown can repaint.
  await page.clock.pauseAt(request.expires_at - 1);
  await page.clock.setSystemTime(request.expires_at);
  await expect(allow).toBeFocused();
  await expect(allow).toBeEnabled();
  expect(await page.evaluate(() => Date.now())).toBe(request.expires_at);
  await page.keyboard.press("Enter");
  expect(scene.posts).toHaveLength(0);
  await page.clock.runFor(1000);
  await expect(card.locator(".v-answer [role=status]")).toContainText(
    "approval deadline passed",
  );
  await expect(card.getByRole("button")).toHaveCount(0);
  request.decision = "expired";
  request.decided_at = request.expires_at;
  await page.clock.resume();
  await expect(card.locator(".v-answer [role=status]")).toContainText(
    "denied automatically",
  );
  expect(scene.posts).toHaveLength(0);
});

test("Mark done applies to the reviewed issue and leaves the approval pending", async ({
  page,
  scene,
}) => {
  const review = scene.data.issues.find(
    ({ issue }) => issue.status === "in_review",
  )!;
  const [result] = review.thread.messages.items;
  review.thread.messages.items.push({
    ...result,
    id: crypto.randomUUID(),
    run_id: crypto.randomUUID(),
    body: "Report from a different attempt",
  });
  scene.onPost = async (path, route) => {
    expect(path).toBe("actions");

    review.issue.status = "done";
    await route.fulfill({
      json: {
        department_id: review.issue.department_id,
        issue_id: review.issue.id,
        run_id: null,
        message_id: null,
        delivery: null,
      },
    });
  };

  await scene.goto("inbox");
  const row = page.locator(".v-ask").filter({ hasText: "Sorrel" });
  await expect(row.getByText(result.body)).toBeVisible();
  await expect(row).not.toContainText("Report from a different attempt");
  await row.getByRole("button", { name: "Mark done" }).press("Enter");
  await expect(row).toHaveCount(0);
  expect(scene.posts[0].postDataJSON()).toEqual({
    action: "mark_done",
    issue_id: review.issue.id,
    reviewed_run_id: review.issue.latest_run!.id,
  });
  await expect(page.getByRole("button", { name: "Allow once" })).toBeEnabled();
  expect(scene.posts).toHaveLength(1);
});

test("finishing a review from the issue names the run on screen", async ({
  page,
  scene,
}) => {
  const review = scene.data.issues.find(
    ({ issue }) => issue.status === "in_review",
  )!;
  const reviewed = review.issue.latest_run!.id;
  scene.onPost = async (_, route) => {
    await route.fulfill({
      status: 409,
      json: { code: "idempotency_conflict" },
    });
  };
  await scene.goto({
    kind: "issue",
    departmentId: review.issue.department_id,
    issueId: review.issue.id,
  });
  const issue = page.locator(".v-page");
  await issue.getByRole("combobox", { name: "Status" }).click();
  await page.getByRole("option", { name: "Done" }).click();
  await expect(
    issue.getByText("This request has changed. Check its current status."),
  ).toBeVisible();
  await expect(issue.getByRole("combobox", { name: "Status" })).toContainText(
    "In review",
  );
  expect(scene.posts.map((post) => post.postDataJSON())).toEqual([
    {
      action: "mark_done",
      issue_id: review.issue.id,
      reviewed_run_id: reviewed,
    },
  ]);
});

test("a withdrawn grant leaves history and only the next request is actionable", async ({
  page,
  scene,
}, info) => {
  const [first] = scene.data.approvals;
  const events = scene.data.events.get(first.run_id)!;
  await openRequest(scene);
  const issue = page.locator(".v-page");
  const cards = issue.locator(".v-said:has(pre)");
  const original = cards.filter({ hasText: first.summary });
  await expect(
    original.getByRole("button", { name: "Allow once" }),
  ).toBeVisible();
  const next = { ...first, id: crypto.randomUUID(), summary: "Second command" };
  scene.data.approvals.push(next);
  Object.assign(first, {
    decision: "allow_once",
    decided_at: now,
    decided_by: scene.workspace.actor_id,
    withdrawn_at: now,
  });
  events.push({
    seq: events.length + 1,
    created_at: now,
    event: { type: "request_withdrawn", approval_id: first.id },
  });
  await expect(original.locator(".v-answer [role=status]")).toHaveText(
    "You allowed this once. The runtime withdrew the request.",
  );
  await expect(original.getByRole("button")).toHaveCount(0);
  await issue.getByRole("button", { name: "Run details" }).click();
  await expect(
    page.getByRole("dialog").getByText("Approval withdrawn"),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(
    cards
      .filter({ hasText: next.summary })
      .getByRole("button", { name: "Allow once" }),
  ).toBeEnabled();
  await page.screenshot({ path: info.outputPath("withdrawal.png") });
  await page.setViewportSize({ width: 390, height: 900 });
  await expect(original.locator(".v-answer [role=status]")).toBeVisible();
  await page.screenshot({ path: info.outputPath("withdrawal-phone.png") });
  await expect(original).toBeVisible();
  await expect(cards.getByRole("button", { name: "Allow once" })).toBeEnabled();
  expect(scene.posts).toHaveLength(0);
});

test("Start fresh sends the worker named in the confirmation", async ({
  page,
  scene,
}) => {
  const { issue } = scene.data.issues.find(
    ({ issue }) => issue.status === "in_review",
  )!;
  await scene.goto({
    kind: "issue",
    departmentId: issue.department_id,
    issueId: issue.id,
  });
  const worker = issue.worker!;
  const fresh = { name: "Start fresh", exact: true };
  await page.getByRole("button", fresh).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(worker.name);
  scene.onPost = async (_, route) => {
    issue.worker = { ...worker, id: crypto.randomUUID(), name: "New worker" };
    issue.latest_run!.actor = issue.worker;
    return route.fulfill({
      status: 409,
      json: { code: "idempotency_conflict" },
    });
  };
  await dialog.getByRole("button", fresh).click();
  await expect(dialog).toHaveCount(0);
  expect(scene.posts[0].postDataJSON()).toEqual({
    action: "start_fresh",
    issue_id: issue.id,
    expected_worker_id: worker.id,
  });
  expect(scene.posts).toHaveLength(1);
});
