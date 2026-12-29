import { expect, test } from "@playwright/test";
import { createClient } from "../src/product/client";
import type { Approval, HumanAction } from "../src/product/model";
import { readCalls, readIndex, readProgress } from "../src/product/queries";
import { sample } from "./sample";

const uuid = (n: number) =>
  "00000000-0000-4000-8000-" + String(n).padStart(12, "0");
const identityId = uuid(1),
  workspaceId = uuid(2),
  actorId = uuid(3);
const department = uuid(4),
  issue = uuid(5),
  run = uuid(6),
  worker = uuid(7);
const prefix = "/api/workspaces/" + workspaceId;
const original = globalThis.fetch;
test.afterEach(() => {
  globalThis.fetch = original;
});

function fixture(reply: (url: URL) => Response | Promise<Response>) {
  const calls: { path: string; options: RequestInit; headers: Headers }[] = [];
  const controller = new AbortController();
  const ended: ("changed" | null)[] = [];
  globalThis.fetch = async (input, options = {}) => {
    const path = String(input);
    calls.push({ path, options, headers: new Headers(options.headers) });
    return reply(new URL(path, "https://example.invalid"));
  };
  const scope = {
    identityId,
    workspaceId,
    actorId,
    signal: controller.signal,
    onSessionEnd: (reason: "changed" | null) => {
      ended.push(reason);
    },
  };
  return { client: createClient(scope), controller, scope, calls, ended };
}

const empty = { items: [], next_before: null };
const pending: Approval = {
  id: uuid(8),
  run_id: run,
  department_id: department,
  issue_id: issue,
  actor_id: worker,
  kind: "command",
  summary: "Review command",
  created_at: 4,
  expires_at: 600004,
  decision: null,
  decided_by: null,
  decided_at: null,
  withdrawn_at: null,
  responded_at: null,
  allowed: null,
};

test("rejects malformed scope, path IDs, cursors and targets before fetching", async () => {
  const { client, calls, scope } = fixture(() => Response.json(empty));
  for (const bad of [
    "../actions",
    uuid(5) + "?token",
    uuid(5).replaceAll("-", ""),
    uuid(5) + "\n",
  ]) {
    for (const field of ["identityId", "actorId", "workspaceId"])
      expect(() => createClient({ ...scope, [field]: bad })).toThrow(
        "invalid_input",
      );
    expect(() => client.department(bad)).toThrow("invalid_input");
    expect(() => client.issue(department, bad)).toThrow("invalid_input");
    expect(() => client.events(bad)).toThrow("invalid_input");
    expect(() => client.approvals({ run_id: bad })).toThrow("invalid_input");
    expect(() => client.repositories(run, { before: bad })).toThrow(
      "invalid_input",
    );
    expect(() => client.revoke(bad)).toThrow("invalid_input");
    await expect(
      client.submit({ action: "start_issue", issue_id: bad }),
    ).rejects.toThrow("invalid_input");
  }
  for (const cursor of [-1, 0.4, Infinity, 2 ** 54])
    expect(() => client.events(run, cursor)).toThrow("invalid_input");
  expect(calls).toHaveLength(0);
});

test("binds writes to the original identity and reuses a lost product receipt key only for unchanged input", async () => {
  const comment: HumanAction = {
    action: "comment",
    issue_id: issue,
    body: "  새 메시지  ",
  };
  const receipt = {
    department_id: department,
    issue_id: issue,
    message_id: uuid(9),
    run_id: null,
    delivery: "none",
  };
  let attempt = 0;
  const { client, calls } = fixture(() => {
    if (++attempt === 1) throw Error("connection lost");
    if (attempt === 2) return Response.json({ ...receipt, issue_id: uuid(11) });
    if (attempt === 3)
      return Response.json({ code: "internal" }, { status: 500 });
    return Response.json(receipt);
  });
  await expect(client.submit(comment)).rejects.toThrow("unconfirmed");
  await expect(client.submit({ ...comment, body: "other" })).rejects.toThrow(
    "unconfirmed",
  );
  await expect(client.submit(comment)).rejects.toThrow("unconfirmed");
  expect(
    await client.submit({
      body: comment.body,
      issue_id: issue,
      action: "comment",
    }),
  ).toEqual(receipt);
  await client.submit(comment);
  const keys = calls.map(({ headers, options, path }) => {
    expect(path).toBe(prefix + "/actions");
    expect(options).toMatchObject({
      method: "POST",
      mode: "same-origin",
      credentials: "same-origin",
      redirect: "error",
      cache: "no-store",
    });
    expect(options.signal).toBeInstanceOf(AbortSignal);
    expect(headers.get("content-type")).toBe("application/json");
    expect(headers.get("x-pyratite-csrf")).toBe("1");
    expect(headers.get("x-akaito-expected-identity")).toBe(identityId);
    return headers.get("idempotency-key");
  });
  expect(calls[0].options.body).toEqual(calls[3].options.body);
  expect(JSON.parse(String(calls[0].options.body))).toEqual(comment);
  expect(keys[0]).toMatch(/^[0-9a-f-]{36}$/);
  expect(keys[0]).toBe(keys[2]);
  expect(keys[0]).toBe(keys[3]);
  expect(new Set(keys).size).toBe(3);
});

