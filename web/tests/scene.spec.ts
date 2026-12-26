import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type {
  Account,
  Approval,
  Department,
  DepartmentDetail,
  EventPage,
  HumanAction,
  Issue,
  IssueDetail,
  Machine,
  MachineRepository,
  Page as List,
  Receipt,
} from "../src/product/model";
import { parseHash } from "../src/product/routes";
import { compareLayout, inspectLayout, referenceURL } from "./comparison";
import { expect, ids, now, test, type Scene, type Screen } from "./scene";

// Exercise the HTTP fixture through real browser requests, including cookies.
// These checks don't depend on product screens being mounted.
async function enter(page: Page, scene: Scene, screen: Screen) {
  const session = page.waitForResponse("**/api/session");
  await scene.goto(screen);
  expect((await session).status()).toBe(200);
  expect(parseHash(new URL(page.url()).hash)).toMatchObject({
    workspaceId: scene.workspace.id,
    route: { kind: screen },
  });
}

async function get<T>(page: Page, path: string): Promise<T> {
  return page.evaluate(async (url) => {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`${response.status} ${url}`);
    return response.json();
  }, path);
}

test("all seven named screens and custom deep links use the signed-in workspace", async ({
  page,
  scene,
}) => {
  await enter(page, scene, "welcome");
  await enter(page, scene, "home");
  for (const screen of [
    "issue",
    "issues",
    "inbox",
    "machines",
    "settings",
  ] as const) {
    await scene.goto(screen);
    const location = parseHash(new URL(page.url()).hash);
    expect(location?.workspaceId).toBe(scene.workspace.id);
    expect(location?.route.kind).toBe(screen);
    if (screen === "issue")
      expect(location?.route).toMatchObject({
        departmentId: ids.backend,
        issueId: ids.reconnect,
      });
    if (screen === "settings")
      expect(location?.route).toMatchObject({ departmentId: ids.backend });
  }
  const other = scene.data.issues.find(
    ({ issue }) => issue.department_id === ids.web,
  )!.issue;
  const route = {
    kind: "issue" as const,
    departmentId: ids.web,
    issueId: other.id,
  };
  await scene.goto(route);
  expect(parseHash(new URL(page.url()).hash)?.route).toEqual(route);
  expect(
    (await get<IssueDetail>(page, scene.api + "/issues/" + other.id)).issue,
  ).toEqual(other);
});

test("signed-in sample links prompts, coordinator results, issue runs and system notices", async ({
  page,
  scene,
}) => {
  await enter(page, scene, "issue");
  expect(await page.evaluate(() => Date.now())).toBe(now);
  expect(await get<Account>(page, "/api/session")).toEqual(scene.data.account);
  const { api } = scene;
  const departments = await get<List<Department>>(page, api + "/departments");
  expect(departments.items.map((d) => d.id)).toEqual([
    ids.backend,
    ids.web,
    ids.infrastructure,
  ]);
  expect(departments.items[2]).toMatchObject({
    name: "Infrastructure",
    coordinator: { name: "Atlas" },
    name_overridden: true,
  });
  const home = await get<DepartmentDetail>(
    page,
    api + "/departments/" + ids.backend,
  );
  expect(home.department).toMatchObject({
    run_limit: 2,
    active_runs: 2,
    runtime: "codex",
    repository: { name: "orders-api", daemon_name: "desktop" },
  });
  const issue = await get<IssueDetail>(page, api + "/issues/" + ids.reconnect);
  const { messages, attempts } = home.thread;
  expect(issue.issue).toMatchObject({
    number: 12,
    department_id: ids.backend,
    opened_by: home.department.coordinator,
    initiated_by: { id: scene.workspace.actor_id, kind: "human" },
    origin_message_id: messages.items[0].id,
    run_id: messages.items[1].run_id,
    latest_run: {
      actor: { kind: "worker", name: "Tansy" },
      status: "running",
      parent_run_id: attempts.items[0].id,
    },
  });
  expect(issue.thread.attempts.items[0]).toEqual(issue.issue.latest_run);
  const notice = messages.items.at(-1)!;
  expect(notice).toMatchObject({
    actor: { kind: "system" },
    kind: "notice",
    body: "",
    run_id: null,
  });
  const review = await get<IssueDetail>(
    page,
    api + "/issues/" + notice.linked_issue_id,
  );
  expect(review.thread.messages.items[0]).toMatchObject({
    run_id: notice.source_run_id,
    actor: { name: "Sorrel" },
    kind: "result",
  });
  expect(review.issue.status).toBe("in_review");
  expect(review.thread.activity.items.at(-1)).toMatchObject({
    action: "run_finished",
    actor: { name: "Sorrel" },
    run_id: notice.source_run_id,
    before: "running",
    after: "succeeded",
  });
  const all = await get<List<Issue>>(page, api + "/issues");
  for (const row of all.items)
    if (row.status === "in_progress")
      expect(row.updated_at).toBe(row.created_at);
  expect(scene.posts).toEqual([]);
});

