import type {
  Activity,
  Actor,
  Department,
  Issue,
  IssueStatus,
  Message,
  Run,
  RunEvent,
  Thread,
} from "./model";
import { endedDelivery, type Status } from "./labels";
import { language } from "../text";

export function isLive(run: Run) {
  return [
    "queued",
    "starting",
    "running",
    "waiting_approval",
    "canceling",
  ].includes(run.status);
}

// A follow-up can begin a new turn without changing the run. Never join
// partial prose across the boundary or substitute it for a recorded result.
export function preview(events: RunEvent[]) {
  let text = "";
  for (const { event } of events) {
    // Keep a finished text until its saved message takes over.
    if (event.type === "turn_started") text = "";
    if (event.type === "text_delta") text += event.text;
  }
  return text || undefined;
}

export function delivery(message: Message, target?: Run, lang = language) {
  const ko = lang === "ko";
  if (message.delivery === "missed")
    return endedDelivery(message.delivery, lang);

  if (message.delivery === "none")
    return ko ? "기록만 됨" : "Saved without delivery";
  if (!target || !isLive(target) || target.status === "canceling")
    return ko ? "전달 미확인" : "Delivery unconfirmed";
  if (message.delivery === "queued")
    return ko ? "전달 대기 중" : "Queued for delivery";
  if (message.delivery === "steer")
    return ko ? "현재 턴에 전달 중" : "Sending to the current turn";
  return ko ? "전달 확인 대기 중" : "Awaiting delivery confirmation";
}

type TurnRow =
  | {
      type: "turn";
      key: string;
      woke: boolean;
      result?: Message;
      run?: Run;
      issues?: Issue[];
    }
  | { type: "notice"; message: Message; issue?: Issue }
  | {
      type: "human";
      message: Message;
      target?: Run;
      key: string;
      issues?: Issue[];
    };

export function transcript(
  department: Department,
  thread: Thread,
  indexed: Issue[],
  wakeRunId?: string | null,
) {
  const messages = thread.messages.items;
  const attempts = thread.attempts.items;
  // A newer wake-up can replace last_wakeup while older turns are still visible.
  const fired = new Set(
    thread.activity.items
      .filter((a) => a.action === "wakeup_fired" && a.actor.kind === "system")
      .map((a) => a.after),
  );
  if (wakeRunId) fired.add(wakeRunId);
  const runs = new Map(attempts.map((run) => [run.id, run]));
  const origins = new Map<string, string>();
  const replies = new Map<string, Message>();
  for (const run of attempts)
    if (run.origin_message_id) origins.set(run.origin_message_id, run.id);

  // Several human messages can share one attempt. Associate its cards and
  // progress once, with the result or the last visible input while running.
  for (const message of messages) {
    if (message.run_id && message.actor.kind === "coordinator")
      replies.set(message.run_id, message);
    origins.set(
      message.id,
      message.run_id ??
        message.delivery_run_id ??
        origins.get(message.id) ??
        message.id,
    );
  }
  // A card may be anchored by an attempt or its input/result on a separate page.
  const visibleTurns = new Set([...runs.keys(), ...origins.values()]);
  const issues = new Map<string, Issue>();
  const cards = new Map<string, Issue[]>();
  for (const issue of [...indexed].reverse()) {
    if (issue.department_id !== department.id) continue;
    issues.set(issue.id, issue);
    const key =
      issue.run_id ??
      (issue.origin_message_id && origins.get(issue.origin_message_id));
    if (key && visibleTurns.has(key)) {
      const group = cards.get(key) ?? [];
      group.push(issue);
      cards.set(key, group);
    }
  }
  const rows: TurnRow[] = [];
  // Every completed run posts a result, even when its body is empty.
  // Unmatched completed attempts precede the retained message page.
  // Keep the run key when loading its result to preserve disclosure focus.
  for (const run of attempts) {
    if (!replies.has(run.id) && !isLive(run) && run.status !== "unknown")
      rows.push({
        type: "turn",
        key: run.id,
        woke: fired.has(run.id),
        run,
        issues: cards.get(run.id),
      });
  }

  const shown = new Set<string>();
  for (const message of messages) {
    const key = origins.get(message.id)!;
    const target = runs.get(key);
    if (message.kind === "notice") {
      const id = message.linked_issue_id;
      if (!id) continue;
      const issue = issues.get(id);
      rows.push({ type: "notice", message, issue });
    } else if (message.actor.kind === "human") {
      const attached =
        !replies.has(key) && !target && !shown.has(key)
          ? cards.get(key)
          : undefined;
      rows.push({ type: "human", message, target, key, issues: attached });
      if (attached) shown.add(key);
    } else {
      const last = replies.get(key) === message;
      const run = last ? target : undefined;
      const linked = last ? cards.get(key) : undefined;
      // A stopped result can arrive before its independent attempt page.
      if (!run && !message.body && !linked?.length) continue;
      rows.push({
        type: "turn",
        key: last ? key : message.id,
        woke: last && fired.has(key),
        result: message,
        run,
        issues: linked,
      });
      if (last) shown.add(key);
    }
  }
  for (const run of attempts) {
    if (shown.has(run.id) || (!isLive(run) && run.status !== "unknown"))
      continue;
    rows.push({
      type: "turn",
      key: run.id,
      woke: fired.has(run.id),
      run,
      issues: cards.get(run.id),
    });
  }
  return rows;
}

