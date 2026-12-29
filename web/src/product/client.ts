import type {
  Activity,
  Actor,
  AgentCall,
  Approval,
  ApprovalQuery,
  CallActor,
  CallState,
  Decision,
  Department,
  DepartmentDetail,
  DepartmentSettings,
  ErrorCode,
  EventPage,
  HumanAction,
  Issue,
  IssueDetail,
  IssueQuery,
  Machine,
  MachineRepository,
  Message,
  Page,
  PageQuery,
  PairingCode,
  ProgressEvent,
  Provider,
  Providers,
  Selection,
  Wakeup,
  Receipt,
  Repository,
  Revocation,
  Run,
  Thread,
  ThreadQuery,
} from "./model";

export type Scope = {
  identityId: string;
  workspaceId: string;
  actorId: string;
  signal: AbortSignal;
  onSessionEnd: (reason: "changed" | null) => void;
};

export class RequestError extends Error {
  constructor(readonly code: ErrorCode | "unconfirmed" | "limit" | "choice") {
    super(code);
  }
}

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const runtimes = ["fake", "codex", "opencode"];
const outcomes = ["succeeded", "failed", "canceled", "interrupted", "unknown"];
const runStates = [
  "queued",
  "starting",
  "running",
  "waiting_approval",
  "canceling",
  ...outcomes,
];
const priorities = ["none", "urgent", "high", "medium", "low"];
const issueStates = ["open", "in_progress", "in_review", "done", "canceled"];
const deliveries = ["none", "prompt", "queued", "steer", "delivered"];

function id(value: string) {
  return typeof value === "string" && uuid.test(value);
}

function pathId(value: string) {
  if (!id(value)) throw new RequestError("invalid_input");
  return value;
}

const optionalId = (value: string | null) => value === null || id(value);
const integer = (value: number) => Number.isSafeInteger(value) && value >= 0;
function usage(value: number | string) {
  if (typeof value === "number") return integer(value);
  if (typeof value !== "string" || !/^[1-9][0-9]{15,18}$/.test(value))
    return false;
  const count = BigInt(value);
  return (
    count > BigInt(Number.MAX_SAFE_INTEGER) && count <= 9223372036854775807n
  );
}
const time = (value: number | null) => value === null || integer(value);
const string = (value: string) => typeof value === "string";
const label = (value: string) =>
  string(value) && /\P{White_Space}/u.test(value);
const text = (value: string) => string(value) && value.length <= 32_768;

function page<T extends { id: string }>(
  value: Page<T>,
  check: (item: T) => boolean,
  before?: string,
  ascending = false,
) {
  const { items, next_before } = value;
  return (
    Array.isArray(items) &&
    items.length <= 50 &&
    items.every((item) => item.id !== before && check(item)) &&
    new Set(items.map((item) => item.id)).size === items.length &&
    (next_before === null ||
      (label(next_before) && next_before === items.at(ascending ? 0 : -1)?.id))
  );
}

function repository(r: Repository) {
  return id(r.id) && label(r.name) && id(r.daemon_id) && label(r.daemon_name);
}

function machineRepository(r: MachineRepository) {
  return (
    id(r.id) &&
    label(r.name) &&
    (r.default_branch === null || string(r.default_branch))
  );
}

function machine(m: Machine) {
  return (
    id(m.id) &&
    label(m.name) &&
    integer(m.paired_at) &&
    time(m.last_seen_at) &&
    time(m.revoked_at) &&
    ["online", "offline", "revoked"].includes(m.status) &&
    (m.revoked_at !== null) === (m.status === "revoked") &&
    Array.isArray(m.runtimes) &&
    m.runtimes.length <= 3 &&
    m.runtimes.every((r) => runtimes.includes(r)) &&
    new Set(m.runtimes).size === m.runtimes.length &&
    page(
      { items: m.repositories, next_before: m.repositories_next_before },
      machineRepository,
    )
  );
}

function actor(a: Actor, departmentId: string, owner: string) {
  if (!id(a.id) || !label(a.name)) return false;
  switch (a.kind) {
    case "human":
      return a.id === owner && a.department_id === null;
    case "system":
      return a.id !== owner && a.department_id === null;
    case "coordinator":
    case "worker":
      return a.id !== owner && a.department_id === departmentId;
    default:
      return false;
  }
}

