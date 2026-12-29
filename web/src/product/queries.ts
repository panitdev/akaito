import { RequestError, type Client } from "./client";
import { awaitingResponse } from "./labels";
import type {
  AgentCall,
  Approval,
  DepartmentDetail,
  IssueDetail,
  Page,
  RunEvent,
  Thread,
  ThreadQuery,
} from "./model";

// A long list must never prevent the owner from seeing another list.
export async function collect<T extends { id: string }>(
  load: (before?: string) => Promise<Page<T>>,
  limit = 20,
  first?: Page<T>,
) {
  const rows = new Map<string, T>();
  let current = first ?? (await load());
  for (let pages = 1; ; pages++) {
    for (const item of current.items) {
      if (rows.has(item.id)) throw new RequestError("internal");
      rows.set(item.id, item);
    }
    if (current.next_before === null || pages >= limit)
      return {
        items: Array.from(rows.values()),
        partial: current.next_before !== null,
        pages,
      };
    try {
      current = await load(current.next_before);
    } catch (error) {
      // A pending approval can expire between pages. Discard that snapshot,
      // read the current head once and leave any remaining pages to the next poll.
      if (!(error instanceof RequestError && error.code === "not_found"))
        throw error;
      const fresh = await load();
      return {
        items: fresh.items,
        partial: fresh.next_before !== null,
        pages: pages + 1,
      };
    }
  }
}

export async function readIndex(client: Client, signal: AbortSignal) {
  const departments = await collect((before) =>
    client.departments({ before }, signal),
  );
  const issues = await collect((before) => client.issues({ before }, signal));
  const machines = await collect(
    (before) => client.machines({ before }, signal),
    4,
  );
  let extra = 0;
  let repositories = false;
  for (const machine of machines.items) {
    if (!machine.repositories_next_before) continue;
    const result = await collect(
      (before) => client.repositories(machine.id, { before }, signal),
      21 - extra,
      {
        items: machine.repositories,
        next_before: machine.repositories_next_before,
      },
    );
    machine.repositories = result.items;
    machine.repositories_next_before = result.partial
      ? result.items.at(-1)!.id
      : null;
    repositories ||= result.partial;
    extra += result.pages - 1;
  }
  const approvals = await collect((before) =>
    client.approvals({ before }, signal),
  );
  return {
    departments: departments.items,
    issues: issues.items,
    machines: machines.items,
    approvals: approvals.items,
    partial: {
      departments: departments.partial,
      issues: issues.partial,
      machines: machines.partial,
      approvals: approvals.partial,
      repositories,
    },
    pages:
      departments.pages +
      issues.pages +
      machines.pages +
      approvals.pages +
      extra,
  };
}

function prepend<T extends { id: string }>(previous: Page<T>, older: Page<T>) {
  if (previous.items.length + older.items.length > threadLimit)
    throw new RequestError("limit");
  const loaded = new Set(previous.items.map((row) => row.id));
  if (older.items.some((row) => loaded.has(row.id)))
    throw new RequestError("internal");
  return {
    items: [...older.items, ...previous.items],
    next_before: older.next_before,
  };
}

const streams = ["messages", "attempts", "activity"] as const;
export const threadLimit = 300;

export type CallHistory = Page<AgentCall> & { oldest?: string };

export async function readCalls(
  load: (before?: string) => Promise<Page<AgentCall>>,
  previous: CallHistory | null,
  older: boolean,
): Promise<CallHistory | null> {
  // An older server has no calls route. A 404 for a cursor is still an error.
  let page;
  try {
    page = older && previous ? previous : await load();
  } catch (error) {
    if (
      !previous &&
      error instanceof RequestError &&
      error.code === "not_found"
    )
      return null;
    throw error;
  }
  const items = [...page.items];
  const seen = new Set(items.map((c) => c.id));
  // Refresh through the oldest requested delivery. Keep that boundary fixed
  // so a new arrival doesn't pull in another full page on every poll.
  const oldest = previous?.oldest;
  for (
    let n = 1;
    page.next_before && n < 6 && items.length < threadLimit;
    n++
  ) {
    if (!older && (!oldest || seen.has(oldest))) break;
    page = await load(page.next_before);
    if (items.length + page.items.length > threadLimit)
      throw new RequestError("limit");
    for (const item of page.items) {
      if (seen.has(item.id)) throw new RequestError("internal");
      seen.add(item.id);
      items.push(item);
    }
    if (older) break;
  }
  return {
    items,
    next_before: page.next_before,
    oldest: !older && oldest && seen.has(oldest) ? oldest : items.at(-1)?.id,
  };
}

export async function readThread<T extends IssueDetail | DepartmentDetail>(
  load: (query: ThreadQuery) => Promise<T>,
  previous: T | null,
  older?: keyof Thread,
) {
  const current = previous && older ? previous : await load({});
  if (!previous) return current;
  const thread = { ...current.thread };
  // Refresh loaded pages too. Names and delivery can change even on old rows.
  // An explicit older request advances only that stream by one page.
  for (let n = 1; n <= 6; n++) {
    const query: ThreadQuery = {};
    for (const key of streams) {
      const { items, next_before } = thread[key];
      if (
        next_before &&
        (older
          ? key === older
          : items.length < previous.thread[key].items.length)
      ) {
        if (items.length >= threadLimit || n === 6)
          throw new RequestError("limit");
        query[`${key}_before`] = next_before;
      }
    }
    if (!Object.keys(query).length) break;
    const extra = (await load(query)).thread;
    if (query.messages_before)
      thread.messages = prepend(thread.messages, extra.messages);
    if (query.attempts_before)
      thread.attempts = prepend(thread.attempts, extra.attempts);
    if (query.activity_before)
      thread.activity = prepend(thread.activity, extra.activity);
    if (older) break;
  }
  return { ...current, thread };
}

export type Progress = {
  events: RunEvent[];
  approvals: Approval[];
  historyLost: boolean;
  canSteer: boolean | null;
  truncated: boolean;
  more: boolean;
};

export async function readProgress(
  client: Client,
  signal: AbortSignal,
  runId: string,
  actorId: string,
  departmentId: string | null,
  previous: Progress | null,
): Promise<Progress> {
  const after = previous?.events.at(-1)?.seq ?? 0;
  const page = await client.events(runId, after, signal);
  let historyLost = previous?.historyLost ?? false;
  let canSteer = previous?.canSteer ?? null;
  let needsHistory = !previous || previous.approvals.some(awaitingResponse);
  for (const { event } of page.items) {
    switch (event.type) {
      case "turn_started":
        historyLost ||= event.history_lost;
        canSteer = event.can_steer;
        break;
      case "turn_finished":
      case "runtime_disconnected":
        canSteer = null;
        break;
      case "request_pending":
      case "request_withdrawn":
        needsHistory = true;
        break;
    }
  }
  const history = needsHistory
    ? await collect((before) =>
        client.approvals({ run_id: runId, before }, signal),
      )
    : null;
  const approvals = history?.items ?? previous!.approvals;
  if (
    approvals.some(
      (a) => a.actor_id !== actorId || a.department_id !== departmentId,
    )
  )
    throw new RequestError("internal");
  const events = [...(previous?.events ?? []), ...page.items].slice(-300);
  return {
    events,
    approvals,
    historyLost,
    canSteer,
    truncated:
      page.next_after > events.length ||
      (history?.partial ?? previous?.truncated ?? false),
    more: page.items.length === 50,
  };
}