test("summary filters, independent thread pages and progress use exclusive cursors", async ({
  page,
  scene,
}) => {
  scene.pageSize = 2;
  await enter(page, scene, "home");
  const { api } = scene;
  const filter = api + "/issues?department_id=" + ids.backend;
  const first = await get<List<Issue>>(page, filter);
  expect(first.items.map((i) => i.number)).toEqual([15, 14]);
  const next = await get<List<Issue>>(
    page,
    filter + "&before=" + first.next_before,
  );
  expect(next.items.map((i) => i.number)).toEqual([12, 9]);
  const wrong =
    api + "/issues?department_id=" + ids.web + "&before=" + first.next_before;
  expect(
    await page.evaluate(async (url) => (await fetch(url)).status, wrong),
  ).toBe(404);

  const path = api + "/departments/" + ids.backend;
  const { thread } = await get<DepartmentDetail>(page, path);
  const older = await get<DepartmentDetail>(
    page,
    path + "?messages_before=" + thread.messages.next_before,
  );
  expect(older.thread.messages.items).toEqual(
    scene.data.departments[0].thread.messages.items.slice(1, 3),
  );
  expect(older.thread.attempts).toEqual(thread.attempts);
  const attempts = await get<DepartmentDetail>(
    page,
    path + "?attempts_before=" + thread.attempts.items.at(-1)!.id,
  );
  expect(attempts.thread.attempts.items).toEqual([thread.attempts.items[0]]);
  expect(attempts.thread.messages).toEqual(thread.messages);
  const issuePath = api + "/issues/" + ids.reconnect;
  const detail = await get<IssueDetail>(page, issuePath);
  const tansy = detail.issue.latest_run!;
  const comment = detail.thread.messages.items[0];
  expect(detail.thread.activity.items).toMatchObject([
    {
      action: "run_started",
      actor: tansy.actor,
      run_id: tansy.id,
      before: "starting",
      after: "running",
    },
    {
      action: "message_posted",
      actor: comment.actor,
      run_id: null,
      after: comment.id,
      created_at: comment.created_at,
    },
  ]);
  const earlier = await get<IssueDetail>(
    page,
    issuePath + "?activity_before=" + detail.thread.activity.next_before,
  );
  expect(earlier.thread.activity.items.map((row) => row.action)).toEqual([
    "run_queued",
    "status_changed",
  ]);
  const opening = await get<IssueDetail>(
    page,
    issuePath + "?activity_before=" + earlier.thread.activity.next_before,
  );
  expect(opening.thread.activity.items.map((row) => row.action)).toEqual([
    "issue_opened",
    "worker_assigned",
  ]);
  expect(opening.thread.activity.next_before).toBeNull();
  const progress = api + "/runs/" + tansy.id + "/events";
  const start = await get<EventPage>(page, progress);
  expect(start.items[0].event).toEqual({
    type: "turn_started",
    history_lost: false,
    can_steer: true,
  });
  const step = await get<EventPage>(
    page,
    progress + "?after=" + start.next_after,
  );
  expect(step.items.map((e) => e.seq)).toEqual([3, 4]);
  expect(await get<EventPage>(page, progress + "?after=9")).toEqual({
    items: [],
    next_after: 9,
  });
});

test("machine repository pages, approval history and action overrides stay scoped to the scene", async ({
  page,
  scene,
}) => {
  scene.pageSize = 1;
  await enter(page, scene, "machines");
  const { api } = scene;
  const machines = await get<List<Machine>>(page, api + "/machines");
  const desktop = machines.items[0];
  expect(desktop.repositories[0].name).toBe("orders-api");
  const repos = await get<List<MachineRepository>>(
    page,
    api +
      "/machines/" +
      desktop.id +
      "/repositories?before=" +
      desktop.repositories_next_before,
  );
  expect(repos.items[0].name).toBe("storefront");
  expect(repos.next_before).toBeNull();

  const approvals = await get<List<Approval>>(page, api + "/approvals");
  const request = approvals.items[0];
  const events = await get<EventPage>(
    page,
    api + "/runs/" + request.run_id + "/events?after=1",
  );
  expect(events.items[0].event).toMatchObject({
    type: "request_pending",
    approval_id: request.id,
    kind: request.kind,
    summary: request.summary,
  });
  Object.assign(scene.data.approvals[0], {
    decision: "expired",
    expires_at: now,
    decided_at: now,
  });
  expect(
    (await get<List<Approval>>(page, api + "/approvals")).items,
  ).toHaveLength(0);
  const history = await get<List<Approval>>(
    page,
    api + "/approvals?run_id=" + request.run_id,
  );
  expect(history.items[0].decision).toBe("expired");

  const action: HumanAction = {
    action: "comment",
    issue_id: ids.reconnect,
    body: "Look at the journal.",
  };
  const reconnect = await get<IssueDetail>(
    page,
    api + "/issues/" + ids.reconnect,
  );
  const receipt: Receipt = {
    department_id: ids.backend,
    issue_id: ids.reconnect,
    run_id: reconnect.issue.latest_run!.id,
    message_id: crypto.randomUUID(),
    delivery: "queued",
  };
  scene.onPost = async (path, route) => {
    expect(path).toBe("actions");
    await route.fulfill({ json: receipt });
  };
  const response = await page.evaluate(
    async ({ api, identity, action }) => {
      const result = await fetch(api + "/actions", {
        method: "POST",
        body: JSON.stringify(action),
        headers: {
          "Content-Type": "application/json",
          "X-Pyratite-CSRF": "1",
          "X-Akaito-Expected-Identity": identity,
          "Idempotency-Key": crypto.randomUUID(),
        },
      });
      return result.json();
    },
    { api, identity: scene.data.account.identity_id, action },
  );
  expect(response).toEqual(receipt);
  expect(scene.posts.map((request) => request.postDataJSON())).toEqual([
    action,
  ]);
});