function attributed(
  item: Run | Message | Activity | Issue,
  a: Actor,
  departmentId: string,
  owner: string,
) {
  return (
    id(item.id) &&
    integer(item.created_at) &&
    actor(a, departmentId, owner) &&
    item.initiated_by.kind === "human" &&
    actor(item.initiated_by, departmentId, owner)
  );
}

function selection(config: Selection | null) {
  return (
    config === null ||
    (!!config &&
      ["openai", "anthropic"].includes(config.provider) &&
      label(config.model))
  );
}
function wakeup(w: Wakeup | null | undefined, pending: boolean) {
  return (
    w == null ||
    (id(w.request_id) &&
      id(w.daemon_id) &&
      optionalId(w.run_id) &&
      (pending
        ? w.outcome === null && w.ended_at === null
        : w.ended_at !== null &&
          integer(w.ended_at) &&
          !!w.outcome &&
          [
            "fired",
            "expired",
            "revoked",
            "replaced",
            "canceled",
            "switched",
          ].includes(w.outcome)))
  );
}

function department(d: Department, owner: string) {
  return (
    id(d.id) &&
    selection(d.coordinator_config) &&
    label(d.name) &&
    d.coordinator.kind === "coordinator" &&
    actor(d.coordinator, d.id, owner) &&
    typeof d.name_overridden === "boolean" &&
    repository(d.repository) &&
    runtimes.includes(d.runtime) &&
    integer(d.run_limit) &&
    d.run_limit >= 1 &&
    d.run_limit <= 255 &&
    integer(d.active_runs)
  );
}

function attempt(
  run: Run,
  departmentId: string,
  owner: string,
  issue: boolean,
) {
  return (
    attributed(run, run.actor, departmentId, owner) &&
    run.actor.kind === (issue ? "worker" : "coordinator") &&
    optionalId(run.parent_run_id) &&
    optionalId(run.origin_message_id) &&
    runStates.includes(run.status) &&
    time(run.started_at) &&
    time(run.ended_at)
  );
}

function labels(values: string[] | undefined, limit: number) {
  return (
    values === undefined ||
    (Array.isArray(values) &&
      values.length <= limit &&
      values.every(label) &&
      new Set(values).size === values.length)
  );
}

function issue(i: Issue, owner: string) {
  return (
    id(i.department_id) &&
    label(i.department_name) &&
    integer(i.number) &&
    i.number > 0 &&
    label(i.title) &&
    issueStates.includes(i.status) &&
    (i.priority === undefined || priorities.includes(i.priority)) &&
    attributed(i, i.opened_by, i.department_id, owner) &&
    optionalId(i.run_id) &&
    optionalId(i.origin_message_id) &&
    (i.worker === null ||
      (i.worker.kind === "worker" &&
        actor(i.worker, i.department_id, owner))) &&
    (i.latest_run === null ||
      attempt(i.latest_run, i.department_id, owner, true)) &&
    integer(i.updated_at)
  );
}

function messageBody(m: Message | AgentCall) {
  if (!text(m.body) || !Array.isArray(m.mentions) || m.mentions.length > 64)
    return false;
  if (!m.mentions.length) return true;
  const body = Array.from(m.body);
  return m.mentions.every(
    ({ start, end, kind, actor_id, name }, index) =>
      integer(start) &&
      integer(end) &&
      start >= (m.mentions[index - 1]?.end ?? 0) &&
      start < end &&
      end <= body.length &&
      body[start] === "@" &&
      ["department", "coordinator", "worker"].includes(kind) &&
      id(actor_id) &&
      label(name),
  );
}

function callActor(a: CallActor, owner: string) {
  return (
    id(a.id) &&
    a.id !== owner &&
    label(a.name) &&
    (a.kind === "coordinator" || a.kind === "worker")
  );
}

function recipient(target: CallActor | null, state: CallState, owner: string) {
  if (target === null) return state === "missed";
  return (
    callActor(target, owner) &&
    ["pending", "delivered", "missed"].includes(state)
  );
}