test("requires the matching decision, owner and approval including the original summary", async () => {
  const decided = {
    ...pending,
    decision: "allow_once",
    decided_by: actorId,
    decided_at: 31,
  };
  const replies = [
    { ...decided, decision: "deny" },
    { ...decided, decided_by: worker },
    { ...decided, summary: "another request" },
    decided,
  ];
  const { client, calls } = fixture(() => Response.json(replies.shift()));
  for (let i = 0; i < 3; i++) {
    await expect(client.decide(pending, "allow_once")).rejects.toThrow(
      "unconfirmed",
    );
    await expect(client.decide(pending, "deny")).rejects.toThrow("choice");
  }
  expect(await client.decide(pending, "allow_once")).toEqual(decided);
  expect(calls).toHaveLength(4);
  for (const { path, options, headers } of calls) {
    expect(path).toBe(prefix + "/approvals/" + pending.id + "/decision");
    expect(options.body).toBe('{"decision":"allow_once"}');
    expect(headers.has("idempotency-key")).toBe(false);
  }
});

test("checks pairing and revocation receipts without including codes in requests or errors", async () => {
  const replies = [
    Response.json({ code: "ABCD-EFGH", expires_at: 100 }, { status: 201 }),
    Response.json({ code: "untrusted text", expires_at: 100 }, { status: 201 }),
    Response.json({ id: uuid(12), revoked_at: 55 }),
    Response.json({ id: uuid(11), revoked_at: 55 }),
  ];
  const { client, calls } = fixture(() => replies.shift()!);
  expect((await client.pair()).expires_at).toBe(100);
  await expect(client.pair()).rejects.toThrow(/^unconfirmed$/);
  await expect(client.revoke(uuid(11))).rejects.toThrow("unconfirmed");
  expect((await client.revoke(uuid(11))).id).toBe(uuid(11));
  expect(calls.map((c) => c.path)).toEqual(
    [
      "/pairing-codes",
      "/pairing-codes",
      "/machines/" + uuid(11) + "/revoke",
      "/machines/" + uuid(11) + "/revoke",
    ].map((p) => prefix + p),
  );
  for (const { options } of calls) expect(options.body).toBe("{}");
});

test("aborts concurrent reads once on a missing or changed session and ignores stale authentication responses", async () => {
  for (const status of [401, 412]) {
    const { client, ended, calls } = fixture(
      () => new Response(null, { status }),
    );
    await Promise.allSettled([
      client.machines(),
      client.departments(),
      client.issues(),
    ]);
    expect(ended).toEqual([status === 401 ? null : "changed"]);
    expect(calls.every((c) => c.options.signal?.aborted)).toBe(true);
    await expect(client.pair()).rejects.toThrow();
    expect(calls).toHaveLength(3);
  }
  const { client, controller, ended } = fixture(
    () => new Response(null, { status: 401 }),
  );
  const read = client.machines();
  controller.abort();
  await expect(read).rejects.toThrow();
  expect(ended).toEqual([]);
});

test("only unfiltered workspace collection 404s end access", async () => {
  for (const list of [
    "departments",
    "issues",
    "machines",
    "approvals",
  ] as const) {
    let switched = false;
    const { client, ended, calls } = fixture(() =>
      switched ? new Response(null, { status: 404 }) : Response.json(empty),
    );
    await client[list]();
    switched = true;
    await expect(client[list]({ before: undefined })).rejects.toThrow(
      "unauthorized",
    );
    expect(ended).toEqual(["changed"]);
    expect(calls.at(-1)?.options.signal?.aborted).toBe(true);
    await expect(client.pair()).rejects.toThrow();
    expect(calls).toHaveLength(2);
  }

  const { client, ended } = fixture(() => new Response(null, { status: 404 }));
  for (const request of [
    () => client.department(department),
    () => client.issue(department, issue),
    () => client.issues({ department_id: department }),
    () => client.approvals({ run_id: run }),
    () => client.repositories(uuid(19)),
    () => client.events(run),
    () => client.departments({ before: department }),
    () => client.issues({ before: issue }),
    () => client.machines({ before: uuid(19) }),
    () => client.approvals({ before: pending.id }),
    () => client.submit({ action: "start_issue", issue_id: issue }),
  ])
    await expect(request()).rejects.toThrow("not_found");
  expect(ended).toEqual([]);
});

