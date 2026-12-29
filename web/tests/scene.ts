import {
  expect,
  test as base,
  type Locator,
  type Page,
  type Request,
  type Route as Interception,
} from "@playwright/test";
import type { EventPage, Page as List, Thread } from "../src/product/model";
import { href, type Route } from "../src/product/routes";
import { ids, now, sample } from "./sample";

export { expect, ids, now };

const uuid = /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/;
const routes = {
  home: { kind: "home", departmentId: ids.backend },
  issue: { kind: "issue", departmentId: ids.backend, issueId: ids.reconnect },
  quick: {
    kind: "issue",
    departmentId: ids.backend,
    issueId: ids.reconnect,
    view: "quick",
  },
  log: {
    kind: "issue",
    departmentId: ids.backend,
    issueId: ids.reconnect,
    view: "log",
  },
  issues: { kind: "issues" },
  inbox: { kind: "inbox" },
  machines: { kind: "machines" },
  settings: { kind: "settings", departmentId: ids.backend },
  welcome: { kind: "welcome" },
} satisfies Record<string, Route>;
export type Screen = keyof typeof routes;

function query(params: URLSearchParams, ...keys: string[]) {
  for (const key of params.keys()) {
    expect(keys, "unexpected query parameter").toContain(key);
    expect(params.getAll(key)).toHaveLength(1);
  }
}

function byDate(
  a: { created_at: number; id: string },
  b: { created_at: number; id: string },
) {
  return b.created_at - a.created_at || b.id.localeCompare(a.id);
}

class MissingRecord extends Error {}

export class Scene {
  readonly data = sample();
  readonly workspace = this.data.account.workspaces[0];
  readonly api = "/api/workspaces/" + this.workspace.id;
  readonly posts: Request[] = [];
  onPost?: (path: string, route: Interception) => Promise<void>;
  pageSize = 50;
  private empty = false;
  private postedBeforeEntry = 0;
  private readonly page: Page;

  constructor(page: Page) {
    this.page = page;
  }

  // The named welcome screen uses an empty Studio. Pass a Route to retain custom data.
  async goto(destination: Screen | Route) {
    const empty = destination === "welcome";
    // A hash change alone would retain data from the other Studio.
    if (this.empty !== empty && this.page.url() !== "about:blank") {
      await this.page.goto("about:blank");
    }
    this.empty = empty;
    this.postedBeforeEntry = this.posts.length;
    const route =
      typeof destination === "string" ? routes[destination] : destination;
    await this.page.goto("/" + href(this.workspace.id, route));
  }

  async pair(button: Locator) {
    const endpoint = this.api + "/pairing-codes";
    const requests = () =>
      this.posts
        .slice(this.postedBeforeEntry)
        .filter((post) => new URL(post.url()).pathname === endpoint);
    expect(requests()).toHaveLength(0);
    await expect(
      this.page.getByText(this.data.pairing.code, { exact: false }),
    ).toHaveCount(0);
    const pending = this.page.waitForResponse(
      (response) => new URL(response.url()).pathname === endpoint,
    );
    await button.click();
    expect((await pending).status()).toBe(201);
    await expect(
      this.page.getByText(this.data.pairing.code, { exact: false }),
    ).toBeVisible();
    expect(requests()).toHaveLength(1);
    expect(this.page.url()).not.toContain(this.data.pairing.code);
  }

  private list<T extends { id: string }>(
    rows: T[],
    before: string | null,
    ascending = false,
  ): List<T> {
    const cursor =
      before === null ? -1 : rows.findIndex((row) => row.id === before);
    if (before !== null && cursor < 0) throw new MissingRecord();
    const start = cursor + 1;
    const items = rows.slice(start, start + this.pageSize);
    const next_before =
      start + items.length < rows.length ? items.at(-1)!.id : null;
    return { items: ascending ? items.reverse() : items, next_before };
  }

