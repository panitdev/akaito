// Owner-facing JSON. Nullable response fields are always present.
export type Workspace = { id: string; name: string; actor_id: string };
export type Account = {
  identity_id: string;
  name: string;
  workspaces: Workspace[];
};

export type Page<T> = { items: T[]; next_before: string | null };
export type PageQuery = { before?: string };
export type IssueQuery = PageQuery & { department_id?: string };
export type MessageStream = "comments" | "log";
export type ThreadQuery = {
  stream?: MessageStream;
  messages_before?: string;
  attempts_before?: string;
  activity_before?: string;
};
export type ApprovalQuery = PageQuery & { run_id?: string };
export type EventsQuery = { after?: number };

export type ActorKind = "human" | "coordinator" | "worker" | "system";
export type Actor = {
  id: string;
  kind: ActorKind;
  name: string;
  department_id: string | null;
};

export type Repository = {
  id: string;
  name: string;
  daemon_id: string;
  daemon_name: string;
};

export type Runtime = "fake" | "codex" | "opencode";
export type Provider = "openai" | "anthropic";
export type Providers = { available: boolean } & Record<
  Provider,
  { configured: boolean }
>;
export type Selection = { provider: Provider; model: string };
export type Wakeup = {
  request_id: string;
  daemon_id: string;
  ended_at: number | null;
  outcome:
    | "fired"
    | "expired"
    | "revoked"
    | "replaced"
    | "canceled"
    | "switched"
    | null;
  run_id: string | null;
};
export type Department = {
  coordinator_config: Selection | null;
  id: string;
  name: string;
  coordinator: Actor;
  name_overridden: boolean;
  repository: Repository;
  runtime: Runtime;
  run_limit: number;
  active_runs: number;
};
export type DepartmentDetail = {
  department: Department;
  pending_wakeup?: Wakeup | null;
  last_wakeup?: Wakeup | null;
  thread: Thread;
};

export type Priority = "none" | "urgent" | "high" | "medium" | "low";
export type IssueStatus =
  "open" | "in_progress" | "in_review" | "done" | "canceled";
export type Issue = {
  id: string;
  department_id: string;
  department_name: string;
  number: number;
  title: string;
  status: IssueStatus;
  priority?: Priority;
  opened_by: Actor;
  run_id: string | null;
  initiated_by: Actor;
  origin_message_id: string | null;
  worker: Actor | null;
  latest_run: Run | null;
  created_at: number;
  updated_at: number;
};
export type IssueDetail = {
  labels?: string[];
  known_labels?: string[];
  related?: Issue[];
  issue: Issue;
  body: string;
  repository: Repository;
  branch: string | null;
  thread: Thread;
};

export type Thread = {
  messages: Page<Message>;
  attempts: Page<Run>;
  activity: Page<Activity>;
};

export type Outcome =
  "succeeded" | "failed" | "canceled" | "interrupted" | "unknown";
export type RunStatus =
  | "queued"
  | "starting"
  | "running"
  | "waiting_approval"
  | "canceling"
  | Outcome;
export type Run = {
  id: string;
  actor: Actor;
  initiated_by: Actor;
  parent_run_id: string | null;
  origin_message_id: string | null;
  status: RunStatus;
  created_at: number;
  started_at: number | null;
  ended_at: number | null;
};

export type MessageKind = "comment" | "result" | "notice";
export type Delivery = "none" | "prompt" | "queued" | "steer" | "delivered";
export type CallActor = {
  id: string;
  name: string;
  kind: "coordinator" | "worker";
};
export type CallState = "pending" | "delivered" | "missed";
export type AgentCall = {
  id: string;
  message_id: string;
  exchange_id: string;
  sender: CallActor | { id: string; name: string; kind: "human" };
  target: CallActor | null;
  issue: Pick<Issue, "id" | "number" | "title">;
  body: string;
  mentions: Mention[];
  state: CallState;
  created_at: number;
};
export type Message = {
  id: string;
  actor: Actor;
  run_id: string | null;
  initiated_by: Actor;
  kind: MessageKind;
  stream?: MessageStream;
  body: string;
  linked_issue_id: string | null;
  source_run_id: string | null;
  source_status?: RunStatus | null;
  source_worker_name?: string | null;
  delivery: Delivery | "missed" | "included";
  delivery_run_id: string | null;
  addressed_to?: { actor: CallActor | null; state: CallState }[];
  mentions: Mention[];
  created_at: number;
};