test("rejects malformed pages, wrong runs and missing or duplicate event sequences", async () => {
  const row = {
    seq: 2,
    created_at: 1,
    event: { type: "turn_started", history_lost: false, can_steer: true },
  };
  const invalid = [
    ...[
      -1,
      9007199254740992,
      "9007199254740991",
      "09007199254740992",
      "9223372036854775808",
      "9007199254740992a",
    ].map((input_tokens) => ({
      items: [
        {
          ...row,
          seq: 1,
          event: { type: "usage", input_tokens, output_tokens: 0 },
        },
      ],
      next_after: 1,
    })),
    { items: [row], next_after: 2 },
    { items: [], next_after: 1 },
    {
      items: [{ ...row, seq: 1, event: { ...row.event, can_steer: "yes" } }],
      next_after: 1,
    },
    {
      items: [
        { ...row, seq: 1 },
        { ...row, seq: 1 },
      ],
      next_after: 2,
    },
  ];
  for (const response of invalid) {
    const { client } = fixture(() => Response.json(response));
    await expect(client.events(run)).rejects.toThrow("internal");
  }
  for (const response of [
    { items: [pending], next_before: uuid(99) },
    { items: [pending, pending], next_before: null },
    { items: [{ ...pending, run_id: uuid(21) }], next_before: null },
    { items: null, next_before: null },
  ]) {
    const { client } = fixture(() => Response.json(response));
    await expect(client.approvals({ run_id: run })).rejects.toThrow("internal");
  }
});

test("keeps other lists and merged repositories accessible when one list reaches its page limit", async () => {
  const first = { id: uuid(20), name: "one", default_branch: null };
  const second = { ...first, id: uuid(19), name: "two" };
  const machine = {
    id: uuid(21),
    name: "shop",
    status: "online",
    paired_at: 1,
    last_seen_at: 4,
    revoked_at: null,
    runtimes: ["fake"],
    repositories: [first],
    repositories_next_before: first.id,
  };
  let n = 2000;
  const { client, scope, calls } = fixture((url) => {
    if (url.pathname.endsWith("/approvals")) {
      const items = Array.from({ length: 50 }, () => ({
        ...pending,
        id: uuid(n--),
      }));
      return Response.json({ items, next_before: items.at(-1)!.id });
    }
    if (url.pathname.endsWith("/machines"))
      return Response.json({ ...empty, items: [machine] });
    if (url.pathname.endsWith("/repositories"))
      return Response.json({ ...empty, items: [second] });
    return Response.json(empty);
  });
  const index = await readIndex(client, scope.signal);
  expect(index.approvals).toHaveLength(1000);
  expect(index.partial).toEqual({
    departments: false,
    machines: false,
    issues: false,
    repositories: false,
    approvals: true,
  });
  expect(index.machines[0].repositories).toEqual([first, second]);
  expect(calls[3].path).toBe(
    prefix + "/machines/" + machine.id + "/repositories?before=" + first.id,
  );
  expect(calls[5].path).toBe(prefix + "/approvals?before=" + uuid(1951));
  expect(calls).toHaveLength(24);
});

