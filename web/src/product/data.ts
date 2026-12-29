import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTextDraft, type TextDraft } from "./text-drafts";
import { language } from "../text";
import { createClient, RequestError, type Client, type Scope } from "./client";
import type {
  Approval,
  Decision,
  Department,
  DepartmentDetail,
  HumanAction,
  Issue,
  IssueDetail,
  Machine,
  MessageStream,
  Page,
  Run,
  Thread,
  Workspace,
} from "./model";
import {
  collect,
  readCalls,
  readIndex,
  readProgress,
  readThread,
  threadLimit,
  type CallHistory,
  type Progress,
} from "./queries";

const errors = {
  forbidden: ["This action isn’t available.", "이 작업을 할 수 없습니다."],
  not_found: [
    "This item is no longer available.",
    "이 항목을 더 이상 사용할 수 없습니다.",
  ],
  department_name_taken: [
    "A department already uses that name.",
    "이미 사용 중인 부서 이름입니다.",
  ],
  actor_name_taken: [
    "An agent in this department already uses that name.",
    "이 부서에서 이미 사용 중인 에이전트 이름입니다.",
  ],
  idempotency_conflict: [
    "This request has changed. Check its current status.",
    "요청이 변경되었습니다. 현재 상태를 확인해 주세요.",
  ],
  invalid_input: [
    "Check the details and try again.",
    "입력 내용을 확인한 후 다시 시도해 주세요.",
  ],
  run_active: [
    "Stop the current run first.",
    "먼저 현재 실행을 중지해 주세요.",
  ],
  run_unknown: [
    "The previous run may still be active. Check the machine.",
    "이전 실행이 진행 중일 수 있습니다. 머신을 확인해 주세요.",
  ],
  relation_limit_reached: [
    "Each issue can have up to 50 related issues. Remove a link first.",
    "이슈당 관련 이슈를 50개까지 연결할 수 있어요. 먼저 연결을 하나 빼 주세요.",
  ],
  label_limit_reached: [
    "Remove a label first. Each issue can have 16 labels and each workspace can have 256.",
    "라벨을 먼저 빼 주세요. 이슈당 16개, 작업 공간당 256개까지 사용할 수 있어요.",
  ],
  issue_limit_reached: [
    "This run can’t open more issues.",
    "이 실행에서는 이슈를 더 만들 수 없습니다.",
  ],
  internal: [
    "Couldn’t load the latest data. Try again.",
    "최신 데이터를 불러올 수 없습니다. 다시 시도해 주세요.",
  ],
  unconfirmed: [
    "Couldn’t confirm the change. Check the current status before retrying.",
    "변경 결과를 확인할 수 없습니다. 현재 상태를 확인한 후 다시 시도해 주세요.",
  ],
  choice: [
    "Check the earlier decision before choosing again.",
    "다시 선택하기 전에 이전 결정을 확인해 주세요.",
  ],
  limit: [
    "Too many items to load at once.",
    "한 번에 불러올 수 있는 항목 수를 초과했습니다.",
  ],
};

function errorText(reason: unknown, writing = false) {
  const code =
    reason instanceof RequestError && reason.code !== "unauthorized"
      ? reason.code
      : writing
        ? "unconfirmed"
        : "internal";
  return errors[code][language === "ko" ? 1 : 0];
}

type Source = {
  client: Client;
  changes: EventTarget;
  edits: Map<
    string,
    { value: string; draft?: TextDraft; pending: Promise<boolean> }
  >;
};
type QueryState<T, Stream> = {
  key: string | null;
  data: T | null;
  error: string | null;
  loadingOlder: Stream | null;
};