function call(c: AgentCall, owner: string) {
  return (
    label(c.id) &&
    id(c.message_id) &&
    id(c.exchange_id) &&
    (c.sender.kind === "human"
      ? c.sender.id === owner && label(c.sender.name)
      : callActor(c.sender, owner)) &&
    recipient(c.target, c.state, owner) &&
    (c.target === null
      ? c.sender.kind === "coordinator"
      : c.target.kind !== c.sender.kind && c.target.id !== c.sender.id) &&
    id(c.issue.id) &&
    integer(c.issue.number) &&
    c.issue.number > 0 &&
    label(c.issue.title) &&
    integer(c.created_at) &&
    messageBody(c)
  );
}

function message(m: Message, departmentId: string, owner: string) {
  return (
    attributed(m, m.actor, departmentId, owner) &&
    optionalId(m.run_id) &&
    messageBody(m) &&
    ["comment", "result", "notice"].includes(m.kind) &&
    (m.stream === undefined || m.stream === "log" || m.stream === "comments") &&
    optionalId(m.linked_issue_id) &&
    optionalId(m.source_run_id) &&
    (m.source_status == null || runStates.includes(m.source_status)) &&
    (m.source_worker_name == null || text(m.source_worker_name)) &&
    [...deliveries, "included", "missed"].includes(m.delivery) &&
    optionalId(m.delivery_run_id) &&
    (m.addressed_to === undefined ||
      (Array.isArray(m.addressed_to) &&
        m.addressed_to.every(({ actor, state }) =>
          recipient(actor, state, owner),
        )))
  );
}

function thread(
  t: Thread,
  departmentId: string,
  issueId: string | null,
  owner: string,
  q: ThreadQuery,
) {
  return (
    page(
      t.messages,
      (m) =>
        message(m, departmentId, owner) && (!q.stream || m.stream === q.stream),
      q.messages_before,
      true,
    ) &&
    page(
      t.attempts,
      (r) => attempt(r, departmentId, owner, issueId !== null),
      q.attempts_before,
      true,
    ) &&
    page(
      t.activity,
      (a) =>
        attributed(a, a.actor, departmentId, owner) &&
        a.issue_id === issueId &&
        optionalId(a.run_id) &&
        label(a.action) &&
        (a.before === null || string(a.before)) &&
        (a.after === null || string(a.after)),
      q.activity_before,
      true,
    )
  );
}

function approval(a: Approval, owner: string) {
  if (
    !id(a.id) ||
    !id(a.run_id) ||
    !optionalId(a.issue_id) ||
    !id(a.department_id) ||
    !id(a.actor_id) ||
    !label(a.kind) ||
    !text(a.summary) ||
    !label(a.summary) ||
    !integer(a.created_at) ||
    !integer(a.expires_at) ||
    !time(a.withdrawn_at) ||
    (a.withdrawn_at !== null &&
      (a.decision === null || a.responded_at !== null)) ||
    !time(a.responded_at) ||
    !(
      a.allowed === null ||
      (typeof a.allowed === "boolean" && a.responded_at !== null)
    ) ||
    (a.allowed && a.decision !== "allow_once")
  )
    return false;
  if (a.decision === null)
    return (
      a.decided_by === null && a.decided_at === null && a.responded_at === null
    );
  return (
    a.decided_at !== null &&
    integer(a.decided_at) &&
    (["allow_once", "deny"].includes(a.decision)
      ? a.decided_by === owner
      : ["expired", "canceled"].includes(a.decision) && a.decided_by === null)
  );
}

function progress(e: ProgressEvent) {
  switch (e.type) {
    case "turn_started":
      return (
        typeof e.history_lost === "boolean" && typeof e.can_steer === "boolean"
      );
    case "text_delta":
      return text(e.text);
    case "tool_started":
      return label(e.name) && text(e.summary);
    case "tool_updated":
    case "tool_finished":
      return text(e.summary);
    case "request_pending":
      return (
        id(e.approval_id) &&
        label(e.kind) &&
        text(e.summary) &&
        label(e.summary) &&
        integer(e.expires_at)
      );
    case "request_withdrawn":
      return id(e.approval_id);
    case "usage":
      return usage(e.input_tokens) && usage(e.output_tokens);
    case "turn_finished":
      return outcomes.includes(e.outcome);
    case "runtime_disconnected":
      return typeof e.proven_stopped === "boolean";
    default:
      return false;
  }
}

