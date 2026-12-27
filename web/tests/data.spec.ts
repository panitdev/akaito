import { expect, test, type Page, type Route } from "@playwright/test";
import { resolve } from "node:path";
import { build } from "vite";
import type {
  useWorkspace,
  useIssue,
  useAction,
  useRun,
} from "../src/product/data";
import type { IssueDetail, Run, Workspace } from "../src/product/model";

const uuid = (n: number) =>
  "10000000-0000-4000-8000-" + String(n).padStart(12, "0");
const identityId = uuid(1),
  department = uuid(4),
  first = uuid(5),
  second = uuid(6);
const workspace = { id: uuid(2), actor_id: uuid(3), name: "Studio" };
const human = {
  id: workspace.actor_id,
  kind: "human",
  name: "Mina",
  department_id: null,
} as const;
const run: Run = {
  id: uuid(7),
  actor: {
    id: uuid(8),
    name: "Hazel",
    kind: "worker",
    department_id: department,
  },
  initiated_by: human,
  parent_run_id: null,
  origin_message_id: null,
  status: "succeeded",
  created_at: 1,
  started_at: 2,
  ended_at: 3,
};
const empty = { items: [], next_before: null };

function detail(issueId: string, query: URLSearchParams): IssueDetail {
  const messages = query.has("messages_before") ? 1 : 2;
  const activity = query.has("activity_before") ? 3 : 4;
  const source = {
    actor: human,
    initiated_by: human,
    run_id: null,
    created_at: 1,
  };
  return {
    issue: {
      ...source,
      id: issueId,
      department_id: department,
      department_name: "Backend",
      number: 1,
      title: "Timing",
      status: "open",
      opened_by: human,
      origin_message_id: null,
      worker: null,
      latest_run: null,
      updated_at: 2,
    },
    body: "Details",
    branch: null,
    repository: {
      id: uuid(21),
      name: "orders",
      daemon_id: uuid(22),
      daemon_name: "host",
    },
    thread: {
      messages: {
        items: [
          {
            ...source,
            id: uuid(messages),
            kind: "comment",
            body: String(messages),
            linked_issue_id: null,
            source_run_id: null,
            delivery: "none",
            delivery_run_id: null,
            mentions: [],
          },
        ],
        next_before: messages === 2 ? uuid(messages) : null,
      },
      attempts: empty,
      activity: {
        items: [
          {
            ...source,
            id: uuid(activity),
            issue_id: issueId,
            action: "message_posted",
            before: null,
            after: uuid(activity - 2),
          },
        ],
        next_before: activity === 4 ? uuid(activity) : null,
      },
    },
  };
}

type Options = {
  workspace?: Workspace;
  issueId?: string | null;
  poll?: boolean;
  run?: Run | null;
  paused?: boolean;
};
declare global {
  interface Window {
    mountProbe: (options: Options) => void;
    probe: {
      index: ReturnType<typeof useWorkspace>;
      issue: ReturnType<typeof useIssue>;
      action: ReturnType<typeof useAction>;
      run: ReturnType<typeof useRun>;
    };
    sessionEnds: unknown[];
  }
}

// Compile the actual hooks and React into an in-memory browser fixture.
// No test entry point or globals ship in the application.
let bundle: string;
test.beforeAll(async () => {
  const entry = resolve("tests/data.spec.ts");
  const output = await build({
    configFile: false,
    logLevel: "silent",
    define: { "process.env.NODE_ENV": '"development"' },
    plugins: [
      {
        name: "probe",
        load(path) {
          if (path === entry)
            return `
        import {createElement as h, StrictMode} from "react";
        import {createRoot} from "react-dom/client";
        import {WorkspaceProvider,useWorkspace,useIssue,useAction,useRun} from "../src/product/data";
        const root=createRoot(document.querySelector("main"));
        window.sessionEnds=[];
        function Probe({issueId=null,run=null,poll=false}) {
          window.probe={index:useWorkspace(),issue:useIssue("${department}",issueId,poll),action:useAction(),run:useRun(run)};
          return h("output",null,window.probe.issue.data?.body);
        }
        window.mountProbe=options=>root.render(h(StrictMode,null,h(WorkspaceProvider,{
          workspace:options.workspace ?? ${JSON.stringify(workspace)}, identityId:"${identityId}",
          paused:options.paused,onSessionEnd:reason=>window.sessionEnds.push(reason),
        },h(Probe,options))));
      `;
        },
      },
    ],
    build: { write: false, lib: { entry, name: "Probe", formats: ["iife"] } },
  });
  if (!Array.isArray(output)) throw Error("Missing fixture");
  bundle = output[0].output[0].code;
});