// One in-flight read per mounted query. Fold repeated refreshes into one
// follow-up and never run a timer while that read or its page chain is busy.
function useQuery<T, Stream extends string = keyof Thread>(
  source: Source,
  paused: boolean,
  key: string | null,
  mode: "index" | "live" | "once",
  read: (previous: T | null, signal: AbortSignal, older?: Stream) => Promise<T>,
  delay: (data: T) => number | null,
  initialDelay = 0,
) {
  const initial: QueryState<T, Stream> = {
    key,
    data: null,
    error: null,
    loadingOlder: null,
  };
  const [state, setState] = useState(initial);
  const current = state.key === key ? state : initial;
  if (state.key !== key || (paused && state.loadingOlder))
    setState({ ...current, loadingOlder: null });
  const request = useRef<((stream?: Stream) => void) | null>(null);
  const snapshot = useEffectEvent(() => current);
  const load = useEffectEvent(read);
  const interval = useEffectEvent(delay);

  useLayoutEffect(() => {
    let previous = snapshot().data;
    if (!key || paused) return;
    const live = mode !== "once";
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number | undefined;
    let busy = false;
    let refresh = false;
    let scheduled = false;
    let older: Stream | undefined;

    function schedule(ms: number | null) {
      window.clearTimeout(timer);
      scheduled = ms !== null;
      if (ms !== null && !document.hidden && !signal.aborted)
        timer = window.setTimeout(() => void poll(), ms);
    }

    async function poll() {
      if (document.hidden || signal.aborted) return;
      if (busy) {
        refresh = true;
        return;
      }
      scheduled = false;
      busy = true;
      const stream = older;
      if (!stream) refresh = false;
      older = undefined;
      let next: number | null = null;
      try {
        const data = await load(previous, signal, stream);
        // A write may have invalidated this snapshot while it was loading.
        if (signal.aborted || (refresh && !stream)) return;
        previous = data;
        setState({ key, data, error: null, loadingOlder: older ?? null });
        next = interval(data);
      } catch (error) {
        if (signal.aborted || (refresh && !stream)) return;
        setState({
          key,
          data: previous,
          error: errorText(error),
          loadingOlder: older ?? null,
        });
        // A failed nested lookup must never stop the workspace ownership
        // check at the start of the next index poll.
        const missing =
          error instanceof RequestError &&
          ["not_found", "forbidden"].includes(error.code);
        if (mode === "index" || (live && (stream || !missing))) next = 4000;
      } finally {
        busy = false;
        schedule(refresh || older ? 0 : next);
      }
    }

    function invalidate() {
      if (busy) refresh = true;
      else schedule(0);
    }

    function resume() {
      if (!document.hidden && (live || scheduled)) invalidate();
    }

    request.current = (stream) => {
      if (stream) {
        if (older || !previous) return;
        older = stream;
        setState((state) => ({ ...state, loadingOlder: stream }));
      }
      invalidate();
    };
    schedule(initialDelay);
    document.addEventListener("visibilitychange", resume);
    if (live) {
      source.changes.addEventListener("change", invalidate);
      window.addEventListener("focus", invalidate);
    }
    return () => {
      request.current = null;
      controller.abort();
      window.clearTimeout(timer);
      source.changes.removeEventListener("change", invalidate);
      window.removeEventListener("focus", invalidate);
      document.removeEventListener("visibilitychange", resume);
    };
  }, [source, paused, key, mode, initialDelay]);

  const refresh = useCallback(() => request.current?.(), []);
  const older = useCallback((stream: Stream) => request.current?.(stream), []);
  return {
    data: current.data,
    loading: key !== null && !current.data && !current.error,
    error: current.error,
    loadingOlder: current.loadingOlder,
    refresh,
    older,
  };
}

type Index = Awaited<ReturnType<typeof readIndex>>;
type WorkspaceIndex = {
  partial: Index["partial"];
  warning: string | null;
  workspace: Workspace;
  departments: Department[];
  issues: Issue[];
  machines: Machine[];
  approvals: Approval[];
  loading: boolean;
  paused: boolean;
  error: string | null;
  refresh: () => void;
};
type Draft = { text: string; held?: boolean };
type WorkspaceState = {
  source: Source;
  index: WorkspaceIndex;
  drafts: Map<string, Draft>;
  setDrafts: React.Dispatch<React.SetStateAction<Map<string, Draft>>>;
  receipts: Map<string, Approval>;
  saveDecision: (receipt: Approval) => void;
};
const Context = createContext<WorkspaceState | null>(null);
type Props = Pick<Scope, "identityId" | "onSessionEnd"> & {
  workspace: Workspace;
  paused?: boolean;
  children: ReactNode;
};