function receipt(r: Receipt, action: HumanAction) {
  if (
    !id(r.department_id) ||
    !optionalId(r.issue_id) ||
    !optionalId(r.message_id) ||
    !optionalId(r.run_id) ||
    ("department_id" in action && r.department_id !== action.department_id) ||
    ("issue_id" in action && r.issue_id !== action.issue_id)
  )
    return false;
  if (action.action === "thread_comment") {
    return r.message_id !== null && r.delivery === "none" && r.run_id === null;
  }
  if (action.action === "chat" || action.action === "comment") {
    return (
      (action.action === "comment" || r.issue_id === null) &&
      r.message_id !== null &&
      r.delivery !== null &&
      deliveries.includes(r.delivery) &&
      (r.delivery === "none") === (r.run_id === null)
    );
  }
  if (r.delivery !== null || r.message_id !== null) return false;
  switch (action.action) {
    case "cancel_wakeup":
    case "create_department":
    case "save_department":
      return r.issue_id === null && r.run_id === null;
    case "create_issue":
    case "add_relation":
    case "remove_relation":
    case "set_priority":
    case "add_label":
    case "remove_label":
    case "update_issue":
    case "set_status":
    case "mark_done":
      return r.issue_id !== null && r.run_id === null;
    case "start_issue":
    case "start_fresh":
      return r.run_id !== null;
    case "stop_run":
      return r.run_id === action.target_run_id;
  }
}

function query(params: PageQuery | IssueQuery | ThreadQuery | ApprovalQuery) {
  const pairs = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined)
      pairs.set(
        key,
        key === "stream" && (value === "log" || value === "comments")
          ? value
          : pathId(value),
      );
  }
  return pairs.size ? "?" + pairs : "";
}

// Retry identity uses the exact payload. Supersession uses the field or
// membership it changes, including either direction of a symmetric link.
function editFields(input: HumanAction): string[] {
  switch (input.action) {
    case "update_issue":
      return (["title", "body"] as const)
        .filter((field) => input[field] !== undefined)
        .map((field) => input.issue_id + "/" + field);
    case "set_priority":
      return [input.issue_id + "/priority"];
    case "set_status":
    case "mark_done":
      return [input.issue_id + "/status"];
    case "add_relation":
    case "remove_relation":
      return [[input.issue_id, input.related_id].sort().join("/")];
    case "add_label":
    case "remove_label": {
      const name = Array.from(input.label.normalize("NFKC"), (c) =>
        c === "ı" ? c : c.toLowerCase().toUpperCase(),
      )
        .join("")
        .normalize("NFKC")
        .trim()
        .replace(/\s+/gu, " ");
      return [input.issue_id + "/label/" + name];
    }
    default:
      return [];
  }
}

// A stable field order lets an explicit retry survive a form remount.
// Include only documented fields and preserve the submitted text exactly.
function actionBody(input: HumanAction) {
  const { action } = input;
  const invalid = new RequestError("invalid_input");
  if ("department_id" in input) pathId(input.department_id);
  if ("issue_id" in input) pathId(input.issue_id);
  if ("body" in input && (input.body === undefined || !text(input.body)))
    throw invalid;
  switch (action) {
    case "cancel_wakeup":
      return JSON.stringify({
        action,
        department_id: input.department_id,
        request_id: pathId(input.request_id),
      });
    case "create_department":
    case "save_department": {
      function settings(value: DepartmentSettings) {
        const { name, coordinator_name, repository_id, runtime, run_limit } =
          value;
        if (
          !selection(value.coordinator) ||
          !text(name) ||
          !(coordinator_name === null || text(coordinator_name)) ||
          !id(repository_id) ||
          !runtimes.includes(runtime) ||
          !integer(run_limit) ||
          run_limit < 1 ||
          run_limit > 255
        )
          throw invalid;
        return {
          name,
          coordinator_name,
          coordinator: value.coordinator
            ? {
                provider: value.coordinator.provider,
                model: value.coordinator.model,
              }
            : null,
          repository_id,
          runtime,
          run_limit,
        };
      }
      return JSON.stringify({
        action,
        department_id:
          action === "save_department" ? input.department_id : undefined,
        expected_settings:
          action === "save_department"
            ? settings(input.expected_settings)
            : undefined,
        settings: settings(input.settings),
      });
    }
    case "chat":
      return JSON.stringify({
        action,
        department_id: input.department_id,
        body: input.body,
      });
    case "create_issue":
      if (!text(input.title) || !optionalId(input.origin_message_id ?? null))
        throw invalid;
      return JSON.stringify({
        action,
        department_id: input.department_id,
        title: input.title,
        body: input.body,
        origin_message_id: input.origin_message_id ?? null,
      });
    case "update_issue":
      if (
        (input.title === undefined && input.body === undefined) ||
        (input.title !== undefined && !text(input.title))
      )
        throw invalid;
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        title: input.title,
        body: input.body,
      });
    case "set_priority":
      if (!priorities.includes(input.priority)) throw invalid;
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        priority: input.priority,
      });
    case "add_label":
    case "remove_label":
      if (!label(input.label)) throw invalid;
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        label: input.label,
      });
    case "add_relation":
    case "remove_relation":
      if (input.issue_id === input.related_id) throw invalid;
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        related_id: pathId(input.related_id),
      });
    case "comment":
    case "thread_comment":
      if (
        input.stream !== undefined &&
        input.stream !== "comments" &&
        input.stream !== "log"
      )
        throw invalid;
      return JSON.stringify({
        stream: input.stream,
        action,
        issue_id: input.issue_id,
        body: input.body,
      });
    case "start_issue":
      return JSON.stringify({ action, issue_id: input.issue_id, fresh: false });
    case "start_fresh":
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        expected_worker_id: pathId(input.expected_worker_id),
      });
    case "mark_done":
      if (!optionalId(input.reviewed_run_id)) throw invalid;
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        reviewed_run_id: input.reviewed_run_id,
      });
    case "set_status":
      if (!issueStates.includes(input.status)) throw invalid;
      return JSON.stringify({
        action,
        issue_id: input.issue_id,
        status: input.status,
      });
    case "stop_run":
      return JSON.stringify({
        action,
        target_run_id: pathId(input.target_run_id),
      });
    default:
      throw invalid;
  }
}