async function setup(
  page: Page,
  handler: (route: Route, url: URL) => Promise<void> | undefined,
) {
  await page.route("**/*", async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/probe")
      return route.fulfill({ contentType: "text/html", body: "<main></main>" });
    if (!url.pathname.startsWith("/api/")) return route.abort();
    const response = handler(route, url);
    if (response) return response;
    if (url.pathname.includes("/issues/"))
      return route.fulfill({
        json: detail(url.pathname.split("/").at(-1)!, url.searchParams),
      });
    return route.fulfill({ json: empty });
  });
  await page.goto("/probe");
  await page.addScriptTag({ content: bundle });
}
const mount = (page: Page, options: Options) =>
  page.evaluate((options) => window.mountProbe(options), options);
const hidden = (page: Page, value: boolean) =>
  page.evaluate((value) => {
    Object.defineProperty(document, "hidden", { value, configurable: true });
    document.dispatchEvent(new Event("visibilitychange"));
  }, value);

// Keep timers stopped while Chromium commits a render or waits for a
// routed response. Test-host contention must not start another poll.
async function freeze(page: Page) {
  await page.clock.install({ time: new Date("2026-01-01T00:00:00Z") });
  await page.clock.pauseAt(new Date("2026-01-01T00:10:00Z"));
}

async function until(page: Page, ready: () => boolean) {
  await expect
    .poll(
      async () => {
        await page.clock.runFor(1);
        return page.evaluate(ready);
      },
      { intervals: [10, 30, 100] },
    )
    .toBe(true);
}

test("older reads have independent cursors and survive refresh without duplicates", async ({
  page,
}) => {
  await freeze(page);
  const queries: string[] = [];
  let refreshed = false;
  await setup(page, (route, url) => {
    if (!url.pathname.includes("/issues/")) return undefined;
    queries.push(url.search);
    if (refreshed)
      return route.fulfill({
        json: { ...detail(first, url.searchParams), body: "Refreshed" },
      });
    return undefined;
  });
  await mount(page, { issueId: first });
  await until(page, () => !!window.probe?.issue.data);
  await page.evaluate(() => window.probe.issue.older("messages"));
  await until(
    page,
    () => window.probe.issue.data?.thread.messages.items.length === 2,
  );
  await page.evaluate(() => window.probe.issue.older("activity"));
  await until(
    page,
    () => window.probe.issue.data?.thread.activity.items.length === 2,
  );
  const thread = () => page.evaluate(() => window.probe.issue.data!.thread);
  const before = await thread();
  expect(before.messages.items.map((m) => m.body)).toEqual(["1", "2"]);
  expect(before.messages.next_before).toBeNull();
  expect(before.activity.next_before).toBeNull();
  refreshed = true;
  await page.evaluate(() => window.probe.issue.refresh());
  await until(page, () => window.probe.issue.data?.body === "Refreshed");
  expect(queries).toHaveLength(5);
  expect(queries).toEqual([
    "",
    "?messages_before=" + uuid(2),
    "?activity_before=" + uuid(4),
    "",
    "?messages_before=" + uuid(2) + "&activity_before=" + uuid(4),
  ]);
  expect(await thread()).toEqual(before);
});

test("a hidden preview and completed run resume outstanding work and stop at the tail", async ({
  page,
}) => {
  await freeze(page);
  const events: number[] = [];
  let details = 0;
  await setup(page, (route, url) => {
    if (url.pathname.includes("/issues/")) details++;
    if (url.pathname.endsWith("/events")) {
      const after = Number(url.searchParams.get("after"));
      events.push(after);
      const items = Array.from({ length: after === 0 ? 50 : 1 }, (_, i) => ({
        seq: after + i + 1,
        created_at: i,
        event:
          i === 49
            ? {
                type: "usage",
                input_tokens: Number.MAX_SAFE_INTEGER,
                output_tokens: "9007199254740992",
              }
            : { type: "text_delta", text: "step" },
      }));
      return route.fulfill({
        json: { items, next_after: after + items.length },
      });
    }
    return undefined;
  });
  await hidden(page, true);
  await mount(page, { issueId: first, run });
  await until(page, () => window.probe?.issue.loading);
  expect(events).toEqual([]);
  expect(details).toBe(0);
  await hidden(page, false);
  await until(
    page,
    () => window.probe.run.events.length === 50 && !!window.probe.issue.data,
  );
  await hidden(page, true);
  await page.clock.runFor(500);
  expect(events).toEqual([0]);
  await hidden(page, false);
  await until(page, () => window.probe.run.events.length === 51);
  expect(
    await page.evaluate(() =>
      window.probe.run.events.slice(-2).map((e) => e.event),
    ),
  ).toEqual([
    {
      type: "usage",
      input_tokens: Number.MAX_SAFE_INTEGER,
      output_tokens: "9007199254740992",
    },
    { type: "text_delta", text: "step" },
  ]);
  await hidden(page, true);
  await hidden(page, false);
  await page.clock.runFor(2000);
  expect(events).toEqual([0, 50]);
  expect(details).toBe(1);
});