export function WorkspaceProvider(props: Props) {
  const { identityId, workspace } = props;
  return createElement(BoundWorkspace, {
    ...props,
    key: [identityId, workspace.id, workspace.actor_id].join("/"),
  });
}

function BoundWorkspace({
  identityId,
  workspace,
  onSessionEnd,
  paused = false,
  children,
}: Props) {
  const [source, setSource] = useState<Source | null>(null);
  const end = useEffectEvent(onSessionEnd);
  useLayoutEffect(() => {
    const controller = new AbortController();
    const client = createClient({
      identityId,
      workspaceId: workspace.id,
      actorId: workspace.actor_id,
      signal: controller.signal,
      onSessionEnd(reason) {
        setSource(null);
        end(reason);
      },
    });
    // Strict Mode may immediately dispose of this scope on mount.
    queueMicrotask(() => {
      if (!controller.signal.aborted)
        setSource({ client, changes: new EventTarget(), edits: new Map() });
    });
    return () => controller.abort();
  }, [identityId, workspace.id, workspace.actor_id]);
  return (
    source &&
    createElement(WorkspaceData, { source, workspace, paused }, children)
  );
}

function WorkspaceData({
  source,
  workspace,
  paused,
  children,
}: {
  source: Source;
  workspace: Workspace;
  paused: boolean;
  children?: ReactNode;
}) {
  const { data, loading, error, refresh } = useQuery<Index>(
    source,
    paused,
    workspace.id,
    "index",
    (_, signal) => readIndex(source.client, signal),
    (data) => 1200 + (data.pages - 4) * 250,
  );
  const partial = data?.partial ?? {
    departments: false,
    issues: false,
    machines: false,
    approvals: false,
    repositories: false,
  };
  const warning = Object.values(partial).some(Boolean)
    ? language === "ko"
      ? "일부 목록은 최신 항목만 표시합니다. 실제 항목 수는 더 많을 수 있습니다."
      : "Some lists show only recent items. Their counts may be higher."
    : null;
  const index = {
    workspace,
    paused,
    loading,
    error,
    refresh,
    partial,
    warning,
    departments: data?.departments ?? [],
    issues: data?.issues ?? [],
    machines: data?.machines ?? [],
    approvals: data?.approvals ?? [],
  };
  // Only the verified workspace lifetime owns drafts and local decisions.
  const [drafts, setDrafts] = useState(() => new Map<string, Draft>());
  const [receipts, setReceipts] = useState(() => new Map<string, Approval>());
  function saveDecision(receipt: Approval) {
    setReceipts((old) => {
      const next = new Map(old).set(receipt.id, receipt);
      if (next.size > threadLimit) next.delete(next.keys().next().value!);
      return next;
    });
  }
  return createElement(
    Context,
    { value: { source, index, drafts, setDrafts, receipts, saveDecision } },
    children,
  );
}

function useScope() {
  const context = useContext(Context);
  if (!context) throw new Error("Missing WorkspaceProvider");
  return context;
}

export function useDraft(key: string) {
  const { drafts, setDrafts } = useScope();
  const current = drafts.get(key);
  const onDraft = useCallback(
    (text: string, held = false) => {
      setDrafts((old) => {
        const next = new Map(old);
        if (text) next.set(key, { text, held: held || old.get(key)?.held });
        else next.delete(key);
        return next;
      });
    },
    [key, setDrafts],
  );
  function moveTo(target: string) {
    setDrafts((old) => {
      const text = old.get(key)?.text;
      if (!text) return old;
      const next = new Map(old);
      const existing = old.get(target);
      next.set(target, {
        ...existing,
        text: existing ? existing.text + "\n" + text : text,
      });
      next.delete(key);
      return next;
    });
  }
  return { draft: current?.text ?? "", held: current?.held, onDraft, moveTo };
}
export function useDecisions() {
  return useScope().receipts;
}

export function useClient() {
  return useScope().source.client;
}
export function useWorkspace() {
  return useScope().index;
}