test("keeps history loss across turns and trims retained events without losing the cursor or decisions", async () => {
  const { client, scope, calls } = fixture((url) => {
    if (url.pathname.endsWith("/approvals"))
      return Response.json({
        ...empty,
        items: [
          { ...pending, decision: "expired", decided_at: pending.expires_at },
        ],
      });
    const after = Number(url.searchParams.get("after"));
    const items = Array.from({ length: after >= 350 ? 0 : 50 }, (_, i) => {
      const seq = after + i + 1;
      const event =
        seq === 1 || seq === 320
          ? {
              type: "turn_started",
              history_lost: seq === 1,
              can_steer: seq > 1,
            }
          : seq === 319
            ? { type: "turn_finished", outcome: "succeeded" }
            : { type: "text_delta", text: "next" };
      return { seq, event, created_at: seq };
    });
    return Response.json({ items, next_after: after + items.length });
  });
  const read = (previous: Awaited<ReturnType<typeof readProgress>> | null) =>
    readProgress(client, scope.signal, run, worker, department, previous);
  let progress = await read(null);
  expect(progress.canSteer).toBe(false);
  for (let n = 0; n < 7; n++) progress = await read(progress);
  expect(progress).toMatchObject({
    historyLost: true,
    canSteer: true,
    truncated: true,
    more: false,
  });
  expect(progress.events).toHaveLength(300);
  expect(progress.events[0].seq).toBe(51);
  expect(progress.events.at(-1)?.seq).toBe(350);
  expect(progress.approvals[0].decision).toBe("expired");
  expect(calls.filter((c) => c.path.includes("/events?")).at(-1)?.path).toBe(
    prefix + "/runs/" + run + "/events?after=350",
  );
});

test("a disappearing inbox cursor discards the stale count and rereads the head once", async () => {
  let reads = 0;
  const { client, scope } = fixture((url) => {
    if (url.pathname.endsWith("/approvals")) {
      reads++;
      if (reads === 1)
        return Response.json({ items: [pending], next_before: pending.id });
      if (url.searchParams.has("before"))
        return new Response(null, { status: 404 });
    }
    return Response.json(empty);
  });
  const index = await readIndex(client, scope.signal);
  expect(reads).toBe(3);
  expect(index.partial.approvals).toBe(false);
  expect(index.approvals).toEqual([]);
});

test("department calls preserve opaque cursors, including separate deliveries of one message", async () => {
  const { answer, forward } = sample().exchange();
  const head = { ...answer, id: "delivery.a+/b?&" };
  const other = { ...forward, message_id: head.message_id };
  const { client, calls } = fixture((url) => {
    expect(url.pathname).toBe(prefix + "/departments/" + department + "/calls");
    const before = url.searchParams.get("before");
    if (before === null)
      return Response.json({ items: [head], next_before: head.id });
    expect([...url.searchParams]).toEqual([["before", head.id]]);
    return Response.json({ items: [other], next_before: null });
  });
  expect(() => client.calls("../")).toThrow("invalid_input");
  expect(() => client.calls(department, { before: "" })).toThrow(
    "invalid_input",
  );
  const load = (before?: string) => client.calls(department, { before });
  const first = await readCalls(load, null, false);
  expect(first?.items).toEqual([head]);
  const both = await readCalls(load, first, true);
  expect(both).toEqual({
    items: [head, other],
    next_before: null,
    oldest: other.id,
  });
  expect(await readCalls(load, both, false)).toEqual(both);
  expect(calls).toHaveLength(4);
  for (const { options } of calls)
    expect(options).toMatchObject({
      method: "GET",
      cache: "no-store",
      credentials: "same-origin",
    });
});

test("validate call identities, state, source, mention ranges and page boundaries", async () => {
  const { answer } = sample().exchange();
  const unassigned = { ...answer, target: null, state: "missed" };
  const valid = { items: [unassigned], next_before: null };
  const { client } = fixture(() => Response.json(valid));
  expect(await client.calls(department)).toEqual(valid);
  for (const page of [
    ...[
      { id: "" },
      { message_id: 3 },
      { exchange_id: "not-a-run" },
      { sender: { ...answer.sender, kind: "human" } },
      { target: answer.sender },
      { target: null },
      { target: { ...answer.target, id: actorId } },
      { state: "queued" },
      { issue: { ...answer.issue, number: 0 } },
      { created_at: -1 },
      {
        mentions: [
          { start: 0, end: 1, kind: "worker", name: "Tansy", actor_id: worker },
        ],
      },
    ].map((patch) => ({ items: [{ ...answer, ...patch }], next_before: null })),
    { items: [answer, answer], next_before: null },
    { items: [answer], next_before: "wrong cursor" },
    { items: [], next_before: answer.id },
  ]) {
    const { client } = fixture(() => Response.json(page));
    await expect(client.calls(department)).rejects.toThrow("internal");
  }
});