test("a background cookie switch removes visible data on the next index poll without a focus event", async ({
  page,
}) => {
  await freeze(page);
  let switched = false;
  let afterSwitch = 0;
  await setup(page, (route) => {
    if (!switched) return undefined;
    afterSwitch++;
    return route.fulfill({ status: 404 });
  });
  await mount(page, { issueId: first });
  await until(
    page,
    () => !!window.probe?.issue.data && !window.probe.index.loading,
  );
  await expect(page.locator("output")).toHaveText("Details");
  switched = true;
  await page.clock.runFor(1500);
  await expect(page.locator("output")).toHaveCount(0);
  expect(await page.evaluate(() => window.sessionEnds)).toEqual(["changed"]);
  expect(await page.evaluate(() => window.probe.action.pair())).toBeNull();
  await page.clock.runFor(5000);
  expect(afterSwitch).toBe(1);
});

test("a cookie switch during machine repository pagination cannot stall ownership checks", async ({
  page,
}) => {
  await freeze(page);
  const machineId = uuid(55);
  const repositories = Array.from({ length: 50 }, (_, i) => ({
    id: uuid(200 - i),
    name: "repo-" + i,
    default_branch: null,
  }));
  const cursor = repositories.at(-1)!.id;
  const machine = {
    id: machineId,
    name: "shop",
    status: "online",
    paired_at: 1,
    last_seen_at: 4,
    revoked_at: null,
    runtimes: ["fake"],
    repositories,
    repositories_next_before: cursor,
  };
  const requests: string[] = [];
  let machines = 0;
  await setup(page, (route, url) => {
    if (machines >= 2) {
      requests.push(url.pathname.split("/").at(-1) + url.search);
      return route.fulfill({ status: 404 });
    }
    if (url.pathname.endsWith("/machines")) {
      machines++;
      return route.fulfill({ json: { ...empty, items: [machine] } });
    }
    if (url.pathname.endsWith("/repositories"))
      return route.fulfill({
        json: { ...empty, items: [{ ...repositories[0], id: uuid(150) }] },
      });
    return undefined;
  });
  await mount(page, { issueId: first });
  await until(
    page,
    () =>
      !!window.probe?.issue.data &&
      window.probe.index.machines[0]?.repositories.length === 51,
  );
  await page.clock.runFor(1500);
  await until(page, () => !!window.probe.index.error);
  expect(requests).toEqual(["repositories?before=" + cursor, "repositories"]);
  expect(await page.evaluate(() => window.sessionEnds)).toEqual([]);
  await page.clock.runFor(4000);
  await expect(page.locator("output")).toHaveCount(0);
  expect(requests).toEqual([
    "repositories?before=" + cursor,
    "repositories",
    "departments",
  ]);
  expect(await page.evaluate(() => window.sessionEnds)).toEqual(["changed"]);
});

test("a late reply for another route cannot replace the current detail or end its session", async ({
  page,
}) => {
  let previous: Route | undefined;
  await setup(page, (route, url) => {
    if (url.pathname.endsWith(first)) {
      previous = route;
      return Promise.resolve();
    }
    if (url.pathname.endsWith(uuid(19)))
      return route.fulfill({ json: detail(second, url.searchParams) });
    return undefined;
  });
  await mount(page, { issueId: first });
  await expect.poll(() => !!previous).toBe(true);
  await mount(page, { issueId: second });
  await page.waitForFunction(
    (id) => window.probe.issue.data?.issue.id === id,
    second,
  );
  await previous!.fulfill({ status: 401 });
  expect(await page.evaluate(() => window.sessionEnds)).toEqual([]);
  await mount(page, { issueId: uuid(19) });
  await page.waitForFunction(() => window.probe.issue.error);
  expect(await page.evaluate(() => window.probe.issue.data)).toBeNull();
});