export function useDepartment(departmentId: string | null) {
  const { source, index } = useScope();
  return useQuery<DepartmentDetail>(
    source,
    index.paused,
    departmentId,
    "live",
    (previous, signal, older) =>
      readThread(
        (query) => source.client.department(departmentId!, query, signal),
        previous,
        older,
      ),
    () => 1200,
  );
}

export function useCalls(departmentId: string) {
  const { source, index } = useScope();
  return useQuery<CallHistory | null, "calls">(
    source,
    index.paused,
    departmentId,
    "live",
    (previous, signal, older) =>
      readCalls(
        (before) => source.client.calls(departmentId, { before }, signal),
        previous,
        !!older,
      ),
    (page) => (page ? 1200 : null),
  );
}

export function useIssueCandidates(issueId: string) {
  const { source, index } = useScope();
  const [search, setSearch] = useState({ issueId, query: "" });
  if (search.issueId !== issueId) setSearch({ issueId, query: "" });
  const query = search.issueId === issueId ? search.query : "";
  const term = query.trim();
  // A new key clears stale rows and aborts the previous request immediately.
  // Empty input can reuse the already paged, live workspace index.
  const result = useQuery<Page<Issue>>(
    source,
    index.paused,
    term ? issueId + "/" + term : null,
    "once",
    (_, signal) => source.client.candidates(issueId, term, undefined, signal),
    () => null,
    220,
  );
  return {
    query,
    onQuery: (query: string) => setSearch({ issueId, query }),
    items: term ? (result.data?.items ?? []) : index.issues,
    partial: term ? !!result.data?.next_before : index.partial.issues,
    loading: term ? result.loading : index.loading,
    problem: (term ? result.error : index.error) ?? undefined,
    onRetry: term ? result.refresh : index.refresh,
  };
}

export function useIssue(
  departmentId: string,
  issueId: string | null,
  poll = true,
  stream?: MessageStream,
) {
  const { source, index } = useScope();
  return useQuery<IssueDetail>(
    source,
    index.paused,
    issueId && [departmentId, issueId, stream].join("/"),
    poll ? "live" : "once",
    (previous, signal, older) =>
      readThread(
        (query) =>
          source.client.issue(
            departmentId,
            issueId!,
            { ...query, stream },
            signal,
          ),
        previous,
        older,
      ),
    () => (poll ? 1200 : null),
  );
}

// Read older decisions only on request. Each attempt has its own cursor.
// A new run does not replace approval history that was already visible.
export function useEarlierApprovals(
  attempts: Run[],
  current: Run | null,
  requests: Approval[],
) {
  const { source, index } = useScope();
  const [history, setHistory] = useState(() => new Map<string, Approval[]>());
  const [selected, select] = useState<string[]>([]);
  const older = useQuery<Array<readonly [string, Approval[]]>>(
    source,
    index.paused,
    selected.length ? selected.join("/") : null,
    "once",
    async (_, signal) =>
      Promise.all(
        selected.map(async (id) => {
          const page = await collect((before) =>
            source.client.approvals({ run_id: id, before }, signal),
          );
          if (page.partial) throw new RequestError("limit");
          return [id, page.items] as const;
        }),
      ),
    () => null,
  );
  const previous = attempts.filter(
    (r) => r.id !== current?.id && r.ended_at !== null,
  );
  const pending = previous.filter((r) => !history.has(r.id));
  const id = current?.id;
  if (older.data) {
    setHistory(new Map([...history, ...older.data]));
    select([]);
  } else if (
    id &&
    requests.length &&
    requests !== history.get(id) &&
    requests.every((a) => a.decision !== null)
  ) {
    setHistory(new Map(history).set(id, requests));
  }
  return {
    history,
    busy: older.loading,
    error: older.error,
    load: older.error
      ? older.refresh
      : pending.length
        ? () => select(pending.slice(-8).map((r) => r.id))
        : undefined,
  };
}

