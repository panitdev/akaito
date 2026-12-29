import type {
  Account,
  Actor,
  AgentCall,
  Approval,
  CallActor,
  Department,
  DepartmentDetail,
  IssueDetail,
  IssueStatus,
  Machine,
  Message,
  Page,
  PairingCode,
  ProgressEvent,
  Run,
  RunEvent,
  RunStatus,
  Thread,
} from "../src/product/model";

export const now = Date.UTC(2026, 8, 11, 12);
const minutesAgo = (minutes: number) => now - minutes * 60_000;
const id = (n: number) =>
  "79938bf2-3280-4cdb-a342-bac3" + String(n).padStart(8, "0");

export const ids = {
  backend: id(0),
  web: id(1),
  infrastructure: id(2),
  reconnect: id(12),
};

function page<T>(...items: T[]): Page<T> {
  return { items, next_before: null };
}

function thread(...attempts: Run[]): Thread {
  return { messages: page(), attempts: page(...attempts), activity: page() };
}

// Each test owns a complete set of rows. The route handler pages them on read.
export function sample() {
  let serial = 100;
  const nextId = () => id(serial++);
  const account: Account = {
    identity_id: "01943c4b-fdeb-74e6-b315-703e5601a857",
    name: "Mina",
    workspaces: [
      {
        id: "2530ad24-122e-4712-a431-4b1601d2ef3e",
        name: "Studio",
        actor_id: "d26b47dd-1cae-4f79-a765-2e00bbe28fb4",
      },
    ],
  };
  const mina: Actor = {
    id: account.workspaces[0].actor_id,
    kind: "human",
    name: account.name,
    department_id: null,
  };
  const storefront = {
    id: nextId(),
    name: "storefront",
    default_branch: "main",
  };
  const orders = { id: nextId(), name: "orders-api", default_branch: "main" };
  const desktop: Machine = {
    id: nextId(),
    name: "desktop",
    status: "online",
    paired_at: minutesAgo(5000),
    last_seen_at: now,
    revoked_at: null,
    runtimes: ["codex", "opencode"],
    repositories: [orders, storefront],
    repositories_next_before: null,
  };
  const machines: Machine[] = [
    desktop,
    {
      id: nextId(),
      name: "home-server",
      status: "offline",
      paired_at: minutesAgo(6000),
      last_seen_at: minutesAgo(180),
      revoked_at: null,
      runtimes: [],
      repositories: [],
      repositories_next_before: null,
    },
  ];

  function department(
    departmentId: string,
    name: string,
    active_runs: number,
    coordinator = name,
  ): Department {
    const repo = departmentId === ids.web ? storefront : orders;
    return {
      id: departmentId,
      name,
      active_runs,
      coordinator: {
        id: nextId(),
        name: coordinator,
        department_id: departmentId,
        kind: "coordinator",
      },
      name_overridden: name !== coordinator,
      repository: {
        id: repo.id,
        name: repo.name,
        daemon_id: desktop.id,
        daemon_name: desktop.name,
      },
      runtime: "codex",
      run_limit: 2,
      coordinator_config: null,
    };
  }
  // Both admitted attempts count, including Juniper's pending approval.
  const backend = department(ids.backend, "Backend", 2);
  const web = department(ids.web, "Web", 1);
  const infrastructure = department(
    ids.infrastructure,
    "Infrastructure",
    0,
    "Atlas",
  );

  const events = new Map<string, RunEvent[]>();
  function progress(run: Run, ...steps: [ProgressEvent, ...ProgressEvent[]]) {
    const started: ProgressEvent = {
      type: "turn_started",
      history_lost: false,
      can_steer: true,
    };
    const start = run.started_at ?? run.created_at;
    const end = run.ended_at ?? now;
    events.set(
      run.id,
      [started, ...steps].map((event, index) => ({
        seq: index + 1,
        created_at: start + Math.floor(((end - start) * index) / steps.length),
        event,
      })),
    );
  }
  function attempt(
    actor: Actor,
    status: RunStatus,
    created_at: number,
    ended_at: number | null = null,
    parent?: Run,
  ): Run {
    const run: Run = {
      id: nextId(),
      actor,
      status,
      created_at,
      ended_at,
      started_at: status === "queued" ? null : created_at,
      initiated_by: mina,
      parent_run_id: parent?.id ?? null,
      origin_message_id: parent?.origin_message_id ?? null,
    };
    events.set(run.id, []);
    if (status === "succeeded")
      progress(run, { type: "turn_finished", outcome: status });
    return run;
  }
  function message(body: string, created_at: number, target: Run): Message {
    return {
      id: nextId(),
      body,
      created_at,
      actor: mina,
      initiated_by: mina,
      run_id: null,
      kind: "comment",
      stream: "log",
      delivery: "delivered",
      delivery_run_id: target.id,
      linked_issue_id: null,
      source_run_id: null,
      mentions: [],
    };
  }
  function result(run: Run, body: string): Message {
    return {
      ...message(body, run.ended_at!, run),
      actor: run.actor,
      run_id: run.id,
      kind: "result",
      delivery: "none",
      delivery_run_id: null,
    };
  }

  const first = attempt(
    backend.coordinator,
    "succeeded",
    minutesAgo(15),
    minutesAgo(13),
  );
  const followup = attempt(
    backend.coordinator,
    "succeeded",
    minutesAgo(2),
    minutesAgo(1),
  );
  const home = thread(first, followup);
  const prompt = message(
    "Runs get lost when my laptop sleeps. Also two people can claim the same issue. Can you sort both out?",
    first.created_at,
    first,
  );
  const another = message(
    "Good. Make sure lookups by issue stay fast too.",
    followup.created_at,
    followup,
  );
  first.origin_message_id = prompt.id;
  followup.origin_message_id = another.id;
  home.messages.items.push(
    prompt,
    result(
      first,
      "Those are separate problems, so I opened an issue for each and started them. The claim fix is small. The reconnect work needs tests with a real disconnect, so it will take longer.",
    ),
    another,
    result(
      followup,
      "Added. Backend works on two issues at once, so this one starts when either of the others finishes.",
    ),
  );
  const departments: DepartmentDetail[] = [
    { department: backend, thread: home },
    { department: web, thread: thread() },
    { department: infrastructure, thread: thread() },
  ];

  function issue(
    dept: Department,
    number: number,
    title: string,
    status: IssueStatus,
    age: number,
    work?: {
      name: string;
      state: RunStatus;
      statusChangedAgo?: number;
      parent?: Run;
    },
  ): IssueDetail {
    const created_at = minutesAgo(age);
    const updated_at = minutesAgo(work?.statusChangedAgo ?? age);
    const parent = work?.parent;
    const opened_by = parent?.actor ?? mina;
    const worker: Actor | null = work
      ? {
          id: nextId(),
          name: work.name,
          department_id: dept.id,
          kind: "worker",
        }
      : null;
    const run =
      worker && work
        ? attempt(
            worker,
            work.state,
            created_at,
            work.state === "succeeded" ? updated_at : null,
            parent,
          )
        : null;
    const detail: IssueDetail = {
      issue: {
        id: id(number),
        number,
        title,
        status,
        created_at,
        updated_at,
        opened_by,
        worker,
        latest_run: run,
        department_id: dept.id,
        department_name: dept.name,
        initiated_by: mina,
        origin_message_id: parent?.origin_message_id ?? null,
        run_id: parent?.id ?? null,
      },
      repository: dept.repository,
      body: "",
      branch: run?.started_at
        ? `akaito/${dept === web ? "web" : "be"}-${number}`
        : null,
      thread: thread(),
    };
    const opening = {
      issue_id: detail.issue.id,
      actor: opened_by,
      initiated_by: mina,
      run_id: detail.issue.run_id,
      created_at,
      before: null,
    };
    const activity = detail.thread.activity.items;
    activity.push({
      ...opening,
      id: nextId(),
      action: "issue_opened",
      after: title,
    });
    if (run) {
      detail.thread.attempts.items.push(run);
      activity.push(
        {
          ...opening,
          id: nextId(),
          action: "worker_assigned",
          after: run.actor.id,
        },
        { ...opening, id: nextId(), action: "run_queued", after: run.id },
        {
          ...opening,
          id: nextId(),
          action: "status_changed",
          before: "open",
          after: "in_progress",
        },
      );
      const workerActivity = { ...opening, actor: run.actor, run_id: run.id };
      if (run.started_at !== null) {
        activity.push({
          ...workerActivity,
          id: nextId(),
          action: "run_started",
          before: "starting",
          after: "running",
          created_at: run.started_at,
        });
      }
      if (status !== "in_progress") {
        activity.push({
          ...opening,
          id: nextId(),
          action: "status_changed",
          before: "in_progress",
          after: status,
          created_at: updated_at,
          actor: status === "in_review" ? run.actor : mina,
          run_id: status === "in_review" ? run.id : null,
        });
      }
      if (run.ended_at !== null) {
        activity.push({
          ...workerActivity,
          id: nextId(),
          action: "run_finished",
          before: "running",
          after: run.status,
          created_at: run.ended_at,
        });
      }
    }
    return detail;
  }

  const reconnect = issue(
    backend,
    12,
    "Resume runs after the daemon reconnects",
    "in_progress",
    14,
    { name: "Tansy", state: "running", parent: first },
  );
  reconnect.body =
    "When the connection drops mid-run, the server marks the run as failed even though the agent is still working. Replay the missed events after reconnecting, and don't start the run a second time.";
  const tansy = reconnect.issue.latest_run!;
  const comment = message(
    "Test it with the network cut, not only a clean shutdown.",
    minutesAgo(8),
    tansy,
  );
  reconnect.thread.messages.items.push(comment);
  reconnect.thread.activity.items.push({
    id: nextId(),
    issue_id: reconnect.issue.id,
    actor: comment.actor,
    run_id: comment.run_id,
    initiated_by: comment.initiated_by,
    action: "message_posted",
    before: null,
    after: comment.id,
    created_at: comment.created_at,
  });
  progress(
    tansy,
    {
      type: "tool_started",
      name: "Read",
      summary: "Reading the event journal",
    },
    {
      type: "tool_finished",
      summary: "Read the event journal and the reconnect code",
    },
    {
      type: "tool_started",
      name: "Edit",
      summary: "Adding a cursor exchange to the handshake",
    },
    {
      type: "tool_finished",
      summary:
        "Added a cursor exchange to the handshake\ndaemon/src/link.rs  +84 −12",
    },
    { type: "tool_started", name: "Edit", summary: "Writing a test" },
    {
      type: "tool_finished",
      summary: "Wrote a test that drops the socket mid-run",
    },
    { type: "tool_started", name: "Test", summary: "Running tests" },
    {
      type: "tool_updated",
      summary: "Running tests\ncargo test -p daemon reconnect",
    },
  );

  const claim = issue(
    backend,
    14,
    "Return 409 when an issue is already claimed",
    "in_progress",
    14,
    { name: "Juniper", state: "waiting_approval", parent: first },
  );
  const juniper = claim.issue.latest_run!;
  const approval: Approval = {
    id: nextId(),
    run_id: juniper.id,
    actor_id: juniper.actor.id,
    issue_id: claim.issue.id,
    department_id: backend.id,
    created_at: minutesAgo(2),
    expires_at: minutesAgo(-24),
    kind: "command",
    summary:
      "cargo install sqlx-cli --locked\n“I need this to check the migration.” It installs a program on desktop.",
    decision: null,
    decided_at: null,
    decided_by: null,
    withdrawn_at: null,
    responded_at: null,
    allowed: null,
  };
  progress(juniper, {
    type: "request_pending",
    approval_id: approval.id,
    kind: approval.kind,
    summary: approval.summary,
    expires_at: approval.expires_at,
  });
  events.get(juniper.id)![1].created_at = approval.created_at;

  const review = issue(
    backend,
    9,
    "Expire pairing codes after ten minutes",
    "in_review",
    90,
    { name: "Sorrel", state: "succeeded", statusChangedAgo: 60 },
  );
  const sorrel = review.issue.latest_run!;
  const report = result(
    sorrel,
    "Codes now expire after ten minutes and work once. Four files changed, and all tests pass.",
  );
  review.thread.messages.items.push(report);
  home.messages.items.push({
    ...report,
    id: nextId(),
    actor: {
      id: nextId(),
      name: "Akaito",
      kind: "system",
      department_id: null,
    },
    body: "",
    kind: "notice",
    run_id: null,
    linked_issue_id: review.issue.id,
    source_run_id: sorrel.id,
  });
  const done = issue(
    backend,
    7,
    "Store daemon credentials as hashes",
    "done",
    1600,
    { name: "Rowan", state: "succeeded", statusChangedAgo: 1440 },
  );
  done.thread.messages.items.push(
    result(done.issue.latest_run!, "Daemon credentials are stored as hashes."),
  );
  const position = issue(
    web,
    6,
    "Keep the reading position while messages arrive",
    "in_progress",
    20,
    { name: "Clover", state: "running" },
  );
  progress(position.issue.latest_run!, {
    type: "tool_started",
    name: "Edit",
    summary: "Editing 2 files",
  });

  const issues = [
    issue(backend, 15, "Index run events by issue", "in_progress", 1, {
      name: "Alder",
      state: "queued",
      parent: followup,
    }),
    claim,
    reconnect,
    position,
    review,
    issue(web, 4, "Show who opened each issue", "open", 180),
    done,
  ];
  const pairing: PairingCode = {
    code: "7KQ4-MX2P",
    expires_at: minutesAgo(-10),
  };
  const calls = new Map<string, AgentCall[]>();
  function exchange() {
    function send(
      detail: IssueDetail,
      ask: boolean,
      body: string,
      ago: number,
    ) {
      const sender = ask ? detail.issue.worker! : backend.coordinator;
      const { id, name } = ask ? backend.coordinator : detail.issue.worker!;
      const target: CallActor = {
        id,
        name,
        kind: ask ? "coordinator" : "worker",
      };
      const { issue, thread } = detail;
      const row: Message = {
        ...message(body, minutesAgo(ago), followup),
        actor: sender,
        run_id: ask ? issue.latest_run!.id : followup.id,
        delivery: "none",
        delivery_run_id: null,
        addressed_to: [{ actor: target, state: "delivered" }],
      };
      thread.messages.items.push(row);
      thread.activity.items.push({
        ...reconnect.thread.activity.items.at(-1)!,
        id: nextId(),
        actor: sender,
        issue_id: issue.id,
        run_id: row.run_id,
        action: "message_posted",
        after: row.id,
        created_at: row.created_at,
      });
      const call: AgentCall = {
        id: row.id + "." + target.id,
        exchange_id: followup.id,
        message_id: row.id,
        sender: {
          id: sender.id,
          name: sender.name,
          kind: ask ? "worker" : "coordinator",
        },
        target,
        issue: { id: issue.id, number: issue.number, title: issue.title },
        body,
        mentions: [],
        created_at: row.created_at,
        state: "delivered",
      };
      return call;
    }
    const question = send(
      reconnect,
      true,
      "Can we reuse the request number?",
      3,
    );
    const forward = send(claim, false, "Can you filter repeats?", 1.75);
    const answer = send(reconnect, false, "Yes, keep the same number.", 1.5);
    calls.set(backend.id, [answer, forward, question]);
    return { question, forward, answer };
  }
  return {
    calls,
    exchange,
    account,
    departments,
    issues,
    machines,
    events,
    approvals: [approval],
    pairing,
  };
}