test("focus and revalidation never replay writes and a new workspace forgets retry keys", async ({
  page,
}) => {
  const keys: string[] = [];
  let reads = 0;
  await setup(page, (route, url) => {
    if (url.pathname.endsWith("/departments")) reads++;
    if (url.pathname.endsWith("/actions")) {
      keys.push(route.request().headers()["idempotency-key"]);
      return route.fulfill({ status: 500, json: { code: "do not echo" } });
    }
    return undefined;
  });
  const submit = () =>
    page.evaluate(
      (id) =>
        window.probe.action.submit({
          action: "comment",
          issue_id: id,
          body: "hello",
        }),
      first,
    );
  await mount(page, {});
  await page.waitForFunction(() => window.probe && !window.probe.index.loading);
  expect(await submit()).toBeNull();
  await page.waitForFunction(() => window.probe.action.error);
  expect(await page.evaluate(() => window.probe.action.error)).not.toContain(
    "do not echo",
  );
  await mount(page, { paused: true });
  await page.waitForFunction(() => window.probe.index.paused);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  expect(await submit()).toBeNull();
  const before = reads;
  await mount(page, {});
  await expect.poll(() => reads).toBeGreaterThan(before);
  expect(keys).toHaveLength(1);
  await submit();
  expect(keys[1]).toBe(keys[0]);
  const next = { ...workspace, id: uuid(99), actor_id: uuid(98) };
  await mount(page, { workspace: next });
  await page.waitForFunction(
    (id) => window.probe.index.workspace.id === id,
    next.id,
  );
  await submit();
  expect(keys).toHaveLength(3);
  expect(keys[2]).not.toBe(keys[0]);
});

for (const write of [true, false]) {
  test(
    write
      ? "a slow live read cannot overwrite a write without manual refresh"
      : "repeated refreshes coalesce during a slow live read",
    async ({ page }) => {
      await freeze(page);
      const reads: Route[] = [];
      const receipt = {
        issue_id: first,
        department_id: department,
        message_id: uuid(90),
        run_id: null,
        delivery: "none",
      };
      await setup(page, (route, url) => {
        if (url.pathname.endsWith("/actions"))
          return route.fulfill({ json: receipt });
        if (url.pathname.endsWith(first)) {
          reads.push(route);
          return Promise.resolve();
        }
        return undefined;
      });
      await mount(page, { issueId: first, poll: true });
      await until(page, () => !!window.probe?.issue.loading);
      await page.clock.runFor(1);
      await expect.poll(() => reads.length).toBe(1);
      if (write) {
        const result = await page.evaluate(
          (id) =>
            window.probe.action.submit({
              action: "comment",
              issue_id: id,
              body: "new",
            }),
          first,
        );
        expect(result).toEqual(receipt);
      } else {
        await page.evaluate(() => {
          for (let i = 0; i < 4; i++) window.probe.issue.refresh();
        });
      }
      await page.clock.runFor(3000);
      expect(reads).toHaveLength(1);
      const issue = detail(first, new URLSearchParams());
      await reads[0].fulfill({ json: issue });
      await expect
        .poll(async () => {
          await page.clock.runFor(1);
          return reads.length;
        })
        .toBe(2);
      expect(await page.evaluate(() => window.probe.issue.data)).toBeNull();
      await reads[1].fulfill({ json: { ...issue, body: "new" } });
      await until(page, () => window.probe.issue.data?.body === "new");
      expect(reads).toHaveLength(2);
    },
  );
}

test.describe("Korean action errors", () => {
  test.use({ locale: "ko-KR" });
  test("show localized conflict copy, never a raw API message", async ({
    page,
  }) => {
    await setup(page, (route, url) =>
      url.pathname.endsWith("/actions")
        ? route.fulfill({
            status: 409,
            json: { code: "actor_name_taken", message: "private" },
          })
        : undefined,
    );
    await mount(page, {});
    await page.waitForFunction(
      () => window.probe && !window.probe.index.loading,
    );
    await page.evaluate(
      (id) =>
        window.probe.action.submit({ action: "start_issue", issue_id: id }),
      first,
    );
    await page.waitForFunction(() => window.probe.action.error);
    expect(await page.evaluate(() => window.probe.action.error)).toBe(
      "이 부서에서 이미 사용 중인 에이전트 이름입니다.",
    );
  });
});
