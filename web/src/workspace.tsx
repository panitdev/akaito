import { Button } from "@charlotte-ui/button";
import { Input } from "@charlotte-ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@charlotte-ui/select";
import { useCallback, useEffect, useRef, useState } from "react";
import { Loading, Problem } from "./feedback";
import { text } from "./text";

type Workspace = { id: string; name: string; actor_id: string };
type Account = { identity_id: string; name: string; workspaces: Workspace[] };

function present(value: unknown) {
  return typeof value === "string" && /\P{White_Space}/u.test(value);
}

function validWorkspace(data: Workspace) {
  return present(data?.id) && present(data.name) && present(data.actor_id);
}

type Props = {
  identityId: string;
  onSessionEnd: (reason: "changed" | null) => void;
  onSignOut: () => void;
};

export function WorkspaceEntry({ identityId, onSessionEnd, onSignOut }: Props) {
  const [account, setAccount] = useState<
    Account | "loading" | "failed" | "unconfirmed"
  >("loading");
  const [selected, setSelected] = useState("");
  const [draft, setDraft] = useState("");
  const [creating, setCreating] = useState(false);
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
        const response = await fetch("/api/session", options);
        options.signal.throwIfAborted();
        if (response.status === 401) return onSessionEnd(null);
        if (response.status !== 200) throw new Error();
        const data: Account = await response.json();
        options.signal.throwIfAborted();
        if (!present(data?.identity_id)) throw new Error();
        if (data.identity_id !== identityId) return onSessionEnd("changed");
        if (
          !present(data.name) ||
          !Array.isArray(data.workspaces) ||
          !data.workspaces.every(validWorkspace)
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
        setAccount(data);
      }
      void fetchWorkspaces()
        .catch(() => {
          if (!request.signal.aborted)
            setAccount(creation.current ? "unconfirmed" : "failed");
        })
        .finally(() => {
          if (request.signal.aborted) return;
          pending.current = null;
          setCreating(false);
        });
    },
    [identityId, onSessionEnd],
  );

  useEffect(() => {
    refresh();
    const check = () => {
      setAccount("loading");
      refresh();
    };
    window.addEventListener("focus", check);
    return () => {
      window.removeEventListener("focus", check);
      pending.current?.abort();
    };
  }, [refresh]);

  useEffect(() => {
    if (creating) return;
    if (invalid) form.current?.querySelector("input")?.focus();
    if (focusCreated.current) {
      focusCreated.current = false;
      selector.current?.focus();
    }
  }, [account, invalid, creating]);

  if (account === "loading") return <Loading>{text.loadingWorkspaces}</Loading>;
  if (typeof account === "string") {
    return (
      <>
        <Problem>
          {account === "unconfirmed"
            ? text.createUnconfirmed
            : text.workspaceError}
        </Problem>
        <div className="actions">
          <Button
            onClick={() => {
              if (creation.current === "unconfirmed") creation.current = null;
              setAccount("loading");
              refresh();
            }}
          >
            {text.retry}
          </Button>
          <Button variant="ghost" onClick={onSignOut}>
            {text.signOut}
          </Button>
        </div>
      </>
    );
  }

  const { workspaces } = account;
  const active = workspaces.find(({ id }) => id === selected) ?? workspaces[0];
  const counts = new Map<string, number>();
  for (const { name } of workspaces)
    counts.set(name, (counts.get(name) ?? 0) + 1);
  return (
    <>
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
        <div className="grid w-full min-w-0 gap-1.5">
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
            disabled={!name}
            loading={creating}
            loadingText={text.creatingWorkspace}
          >
            {text.createWorkspace}
          </Button>
        </div>
      </form>
    </>
  );
}