test("validate optional addressed_to and distinguish an unassigned miss from a missing actor", async () => {
  const data = sample();
  const { answer } = data.exchange();
  const detail = data.issues[2];
  const { issue } = detail;
  const row = detail.thread.messages.items.at(-1)!;
  const read = (addressed_to: unknown) => {
    const messages = { items: [{ ...row, addressed_to }], next_before: null };
    const { scope } = fixture(() =>
      Response.json({ ...detail, thread: { ...detail.thread, messages } }),
    );
    const reader = createClient({
      ...scope,
      actorId: data.account.workspaces[0].actor_id,
    });
    return reader.issue(issue.department_id, issue.id);
  };
  for (const value of [
    undefined,
    [{ actor: null, state: "missed" }],
    [{ actor: answer.target, state: "pending" }],
  ])
    await expect(read(value)).resolves.toMatchObject({ issue });
  for (const value of [
    null,
    {},
    [{ actor: null, state: "pending" }],
    [{ state: "missed" }],
    [{ actor: answer.target, state: "unknown" }],
  ])
    await expect(read(value)).rejects.toThrow("internal");
});

test("new calls keep the requested history visible without pulling in another page for every arrival", async () => {
  const { answer } = sample().exchange();
  const rows = Array.from({ length: 12 }, (_, n) => ({
    ...answer,
    id: String(n),
  }));
  let head = 2;
  const reads: (string | undefined)[] = [];
  async function load(before?: string) {
    reads.push(before);
    const start = before ? Number(before) + 1 : head;
    const items = rows.slice(start, start + 3);
    return { items, next_before: items.at(-1)!.id };
  }
  let history = await readCalls(load, null, false);
  history = await readCalls(load, history, true);
  expect(reads.splice(0)).toEqual([undefined, "4"]);
  head--;
  history = await readCalls(load, history, false);
  expect(reads.splice(0)).toEqual([undefined, "3", "6"]);
  head--;
  rows[7] = { ...rows[7], state: "missed" };
  history = await readCalls(load, history, false);
  expect(reads).toEqual([undefined, "2", "5"]);
  expect(history?.items[7]).toMatchObject({ id: "7", state: "missed" });
  expect(history?.next_before).toBe("8");
});

test("owner activity calls coexist with agent calls and only agents can receive them", async () => {
  const { answer, question } = sample().exchange();
  const sender = { id: actorId, kind: "human", name: "Mina" };
  const owner = { ...question, sender, exchange_id: question.message_id };
  const page = { items: [owner, answer], next_before: null };
  const { client } = fixture(() => Response.json(page));
  expect(await client.calls(department)).toEqual(page);
  for (const target of [sender, null, { ...sender, id: uuid(25) }]) {
    const { client } = fixture(() =>
      Response.json({
        ...page,
        items: [{ ...owner, target, state: "missed" }],
      }),
    );
    await expect(client.calls(department)).rejects.toThrow("internal");
  }
});

test("a later successful edit retires only conflicting retry keys", async () => {
  const issue_id = issue;
  const first: HumanAction = {
    action: "update_issue",
    issue_id,
    title: "First",
  };
  const pairs: [HumanAction, HumanAction][] = [
    [first, { ...first, title: "Second" }],
    [
      { action: "update_issue", issue_id, body: "a" },
      { ...first, body: "b" },
    ],
    [
      { action: "set_priority", issue_id, priority: "none" },
      { action: "set_priority", issue_id, priority: "low" },
    ],
    [
      { action: "set_status", issue_id, status: "open" },
      { action: "mark_done", issue_id, reviewed_run_id: null },
    ],
    [
      { action: "add_label", issue_id, label: "Fix" },
      { action: "remove_label", issue_id, label: "FIX" },
    ],
    [
      { action: "remove_relation", issue_id, related_id: uuid(9) },
      { action: "add_relation", issue_id: uuid(9), related_id: issue },
    ],
  ];
  for (const [before, after] of pairs) {
    let lose = true;
    const { client, calls } = fixture(() => {
      if (lose) throw new Error("lost receipt");
      return Response.json({
        department_id: department,
        issue_id: JSON.parse(String(calls.at(-1)!.options.body)).issue_id,
        delivery: null,
        run_id: null,
        message_id: null,
      });
    });
    const unrelated: HumanAction = {
      action: "add_label",
      issue_id,
      label: "Backlog",
    };
    for (const action of [unrelated, before, before])
      await expect(client.submit(action)).rejects.toThrow("unconfirmed");
    const key = (i: number) => calls[i].headers.get("idempotency-key");
    expect(key(1)).toBe(key(2));
    lose = false;
    await client.submit(after);
    expect(client.isRetry(unrelated)).toBe(true);
    await client.submit(before);
    expect.soft(key(4), before.action).not.toBe(key(1));
  }
});