export function useRun(run: Run | null) {
  const { source, index } = useScope();
  const live =
    !!run &&
    ["queued", "starting", "running", "waiting_approval", "canceling"].includes(
      run.status,
    );
  const { data, loading, error, refresh } = useQuery<Progress>(
    source,
    index.paused,
    run?.id ?? null,
    live ? "live" : "once",
    (previous, signal) =>
      readProgress(
        source.client,
        signal,
        run!.id,
        run!.actor.id,
        run!.actor.department_id,
        previous,
      ),
    (data) => (data.more ? 150 : live ? 450 : null),
  );
  return {
    events: data?.events ?? [],
    approvals: data?.approvals ?? [],
    historyLost: data?.historyLost ?? false,
    canSteer: live && !data?.more ? (data?.canSteer ?? null) : null,
    truncated: data?.truncated ?? false,
    loading,
    error,
    refresh,
  };
}

// The verified client outlives the issue pane. A new blur replaces any
// waiting value but always waits for the request already on the wire.
export function useIssueText(issue_id: string, field: "title" | "body") {
  const { source } = useScope();
  const { key, draft, change } = useTextDraft(issue_id, field);
  function save(next: string) {
    const previous = source.edits.get(key);
    if (previous?.value === next && previous.draft === draft)
      return previous.pending;
    const pending: Promise<boolean> = Promise.resolve(previous?.pending).then(
      async (saved) => {
        if (source.edits.get(key)?.pending !== pending) return false;
        try {
          // Escape discards a waiting edit, never a request already sent.
          if (draft?.discard.signal.aborted) return false;
          if (saved && previous?.value === next) return true;
          // A poll may still show the value from before the last write.
          // Let the server compare this edit with the actual stored value.
          await source.client.submit({
            action: "update_issue",
            issue_id,
            [field]: next,
          });
          return true;
        } catch (error) {
          if (draft && source.edits.get(key)?.pending === pending)
            change({ ...draft, problem: errorText(error, true) }, draft);
          return false;
        } finally {
          if (source.edits.get(key)?.pending === pending)
            source.edits.delete(key);
          source.changes.dispatchEvent(new Event("change"));
        }
      },
    );
    source.edits.set(key, { value: next, draft, pending });
    return pending;
  }
  return { problem: draft?.problem, save };
}

// Call these functions only from an explicit owner action. An obsolete caller
// gets null, never a receipt that could clear another draft or navigate away.
export function useAction(scope?: string) {
  const {
    source,
    index: { paused },
    saveDecision,
  } = useScope();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const active = useRef<AbortController | null>(null);
  const submitting = useRef(false);
  const [previous, setPrevious] = useState(scope);
  if (previous !== scope) {
    setPrevious(scope);
    setBusy(false);
    setError(null);
  } else if (paused && busy) {
    setBusy(false);
    setError(errorText(null, true));
  }
  useLayoutEffect(() => {
    if (paused) return;
    submitting.current = false;
    const controller = new AbortController();
    active.current = controller;
    return () => {
      controller.abort();
      active.current = null;
    };
  }, [source, paused, scope]);

  async function write<T>(send: (signal: AbortSignal) => Promise<T>) {
    if (!active.current || submitting.current || paused) return null;
    const { signal } = active.current;
    submitting.current = true;
    setBusy(true);
    setError(null);
    try {
      const result = await send(signal);
      return signal.aborted ? null : result;
    } catch (reason) {
      if (!signal.aborted) setError(errorText(reason, true));
      return null;
    } finally {
      if (!signal.aborted) {
        submitting.current = false;
        setBusy(false);
        source.changes.dispatchEvent(new Event("change"));
      }
    }
  }
  return {
    busy: busy || paused,
    error,
    clearError: useCallback(() => setError(null), []),
    isRetry: source.client.isRetry,
    submit: (action: HumanAction) =>
      write((signal) => source.client.submit(action, signal)),
    decide: async (approval: Approval, decision: Decision) => {
      const saved = await write((signal) =>
        source.client.decide(approval, decision, signal),
      );
      if (saved) saveDecision(saved);
      return saved;
    },
    pair: () => write((signal) => source.client.pair(signal)),
    revoke: (machineId: string) =>
      write((signal) => source.client.revoke(machineId, signal)),
  };
}