test("the empty setup fixture issues a code only on an explicit pairing request", async ({
  page,
  scene,
}) => {
  await enter(page, scene, "welcome");
  for (const path of ["departments", "machines", "issues", "approvals"])
    expect(await get(page, scene.api + "/" + path)).toEqual({
      items: [],
      next_before: null,
    });
  // A minimal transport probe exercises the helper before setup UI is mounted.
  await page.setContent("<button>Pair</button><output></output>");
  await page.evaluate(
    ({ api, identity }) => {
      document.querySelector("button")!.onclick = async () => {
        const response = await fetch(api + "/pairing-codes", {
          method: "POST",
          body: "{}",
          headers: {
            "Content-Type": "application/json",
            "X-Pyratite-CSRF": "1",
            "X-Akaito-Expected-Identity": identity,
          },
        });
        document.querySelector("output")!.textContent = (
          await response.json()
        ).code;
      };
    },
    { api: scene.api, identity: scene.data.account.identity_id },
  );
  await scene.pair(page.getByRole("button"));
  expect(scene.posts).toHaveLength(1);
});

test("layout diagnostics locate nested overflow, small controls and motion", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 900 });
  await page.setContent(`
    <style>
      @keyframes move { to { transform:translateX(8px) } }
      #runner { animation:move 1s linear infinite }
      .tiny { position:absolute; box-sizing:border-box; width:1px; height:1px;
              padding:0; border:0; overflow:hidden; white-space:nowrap }
      .tiny:where(span, button) { clip-path:inset(50%) }
      select.tiny { clip:rect(0,0,0,0) }
    </style>
    <div id="scroll" style="overflow:auto;width:100px"><div style="width:250px">Nested overflow</div></div>
    <button style="width:32px;height:32px" aria-label="Close"></button>
    <button hidden>Hidden</button>
    <span class="tiny">Accessible label</span>
    <select class="tiny" aria-hidden="true" tabindex="-1" id="mirror"></select>
    <select class="tiny" aria-hidden="true" id="focusable"></select>
    <select class="tiny" tabindex="-1" id="exposed"></select>
    <button class="tiny">Tiny button</button>
    <span class="tiny" style="clip-path:none">Visible spill</span>
    <p id="runner">Live</p>
    <p id="moving">Moving</p>
    <script>
      let x=0;
      function change() {
        document.getElementById("moving").style.transform = "translateX(" + (++x % 8) + "px)";
        requestAnimationFrame(change);
      }
      change();
    </script>
  `);
  const failures = (await inspectLayout(page)).join("\n");
  expect(failures).toContain("Horizontal overflow 250 > 100 on div#scroll");
  expect(failures).toMatch(/Touch target.*"Close" at .*32×32/);
  expect(failures).not.toContain("Hidden");
  expect(failures).not.toContain("Accessible label");
  expect(failures).not.toContain("select#mirror");
  expect(failures).toMatch(/Touch target.*select#focusable/);
  expect(failures).toMatch(/Touch target.*select#exposed/);
  expect(failures).toMatch(/Touch target.*"Tiny button"/);
  expect(failures).toMatch(/Horizontal overflow.*"Visible spill"/);
  expect(failures).toContain("Active animation on p#runner");
  expect(failures).toContain("Motion across frames on p#moving");
});

test("proof only: comparing the layout reference with itself retains the originals", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(referenceURL("issue"));
  await expect(
    page.getByRole("heading", {
      name: "Resume runs after the daemon reconnects",
    }),
  ).toBeVisible();
  const { actual, reference, preview } = await compareLayout(page, "issue");
  expect(preview).toContain("/proof-only/");
  const original = await readFile(reference);
  expect(original.equals(await readFile(actual))).toBe(true);
  expect(original.readUInt32BE(16)).toBe(1440);
  expect((await readFile(preview)).readUInt32BE(16)).toBe(1600);
});