const conflicts = [
  "actor_name_taken",
  "department_name_taken",
  "idempotency_conflict",
  "run_active",
  "run_unknown",
  "issue_limit_reached",
  "label_limit_reached",
  "relation_limit_reached",
];

export type Client = ReturnType<typeof createClient>;

// Construct only from the workspace and actor in the verified /api/session.
export function createClient({
  identityId,
  workspaceId,
  actorId,
  signal,
  onSessionEnd,
}: Scope) {
  const root = "/api/workspaces/" + pathId(workspaceId);
  pathId(identityId);
  pathId(actorId);
  const ended = new AbortController();
  const lifetime = AbortSignal.any([signal, ended.signal]);
  const retries = new Map<string, { key: string; fields: string[] }>();
  const choices = new Map<string, Decision>();
  lifetime.addEventListener(
    "abort",
    () => {
      retries.clear();
      choices.clear();
    },
    { once: true },
  );

  async function request<T>(
    url: string,
    valid: (data: T) => boolean,
    cancel?: AbortSignal,
    body?: string,
    key?: string,
    method = body ? "POST" : "GET",
  ): Promise<T> {
    const signal = AbortSignal.any([
      lifetime,
      ...(cancel ? [cancel] : []),
      AbortSignal.timeout(20_000),
    ]);
    try {
      signal.throwIfAborted();
      const response = await fetch(root + url, {
        method,
        credentials: "same-origin",
        mode: "same-origin",
        cache: "no-store",
        redirect: "error",
        signal,
        headers:
          method !== "GET"
            ? {
                "Content-Type": "application/json",
                "X-Pyratite-CSRF": "1",
                "X-Akaito-Expected-Identity": identityId,
                ...(key && { "Idempotency-Key": key }),
              }
            : undefined,
        body,
      });
      signal.throwIfAborted();
      const { status } = response;
      // These exact GETs have no resource, filter or cursor that could
      // independently be missing. A 404 means the workspace is unavailable.
      const lostWorkspace =
        status === 404 &&
        !body &&
        ["/departments", "/issues", "/machines", "/approvals"].includes(url);
      if (status === 401 || status === 412 || lostWorkspace) {
        ended.abort();
        onSessionEnd(status === 401 ? null : "changed");
        throw new RequestError("unauthorized");
      }
      if (status === 403) throw new RequestError("forbidden");
      if (status === 404) throw new RequestError("not_found");
      if ([400, 413, 415, 422].includes(status))
        throw new RequestError("invalid_input");
      if (status === 409) {
        const error = await response.json();
        signal.throwIfAborted();
        if (conflicts.includes(error?.code)) throw new RequestError(error.code);
      } else if (status === (url === "/pairing-codes" ? 201 : 200)) {
        const data: T = await response.json();
        signal.throwIfAborted();
        if (valid(data)) return data;
      }
    } catch (error) {
      if (error instanceof RequestError) throw error;
    }
    // Transport errors and malformed receipts cannot establish a write outcome.
    throw new RequestError(body ? "unconfirmed" : "internal");
  }

  return {
    providers(signal: AbortSignal) {
      return request<Providers>(
        "/providers",
        (d) =>
          typeof d.available === "boolean" &&
          typeof d.openai.configured === "boolean" &&
          typeof d.anthropic.configured === "boolean",
        signal,
      );
    },
    models(provider: Provider, signal: AbortSignal) {
      return request<{ models: string[] }>(
        "/providers/" + provider + "/models",
        (d) => Array.isArray(d.models) && d.models.every(label),
        signal,
      );
    },
    saveKey(provider: Provider, key: string | null, signal: AbortSignal) {
      return request<{ configured: boolean }>(
        "/providers/" + provider,
        (d) => d.configured === (key !== null),
        signal,
        key === null ? undefined : JSON.stringify({ key }),
        undefined,
        key === null ? "DELETE" : "PUT",
      );
    },
    departments(q: PageQuery = {}, signal?: AbortSignal) {
      return request<Page<Department>>(
        "/departments" + query(q),
        (data) => page(data, (d) => department(d, actorId), q.before),
        signal,
      );
    },
    issues(q: IssueQuery = {}, signal?: AbortSignal) {
      return request<Page<Issue>>(
        "/issues" + query(q),
        (data) =>
          page(
            data,
            (i) =>
              issue(i, actorId) &&
              (!q.department_id || q.department_id === i.department_id),
            q.before,
          ),
        signal,
      );
    },
    candidates(
      issueId: string,
      q: string,
      before?: string,
      signal?: AbortSignal,
    ) {
      const params = new URLSearchParams({ q });
      if (before !== undefined) params.set("before", pathId(before));
      return request<Page<Issue>>(
        "/issues/" + pathId(issueId) + "/candidates?" + params,
        (data) => page(data, (i) => issue(i, actorId), before),
        signal,
      );
    },
    machines(q: PageQuery = {}, signal?: AbortSignal) {
      return request<Page<Machine>>(
        "/machines" + query(q),
        (data) => page(data, machine, q.before),
        signal,
      );
    },
    repositories(machineId: string, q: PageQuery = {}, signal?: AbortSignal) {
      return request<Page<MachineRepository>>(
        "/machines/" + pathId(machineId) + "/repositories" + query(q),
        (data) => page(data, machineRepository, q.before),
        signal,
      );
    },
    approvals(q: ApprovalQuery = {}, signal?: AbortSignal) {
      return request<Page<Approval>>(
        "/approvals" + query(q),
        (data) =>
          page(
            data,
            (a) =>
              approval(a, actorId) &&
              (q.run_id ? a.run_id === q.run_id : a.decision === null),
            q.before,
          ),
        signal,
      );
    },
    calls(
      departmentId: string,
      { before }: PageQuery = {},
      signal?: AbortSignal,
    ) {
      // Call IDs are opaque delivery cursors, unlike the UUIDs in query().
      if (before !== undefined && !label(before))
        throw new RequestError("invalid_input");
      const params = before ? "?" + new URLSearchParams({ before }) : "";
      return request<Page<AgentCall>>(
        "/departments/" + pathId(departmentId) + "/calls" + params,
        (data) => page(data, (c) => call(c, actorId), before),
        signal,
      );
    },
    department(
      departmentId: string,
      q: ThreadQuery = {},
      signal?: AbortSignal,
    ) {
      return request<DepartmentDetail>(
        "/departments/" + pathId(departmentId) + query(q),
        (data) =>
          data.department.id === departmentId &&
          department(data.department, actorId) &&
          wakeup(data.pending_wakeup, true) &&
          wakeup(data.last_wakeup, false) &&
          thread(data.thread, departmentId, null, actorId, q),
        signal,
      );
    },
    issue(
      departmentId: string,
      issueId: string,
      q: ThreadQuery = {},
      signal?: AbortSignal,
    ) {
      pathId(departmentId);
      return request<IssueDetail>(
        "/issues/" + pathId(issueId) + query(q),
        (data) =>
          data.issue.id === issueId &&
          data.issue.department_id === departmentId &&
          issue(data.issue, actorId) &&
          text(data.body) &&
          labels(data.labels, 16) &&
          labels(data.known_labels, 256) &&
          (data.related === undefined ||
            page(
              { items: data.related, next_before: null },
              (i) => i.id !== issueId && issue(i, actorId),
            )) &&
          repository(data.repository) &&
          (data.branch === null || string(data.branch)) &&
          thread(data.thread, departmentId, issueId, actorId, q),
        signal,
      );
    },
    events(runId: string, after = 0, signal?: AbortSignal) {
      if (!integer(after)) throw new RequestError("invalid_input");
      return request<EventPage>(
        "/runs/" + pathId(runId) + "/events?after=" + after,
        (data) =>
          Array.isArray(data.items) &&
          data.items.length <= 50 &&
          integer(data.next_after) &&
          data.next_after === after + data.items.length &&
          data.items.every(
            (row, index) =>
              row.seq === after + index + 1 &&
              integer(row.created_at) &&
              progress(row.event),
          ),
        signal,
      );
    },
    isRetry(input: HumanAction) {
      return retries.size > 0 && retries.has(actionBody(input));
    },
    async submit(action: HumanAction, signal?: AbortSignal) {
      lifetime.throwIfAborted();
      signal?.throwIfAborted();
      const body = actionBody(action);
      if (retries.size >= 32 && !retries.has(body))
        throw new RequestError("limit");
      const retry = retries.get(body) ?? {
        key: crypto.randomUUID(),
        fields: editFields(action),
      };
      retries.delete(body);
      retries.set(body, retry);
      try {
        const result = await request<Receipt>(
          "/actions",
          (r) => receipt(r, action),
          signal,
          body,
          retry.key,
        );
        // A late receipt must never retire a newer attempt.
        if (retries.get(body) === retry) {
          for (const [older, previous] of retries) {
            if (older === body) break;
            if (previous.fields.some((field) => retry.fields.includes(field)))
              retries.delete(older);
          }
          retries.delete(body);
        }
        return result;
      } catch (error) {
        if (
          error instanceof RequestError &&
          error.code !== "unconfirmed" &&
          retries.get(body) === retry
        )
          retries.delete(body);
        throw error;
      }
    },
    async decide(a: Approval, decision: Decision, signal?: AbortSignal) {
      lifetime.throwIfAborted();
      signal?.throwIfAborted();
      if (!approval(a, actorId) || !["allow_once", "deny"].includes(decision))
        throw new RequestError("invalid_input");
      const previous = choices.get(a.id) ?? a.decision;
      if (previous && previous !== decision) throw new RequestError("choice");
      if (choices.size >= 32 && !choices.has(a.id))
        throw new RequestError("limit");
      choices.set(a.id, decision);
      try {
        const result = await request<Approval>(
          "/approvals/" + pathId(a.id) + "/decision",
          (r) =>
            approval(r, actorId) &&
            r.id === a.id &&
            r.decision === decision &&
            r.run_id === a.run_id &&
            r.actor_id === a.actor_id &&
            r.department_id === a.department_id &&
            r.issue_id === a.issue_id &&
            r.kind === a.kind &&
            r.summary === a.summary &&
            r.expires_at === a.expires_at,
          signal,
          JSON.stringify({ decision }),
        );
        choices.delete(a.id);
        return result;
      } catch (error) {
        if (error instanceof RequestError && error.code !== "unconfirmed")
          choices.delete(a.id);
        throw error;
      }
    },
    pair(signal?: AbortSignal) {
      return request<PairingCode>(
        "/pairing-codes",
        (r) =>
          string(r.code) &&
          /^[A-HJ-NP-Z2-9]{4}-[A-HJ-NP-Z2-9]{4}$/.test(r.code) &&
          integer(r.expires_at),
        signal,
        "{}",
      );
    },
    revoke(machineId: string, signal?: AbortSignal) {
      return request<Revocation>(
        "/machines/" + pathId(machineId) + "/revoke",
        (r) => r.id === machineId && integer(r.revoked_at),
        signal,
        "{}",
      );
    },
  };
}
