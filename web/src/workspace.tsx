import { Button } from "@charlotte-ui/button";
import { Input } from "@charlotte-ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@charlotte-ui/select";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { createPortal, flushSync } from "react-dom";
import { unavailableScreen, validId } from "./auth";
import { Loading, Problem, useDelayed } from "./feedback";
import type { Account, Workspace } from "./product/model";
import { href, parseHash } from "./product/routes";
import { IssueDrafts, type TextDrafts } from "./product/text-drafts";
import { text } from "./text";

const Product = lazy(() => import("./product/entry").catch(unavailableScreen));

function subscribeHash(notify: () => void) {
  window.addEventListener("hashchange", notify);
  return () => window.removeEventListener("hashchange", notify);
}

function present(value: unknown) {
  return typeof value === "string" && /\P{White_Space}/u.test(value);
}

function validWorkspace(data: Workspace) {
  return validId(data?.id) && present(data.name) && validId(data.actor_id);
}

type Props = {
  identityId: string;
  onSessionEnd: (reason: "changed" | null) => void;
  onSignOut: () => void;
};

export default function WorkspaceEntry({
  identityId,
  onSessionEnd,
  onSignOut,
}: Props) {
  // WorkspaceEntry is keyed by the signed-in identity and unmounts on sign-out.
  const [drafts, update] = useState<TextDrafts>(() => new Map());
  const hash = useSyncExternalStore(subscribeHash, () => location.hash);
  const target = parseHash(hash);
  const workspaceId = target?.workspaceId;
  const [boundId, setBoundId] = useState(workspaceId);
  const [account, setAccount] = useState<
    Account | "loading" | "failed" | "unconfirmed"
  >("loading");
  const [checking, setChecking] = useState(false);
  const [retryCheck, setRetryCheck] = useState(false);
  const [selected, setSelected] = useState("");
  const [draft, setDraft] = useState("");
  const [creating, setCreating] = useState(false);
  const saving = useDelayed(creating);
  const [invalid, setInvalid] = useState(false);
  const pending = useRef<AbortController | null>(null);
  // Keep the write outcome across focus checks until ownership is verified.
  const creation = useRef<Workspace | "unconfirmed" | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const selector = useRef<HTMLButtonElement>(null);
  const focusCreated = useRef(false);
  const name = draft.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");

  const refresh = useCallback(
    (newName?: string) => {
      // A focus check supersedes all earlier responses. Never replay a write.
      if (newName && pending.current) return;
      pending.current?.abort();
      const request = new AbortController();
      pending.current = request;
      const options = {
        cache: "no-store",
        redirect: "error",
        signal: AbortSignal.any([request.signal, AbortSignal.timeout(20_000)]),
      } as const;

      let transient = false;
      async function fetchWorkspaces() {
        if (newName) {
          creation.current = "unconfirmed";
          const response = await fetch("/api/workspaces", {
            ...options,
            method: "POST",
            headers: {
              "Content-Type": "application/json",
              "X-Pyratite-CSRF": "1",
              "X-Akaito-Expected-Identity": identityId,
            },
            body: JSON.stringify({ name: newName }),
          });
          options.signal.throwIfAborted();
          if (response.status === 401) return onSessionEnd(null);
          if (response.status === 412) return onSessionEnd("changed");
          if (response.status === 422) {
            creation.current = null;
            setInvalid(true);
          } else {
            if (response.status !== 201) throw new Error();
            const result: Workspace = await response.json();
            options.signal.throwIfAborted();
            if (!validWorkspace(result) || result.name !== newName)
              throw new Error();
            creation.current = result;
          }
        }

        // The mutation response has no owner. Select only a verified membership.
        // Only a transport failure can keep a previous membership suspended.
        // Malformed account data must dispose of the private workspace.
        transient = true;
        const response = await fetch("/api/session", options);
        options.signal.throwIfAborted();
        if (response.status === 401) return onSessionEnd(null);
        if (response.status !== 200) {
          transient =
            response.status >= 500 || [408, 429].includes(response.status);
          throw new Error();
        }
        const body = await response.text();
        options.signal.throwIfAborted();
        transient = false;
        const data: Account = JSON.parse(body);
        if (!validId(data?.identity_id)) throw new Error();
        if (data.identity_id !== identityId) return onSessionEnd("changed");
        if (
          !present(data.name) ||
          !Array.isArray(data.workspaces) ||
          !data.workspaces.every(validWorkspace) ||
          new Set(data.workspaces.map(({ id }) => id)).size !==
            data.workspaces.length
        )
          throw new Error();
        const created = creation.current;
        if (created === "unconfirmed") {
          setAccount("unconfirmed");
          return;
        }
        if (created) {
          const owned = data.workspaces.find(({ id }) => id === created.id);
          if (
            owned?.actor_id !== created.actor_id ||
            owned.name !== created.name
          ) {
            creation.current = "unconfirmed";
            setAccount("unconfirmed");
            return;
          }
          creation.current = null;
          focusCreated.current = true;
          setInvalid(false);
          setSelected(created.id);
          setDraft("");
        }
        if (
          workspaceId &&
          data.workspaces.some(({ id }) => id === workspaceId)
        ) {
          setSelected(workspaceId);
          setDraft("");
          setInvalid(false);
        }
        setRetryCheck(false);
        setAccount(data);
      }
      void fetchWorkspaces()
        .catch(() => {
          if (request.signal.aborted) return;
          if (transient && !creation.current) {
            setRetryCheck(true);
            setAccount((previous) =>
              typeof previous !== "string" &&
              previous.workspaces.some(({ id }) => id === workspaceId)
                ? previous
                : "failed",
            );
          } else setAccount(creation.current ? "unconfirmed" : "failed");
        })
        .finally(() => {
          if (request.signal.aborted) return;
          pending.current = null;
          setCreating(false);
          setChecking(false);
        });
    },
    [identityId, onSessionEnd, workspaceId],
  );

  useLayoutEffect(() => {
    refresh();
    const check = () => {
      // Hide private portals and cancel active requests before polling resumes.
      flushSync(() => setChecking(true));
      refresh();
    };
    const visible = () => {
      if (!document.hidden) check();
    };
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", visible);
    return () => {
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", visible);
      pending.current?.abort();
    };
  }, [refresh]);

  useEffect(() => {
    if (creating || checking || typeof account === "string") return;
    if (invalid) form.current?.querySelector("input")?.focus();
    if (focusCreated.current) {
      focusCreated.current = false;
      selector.current?.focus();
    }
  }, [account, invalid, creating, checking]);

  const loading = (
    <main className="auth">
      <Loading>{text.loadingWorkspaces}</Loading>
    </main>
  );
  // A changed workspace must not use the previous selection's membership.
  if (boundId !== workspaceId) {
    setBoundId(workspaceId);
    setAccount("loading");
    return loading;
  }
  if (account === "loading") return loading;
  const problem = (
    <main className="auth">
      <Problem>
        {account === "unconfirmed"
          ? text.createUnconfirmed
          : text.workspaceError}
      </Problem>
      <div className="actions">
        <Button
          autoFocus={typeof account !== "string"}
          onClick={() => {
            if (creation.current === "unconfirmed") creation.current = null;
            if (typeof account === "string") setAccount("loading");
            else setChecking(true);
            refresh();
          }}
        >
          {text.retry}
        </Button>
        <Button variant="ghost" onClick={onSignOut}>
          {text.signOut}
        </Button>
      </div>
    </main>
  );
  if (typeof account === "string") return problem;

  const { workspaces } = account;
  const workspace = workspaces.find(({ id }) => id === workspaceId);
  if (target && workspace) {
    const paused = checking || retryCheck;
    return (
      <Suspense fallback={loading}>
        <IssueDrafts
          value={{
            workspace: workspace.id + "/" + workspace.actor_id,
            drafts,
            update,
          }}
        >
          <Product
            account={account}
            workspace={workspace}
            route={target.route}
            paused={paused}
            onSessionEnd={onSessionEnd}
            onSignOut={onSignOut}
          />
        </IssueDrafts>
        {paused &&
          createPortal(
            <div className="workspace-check" aria-live="polite">
              {checking ? <Loading>{text.checking}</Loading> : problem}
            </div>,
            document.body,
          )}
      </Suspense>
    );
  }
  if (checking) return loading;
  const active = workspaces.find(({ id }) => id === selected) ?? workspaces[0];
  const counts = new Map<string, number>();
  for (const { name } of workspaces)
    counts.set(name, (counts.get(name) ?? 0) + 1);
  return (
    <main className="auth">
      <header className="flex w-full items-center gap-2">
        <span
          aria-hidden
          className="grid size-7 shrink-0 place-items-center rounded-full bg-foreground text-xs font-semibold text-background"
        >
          {Array.from(account.name)[0]}
        </span>
        <h1 className="min-w-0 grow">
          <bdi>{account.name}</bdi>
        </h1>
        <Button variant="ghost" onClick={onSignOut}>
          {text.signOut}
        </Button>
      </header>
      {active && (
        <div className="grid w-full min-w-0 gap-2">
          <label htmlFor="workspace" className="font-medium">
            {text.currentWorkspace}
          </label>
          <Select
            value={active.id}
            onValueChange={setSelected}
            disabled={creating}
          >
            <SelectTrigger ref={selector} id="workspace">
              <SelectValue />
            </SelectTrigger>
            <SelectContent className="w-(--radix-select-trigger-width)">
              {workspaces.map((workspace) => (
                <SelectItem key={workspace.id} value={workspace.id}>
                  <bdi>{workspace.name}</bdi>
                  {counts.get(workspace.name)! > 1 && (
                    <code>{workspace.id.slice(-8)}</code>
                  )}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <div className="actions mt-3">
            <Button asChild>
              <a
                href={creating ? undefined : href(active.id, { kind: "open" })}
                aria-disabled={creating || undefined}
              >
                {text.openWorkspace}
              </a>
            </Button>
          </div>
        </div>
      )}
      <form
        ref={form}
        method="post"
        aria-busy={creating}
        className={active ? "mt-1 border-t border-border pt-6" : ""}
        onSubmit={(event) => {
          event.preventDefault();
          if (!name || creating) return;
          if (Array.from(name).length > 120 || /[\p{Cc}\p{Cs}]/u.test(name)) {
            setInvalid(true);
            return;
          }
          setCreating(true);
          refresh(name);
        }}
      >
        <Input
          id="workspace-name"
          value={draft}
          label={active ? text.newWorkspaceName : text.workspaceName}
          onChange={(value) => {
            setDraft(value);
            setInvalid(false);
          }}
          autoComplete="off"
          disabled={creating}
        />
        {invalid && <Problem>{text.invalidWorkspaceName}</Problem>}
        <div className="actions">
          <Button
            type="submit"
            variant={active ? "outline" : "default"}
            disabled={!name || creating}
            loading={saving}
            loadingText={text.creatingWorkspace}
          >
            {text.createWorkspace}
          </Button>
        </div>
      </form>
    </main>
  );
}