  private thread(data: Thread, params: URLSearchParams): Thread {
    query(
      params,
      "stream",
      "messages_before",
      "attempts_before",
      "activity_before",
    );
    const filter = params.get("stream");
    expect([null, "comments", "log"]).toContain(filter);
    const messages = data.messages.items
      .map((m) => ({ ...m, stream: m.stream ?? ("log" as const) }))
      .filter((m) => !filter || m.stream === filter);
    const stream = <T extends { id: string }>(page: List<T>, key: string) =>
      this.list([...page.items].reverse(), params.get(key), true);
    return {
      messages: stream(
        { ...data.messages, items: messages },
        "messages_before",
      ),
      attempts: stream(data.attempts, "attempts_before"),
      activity: stream(data.activity, "activity_before"),
    };
  }

  private read(path: string, params: URLSearchParams) {
    if (
      !Number.isInteger(this.pageSize) ||
      this.pageSize < 1 ||
      this.pageSize > 50
    )
      throw new Error("Scene page size must be between 1 and 50");
    const { departments, issues, machines, approvals, events } = this.empty
      ? {
          departments: [],
          issues: [],
          machines: [],
          approvals: [],
          events: new Map<string, never[]>(),
        }
      : this.data;
    const before = params.get("before");
    const [resource, id, child, ...extra] = path.split("/");
    if (path === "") {
      query(params);
      return this.workspace;
    }
    if (path === "providers")
      return {
        available: false,
        openai: { configured: false },
        anthropic: { configured: false },
      };
    if (path === "departments") {
      query(params, "before");
      return this.list(
        departments.map((d) => d.department),
        before,
      );
    }
    if (path === "issues") {
      query(params, "department_id", "before");
      const filter = params.get("department_id");
      if (
        filter !== null &&
        !departments.some((d) => d.department.id === filter)
      )
        throw new MissingRecord();
      return this.list(
        issues
          .map((d) => d.issue)
          .filter((i) => filter === null || i.department_id === filter)
          .sort(byDate),
        before,
      );
    }
    if (path === "machines") {
      query(params, "before");
      return this.list(
        machines.map((machine) => {
          const repositories = this.list(machine.repositories, null);
          return {
            ...machine,
            repositories: repositories.items,
            repositories_next_before: repositories.next_before,
          };
        }),
        before,
      );
    }
    if (path === "approvals") {
      query(params, "run_id", "before");
      const run = params.get("run_id");
      if (run !== null && !events.has(run)) throw new MissingRecord();
      const records = approvals.filter((a) => {
        if (run !== null) return a.run_id === run;
        const source =
          a.issue_id === null
            ? departments.find((d) => d.department.id === a.department_id)
            : issues.find((i) => i.issue.id === a.issue_id);
        const attempt = source?.thread.attempts.items.find(
          (r) => r.id === a.run_id,
        );
        return (
          a.decision === null &&
          a.expires_at > now &&
          attempt?.status === "waiting_approval"
        );
      });
      return this.list(records.sort(byDate), before);
    }
    if (id && uuid.test(id) && !extra.length) {
      if (resource === "departments" && child === "calls") {
        query(params, "before");
        if (!departments.some((d) => d.department.id === id))
          throw new MissingRecord();
        return this.list(this.data.calls.get(id) ?? [], before);
      }
      if (resource === "departments" && child === undefined) {
        const detail = departments.find((d) => d.department.id === id);
        if (!detail) throw new MissingRecord();
        return { ...detail, thread: this.thread(detail.thread, params) };
      }
      if (resource === "issues" && child === "candidates") {
        query(params, "q", "before");
        const detail = issues.find((d) => d.issue.id === id);
        if (!detail) throw new MissingRecord();
        const q = params.get("q")!.toLowerCase();
        return this.list(
          issues
            .map((d) => d.issue)
            .filter(
              (i) =>
                i.id !== id &&
                !detail.related?.some((r) => r.id === i.id) &&
                (i.title.toLowerCase().includes(q) ||
                  String(i.number) === q.replace(/^#/, "")),
            )
            .sort(byDate),
          before,
        );
      }
      if (resource === "issues" && child === undefined) {
        const detail = issues.find((d) => d.issue.id === id);
        if (!detail) throw new MissingRecord();
        return { ...detail, thread: this.thread(detail.thread, params) };
      }
      if (resource === "machines" && child === "repositories") {
        query(params, "before");
        const machine = machines.find((m) => m.id === id);
        if (!machine) throw new MissingRecord();
        return this.list(machine.repositories, before);
      }
      if (resource === "runs" && child === "events") {
        query(params, "after");
        const cursor = params.get("after") ?? "0";
        expect(cursor).toMatch(/^\d+$/);
        const after = Number(cursor);
        const rows = events.get(id);
        if (!rows || after > rows.length) throw new MissingRecord();
        const items = rows.slice(after, after + this.pageSize);
        return {
          items,
          next_after: items.at(-1)?.seq ?? after,
        } satisfies EventPage;
      }
    }
    throw new Error("Unexpected GET " + path);
  }

  async handle(route: Interception, origin: string | undefined) {
    const request = route.request();
    const { origin: target, pathname, searchParams } = new URL(request.url());
    expect(target).toBe(origin);
    const method = request.method();
    const account = this.data.account;
    if (method === "GET") {
      if (pathname === "/" || pathname.startsWith("/assets/"))
        return route.continue();
      if (pathname === "/auth/v1/whoami") {
        return route.fulfill({
          json: {
            username: "mina",
            identity: { id: account.identity_id, display_name: account.name },
          },
          headers: { "Set-Cookie": "pyratite_session=test; Path=/; HttpOnly" },
        });
      }
      if (pathname === "/auth/v1/registration")
        return route.fulfill({ json: { enabled: true, domain: null } });
      if (pathname === "/auth/v1/login") {
        return route.fulfill({
          json: {
            flow_id: "flow",
            csrf_token: "token",
            registration_mode: "open",
          },
        });
      }
    }
    expect(await request.headerValue("cookie")).toContain(
      "pyratite_session=test",
    );
    const headers = { "Cache-Control": "no-store" };
    if (method === "GET" && pathname === "/api/session") {
      query(searchParams);
      return route.fulfill({ headers, json: account });
    }
    if (pathname !== this.api && !pathname.startsWith(this.api + "/")) {
      throw new Error("Unexpected workspace or endpoint " + pathname);
    }
    if (pathname === this.api + "/")
      throw new Error("Unexpected trailing slash");
    const path = pathname.slice(this.api.length + 1);
    if (method === "GET") {
      try {
        const json = this.read(path, searchParams);
        return route.fulfill({ headers, json });
      } catch (error) {
        if (!(error instanceof MissingRecord)) throw error;
        return route.fulfill({
          headers,
          status: 404,
          json: { code: "not_found" },
        });
      }
    }
    expect(method).toBe("POST");
    query(searchParams);
    this.posts.push(request);
    expect(request.headers()).toMatchObject({
      "content-type": "application/json",
      "x-pyratite-csrf": "1",
      "x-akaito-expected-identity": account.identity_id,
    });
    if (path === "actions") {
      expect(request.headers()["idempotency-key"]).toMatch(uuid);
    } else if (path === "pairing-codes") {
      expect(request.postDataJSON()).toEqual({});
    } else {
      const [resource, id, action, ...extra] = path.split("/");
      const decision = resource === "approvals" && action === "decision";
      const revoke = resource === "machines" && action === "revoke";
      if (extra.length || !uuid.test(id) || !(decision || revoke))
        throw new Error("Unexpected POST " + path);
    }
    if (this.onPost) return this.onPost(path, route);
    if (path === "pairing-codes") {
      return route.fulfill({ headers, status: 201, json: this.data.pairing });
    }
    throw new Error("Unexpected POST " + path);
  }
}

export const test = base.extend<{ scene: Scene }>({
  scene: async ({ page, baseURL }, use) => {
    const scene = new Scene(page);
    await page.clock.setFixedTime(now);
    await page.route("**/*", (route) => scene.handle(route, baseURL));
    await use(scene);
  },
});