export type MentionKind = "department" | "coordinator" | "worker";
export type Mention = {
  start: number;
  end: number;
  kind: MentionKind;
  actor_id: string;
  name: string;
};

export type Activity = {
  id: string;
  issue_id: string | null;
  actor: Actor;
  run_id: string | null;
  initiated_by: Actor;
  action: string;
  before: string | null;
  after: string | null;
  created_at: number;
};

export type DepartmentSettings = {
  name: string;
  coordinator_name: string | null;
  coordinator: Selection | null;
  repository_id: string;
  runtime: Runtime;
  run_limit: number;
};

export type HumanAction =
  | { action: "cancel_wakeup"; department_id: string; request_id: string }
  | { action: "create_department"; settings: DepartmentSettings }
  | {
      action: "save_department";
      expected_settings: DepartmentSettings;
      department_id: string;
      settings: DepartmentSettings;
    }
  | { action: "chat"; department_id: string; body: string }
  | {
      action: "create_issue";
      department_id: string;
      title: string;
      body: string;
      origin_message_id?: string | null;
    }
  | {
      action: "comment" | "thread_comment";
      issue_id: string;
      body: string;
      stream?: MessageStream;
    }
  | {
      action: "add_relation" | "remove_relation";
      issue_id: string;
      related_id: string;
    }
  | { action: "set_priority"; issue_id: string; priority: Priority }
  | { action: "add_label" | "remove_label"; issue_id: string; label: string }
  | { action: "update_issue"; issue_id: string; title?: string; body?: string }
  | { action: "start_issue"; issue_id: string }
  | { action: "start_fresh"; issue_id: string; expected_worker_id: string }
  | { action: "mark_done"; issue_id: string; reviewed_run_id: string | null }
  | { action: "set_status"; issue_id: string; status: IssueStatus }
  | { action: "stop_run"; target_run_id: string };

export type Receipt = {
  department_id: string;
  issue_id: string | null;
  message_id: string | null;
  run_id: string | null;
  delivery: Delivery | null;
};

export type ErrorCode =
  | "unauthorized"
  | "forbidden"
  | "not_found"
  | "invalid_input"
  | "department_name_taken"
  | "actor_name_taken"
  | "idempotency_conflict"
  | "run_active"
  | "run_unknown"
  | "issue_limit_reached"
  | "label_limit_reached"
  | "relation_limit_reached"
  | "internal";
export type ErrorBody = { code: ErrorCode };

export type PairingCode = { code: string; expires_at: number };
export type Revocation = { id: string; revoked_at: number };
export type MachineStatus = "online" | "offline" | "revoked";
export type Machine = {
  id: string;
  name: string;
  paired_at: number;
  last_seen_at: number | null;
  revoked_at: number | null;
  status: MachineStatus;
  runtimes: Runtime[];
  repositories: MachineRepository[];
  repositories_next_before: string | null;
};
export type MachineRepository = {
  id: string;
  name: string;
  default_branch: string | null;
};

export type Decision = "allow_once" | "deny";
export type DecisionInput = { decision: Decision };
export type RecordedDecision = Decision | "expired" | "canceled";
export type Approval = {
  id: string;
  run_id: string;
  issue_id: string | null;
  department_id: string;
  actor_id: string;
  kind: string;
  summary: string;
  created_at: number;
  expires_at: number;
  decision: RecordedDecision | null;
  decided_by: string | null;
  decided_at: number | null;
  withdrawn_at: number | null;
  responded_at: number | null;
  allowed: boolean | null;
};

export type EventPage = { items: RunEvent[]; next_after: number };
export type RunEvent = {
  seq: number;
  created_at: number;
  event: ProgressEvent;
};
export type ProgressEvent =
  | { type: "turn_started"; history_lost: boolean; can_steer: boolean }
  | { type: "text_delta"; text: string }
  | { type: "tool_started"; name: string; summary: string }
  | { type: "tool_updated"; summary: string }
  | { type: "tool_finished"; summary: string }
  | {
      type: "request_pending";
      approval_id: string;
      kind: string;
      summary: string;
      expires_at: number;
    }
  | { type: "request_withdrawn"; approval_id: string }
  | {
      type: "usage";
      input_tokens: number | string;
      output_tokens: number | string;
    }
  | { type: "turn_finished"; outcome: Outcome }
  | { type: "runtime_disconnected"; proven_stopped: boolean };