const statuses: IssueStatus[] = [
  "open",
  "in_progress",
  "in_review",
  "done",
  "canceled",
];

export type Change = {
  type: "change";
  activity: Activity;
  status?: Status;
  worker?: Actor;
  assigned?: boolean;
};

function resolveChange(
  activity: Activity,
  previous: Activity | undefined,
  next: Activity | undefined,
  runs: Map<string, Run>,
  names: Map<string, Actor>,
): Change | null {
  const { actor, action, after, before, created_at } = activity;
  const related = (row: Activity | undefined) =>
    row?.actor.id === actor.id &&
    row.run_id === activity.run_id &&
    row.created_at === created_at;

  switch (action) {
    case "title_changed":
      if (next?.action === action && next.actor.id === actor.id) return null;
      return { type: "change", activity };
    case "relation_added":
    case "relation_removed":
    case "priority_changed":
    case "label_added":
    case "label_removed":
    case "body_changed":
    case "issue_opened":
    case "machine_revoked":
      return { type: "change", activity };
    case "worker_assigned":
      if (next?.action === "run_queued" && related(next)) return null;
      return { type: "change", activity, worker: names.get(after ?? "") };
    case "worker_retired":
      return { type: "change", activity, worker: names.get(before ?? "") };
    case "run_queued": {
      const run = runs.get(after ?? "");
      const assigned =
        previous?.action === "worker_assigned" && related(previous);
      const worker =
        run?.actor ?? (assigned ? names.get(previous.after ?? "") : undefined);
      const status =
        run?.status === "running"
          ? "running"
          : run?.started_at != null
            ? "starting"
            : "queued";
      return { type: "change", activity, assigned, worker, status };
    }
    case "status_changed": {
      // Starting an attempt also changes the status in the same transaction.
      if (
        after === "in_progress" &&
        previous?.action === "run_queued" &&
        related(previous)
      )
        return null;
      const status = statuses.find((s) => s === after);
      return status ? { type: "change", activity, status } : null;
    }
    case "run_stopping":
      return {
        type: "change",
        activity,
        status: "canceling",
        worker: runs.get(after ?? "")?.actor,
      };
    default:
      return null;
  }
}

type IssueRow =
  | Change
  | { type: "message"; message: Message; target?: Run }
  | { type: "attempt"; run: Run; result?: Message };

export function issueTimeline(issue: Issue, thread: Thread) {
  const { worker, latest_run } = issue;
  const runs = new Map(thread.attempts.items.map((run) => [run.id, run]));
  if (latest_run) runs.set(latest_run.id, latest_run);
  // The activity walk consumes runs. Older inputs still need the actor of
  // the original delivery, even after the worker has been replaced.
  const targets = new Map(runs);
  const names = new Map(
    thread.attempts.items.map(({ actor }) => [actor.id, actor]),
  );
  if (worker) names.set(worker.id, worker);
  for (const { actor } of thread.activity.items)
    if (actor.kind === "worker") names.set(actor.id, actor);
  const results = new Map<string, Message>();
  const messages = new Map<string, Message>();
  for (const message of thread.messages.items) {
    if (message.actor.kind === "worker")
      names.set(message.actor.id, message.actor);
    messages.set(message.id, message);
    if (message.kind === "result" && message.run_id) {
      const run = runs.get(message.run_id);
      if (!run || run.actor.id === message.actor.id)
        results.set(message.run_id, message);
    }
  }

  function comment(message: Message): IssueRow {
    return {
      type: "message",
      message,
      target: targets.get(message.delivery_run_id ?? ""),
    };
  }
  function attempt(run: Run): IssueRow {
    return { type: "attempt", run, result: results.get(run.id) };
  }

  // Activity gives insertion order even when two operations share a timestamp.
  // The text and progress themselves live in independently paged streams.
  const rows = thread.activity.items.map((event, index, all) => {
    if (event.action === "message_posted" && event.after) {
      const message = messages.get(event.after);
      messages.delete(event.after);
      return message ? comment(message) : null;
    }
    if (event.action === "run_finished" && event.run_id) {
      const run = runs.get(event.run_id);
      const result = results.get(event.run_id);
      runs.delete(event.run_id);
      if (result) messages.delete(result.id);
      return run ? attempt(run) : result ? comment(result) : null;
    }
    return resolveChange(event, all[index - 1], all[index + 1], runs, names);
  });

  // Before the activity window, each finished run's result anchors it in
  // the message stream. Missing results precede the loaded messages. Walk
  // both streams in insertion order even if the server clock went backwards.
  const earlier: IssueRow[] = [];
  const remaining = Array.from(messages.values());
  let cursor = 0;
  for (const run of runs.values()) {
    if (run.ended_at === null) continue;
    const result = results.get(run.id);
    const index = result ? remaining.indexOf(result, cursor) : -1;
    if (index >= 0) {
      earlier.push(...remaining.slice(cursor, index).map(comment));
      cursor = index + 1;
    }
    earlier.push(attempt(run));
  }
  earlier.push(...remaining.slice(cursor).map(comment));

  const ordered = [...earlier, ...rows.filter((row) => row !== null)];
  if (latest_run && latest_run.ended_at === null)
    ordered.push(attempt(latest_run));
  return ordered;
}
