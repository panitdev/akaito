import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogTitle,
  DialogTrigger,
} from "@charlotte-ui/dialog";
import { Input } from "@charlotte-ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@charlotte-ui/select";
import { Ban, Monitor, SlidersHorizontal } from "lucide-react";
import { useEffect, useState, type FocusEvent, type FormEvent } from "react";
import { Loading, Problem } from "../feedback";
import { language, text } from "../text";
import { useAction, useDepartment, useWorkspace } from "./data";
import { relativeTime, runtimeLabel } from "./labels";
import type { Department, Machine, PairingCode } from "./model";
import { href, type Route } from "./routes";
import { Page } from "./shared";
import "./setup.css";
import { Coordinator, useProviders } from "./coordinator";
import type { Selection } from "./model";

const ko = language === "ko";
const t = (en: string, kr: string) => (ko ? kr : en);
const cancel = t("Cancel", "취소");
const machinesTitle = t("Machines", "머신");
const pairTitle = t("Pair a machine", "머신 연결");
const online = t("Online", "온라인");
const offline = t("Offline", "오프라인");
const newDepartment = t("New department", "새 부서");
const replacesCode = t(
  "Generating a code replaces any earlier code.",
  "새 코드를 생성하면 이전 코드는 만료됩니다.",
);

type SetupRoute = Extract<
  Route,
  { kind: "welcome" | "machines" | "settings" | "new" }
>;
type Menu = { onMenu: () => void };

export function Setup({ route, onMenu }: { route: SetupRoute } & Menu) {
  if (route.kind === "welcome")
    return (
      <Page title={t("Set up Akaito", "Akaito 설정")} onMenu={onMenu}>
        <Steps welcome />
      </Page>
    );
  if (route.kind === "machines") return <Machines onMenu={onMenu} />;
  const id = route.kind === "settings" ? route.departmentId : null;
  return <Settings key={id} departmentId={id} onMenu={onMenu} />;
}

// Machine names and repository labels need not be unique, even on one host.
function labels(items: { id: string; name: string }[]) {
  const visible = (name: string) =>
    name.normalize("NFKC").trim().replace(/\s+/g, " ");
  const names = new Set<string>();
  const duplicates = new Set<string>();
  for (const { name } of items) {
    const key = visible(name);
    if (names.has(key)) duplicates.add(key);
    names.add(key);
  }
  return ({ id, name }: { id: string; name: string }) =>
    duplicates.has(visible(name)) ? name + " · " + id : name;
}

// Wrapping Tab in a Charlotte dialog moves focus without scrolling.
// Keep pointer targets still between pressing and releasing the button.
function revealPairingControl(event: FocusEvent<HTMLElement>) {
  if (event.target.matches(":focus-visible"))
    event.target.scrollIntoView({ block: "center" });
}

function Steps({ welcome = false }: { welcome?: boolean }) {
  const { machines, workspace } = useWorkspace();
  const { pair, error, busy } = useAction();
  const [issued, setIssued] = useState<
    (PairingCode & { known: Set<string> }) | null
  >(null);
  const [expired, setExpired] = useState(false);
  const [added, setAdded] = useState<string | null>(null);

  // New registrations don't identify the code used. Discard the displayed
  // code on any new machine and report only its observed connection state.
  const joined = issued && machines.find((m) => !issued.known.has(m.id));
  if (joined) {
    setAdded(joined.id);
    setIssued(null);
  }

  useEffect(() => {
    if (!issued) return;
    function expire() {
      setIssued(null);
      setExpired(true);
    }
    const timer = window.setTimeout(
      expire,
      Math.min(600_000, Math.max(0, issued.expires_at - Date.now())),
    );
    const check = () => {
      if (Date.now() >= issued.expires_at) expire();
    };
    document.addEventListener("visibilitychange", check);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", check);
    };
  }, [issued]);

  async function generate() {
    const known = new Set(machines.map((m) => m.id));
    setExpired(false);
    setAdded(null);
    const result = await pair();
    if (!result) return;
    if (result.expires_at <= Date.now()) setExpired(true);
    else setIssued({ ...result, known });
  }

  const active = machines.filter((m) => m.status !== "revoked");
  const ready = active.find((m) => m.repositories.length && m.runtimes.length);
  const machine =
    active.find((m) => m.id === added) ??
    (welcome ? (ready ?? active[0]) : null);
  const generateButton = (
    <Button
      variant="outline"
      size="sm"
      autoFocus={!welcome && !expired && !machine}
      disabled={busy}
      onClick={generate}
    >
      {busy ? t("Generating…", "생성 중…") : t("Generate code", "코드 생성")}
    </Button>
  );
  const create = t("Create", "만들기");
  return (
    <div
      className="list setup-steps"
      onFocus={welcome ? undefined : revealPairingControl}
    >
      <section>
        <span className="step-number">1</span>
        <b>{t("Pair your machine", "내 머신 연결")}</b>
        {machine ? (
          <span className="mut sm" role="status">
            <bdi>{labels(machines)(machine)}</bdi> ·{" "}
            {machine.status === "online" ? online : offline}
          </span>
        ) : issued ? (
          <span className="mut sm">
            {t("Waiting for it to connect", "연결 대기 중")}
          </span>
        ) : (
          generateButton
        )}
        {machine && !welcome && (
          <>
            <p className="mut">{replacesCode}</p>
            <div className="row">{generateButton}</div>
          </>
        )}
        {!machine && (
          <p className="mut">
            {t(
              "Agents run there, with the logins you already use.",
              "에이전트는 이 머신에서 기존 로그인 정보를 사용해 실행됩니다.",
            )}{" "}
            {issued
              ? t(
                  "Run this in a private terminal, then enter the code.",
                  "비공개 터미널에서 실행한 다음 코드를 입력하세요.",
                )
              : replacesCode}
          </p>
        )}
        {error && <Problem>{error}</Problem>}
        {expired && (
          <p role="status">
            {t(
              "Code expired. Generate a new code.",
              "코드가 만료되었습니다. 새 코드를 생성하세요.",
            )}
          </p>
        )}
        {issued && (
          <>
            <pre dir="ltr">
              AKAITO_SERVER=
              <wbr />
              {"'" + location.origin.replaceAll("'", "'\\''") + "' "}
              <span>akaito pair --stdin</span>
            </pre>
            <p>
              {t("Pairing code", "연결 코드")}{" "}
              <code dir="ltr">{issued.code}</code>
            </p>
            <div className="row sm mut">
              <span className="grow" role="status">
                {t("Single use · Expires ", "일회용 · 만료 ")}
                <time className="num">
                  {new Date(issued.expires_at).toLocaleTimeString(language)}
                </time>
              </span>
              <Button variant="ghost" size="sm" onClick={() => setIssued(null)}>
                {t("Hide code", "코드 숨기기")}
              </Button>
            </div>
          </>
        )}
      </section>
      <section>
        <span className="step-number">2</span>
        <b>{t("Add a repository", "저장소 추가")}</b>
        {machine?.repositories.length ? (
          <span className="mut sm">{t("Registered", "등록됨")}</span>
        ) : null}
        <p className="mut">
          {t(
            "Run this at the root of a Git repository with a commit.",
            "커밋이 있는 Git 저장소의 루트에서 실행하세요.",
          )}
        </p>
        <pre>akaito repo add .</pre>
        <p className="mut">
          {t(
            "Then start the daemon in the background. To use Codex, run the second command instead.",
            "그런 다음 데몬을 백그라운드에서 시작하세요. Codex를 사용하려면 두 번째 명령을 실행하세요.",
          )}
        </p>
        <pre>akaito service install</pre>
        <pre>
          AKAITO_CODEX_BIN="$(command -v codex)" <wbr />
          <span>akaito service install</span>
        </pre>
        <p className="mut">
          {t(
            "Without systemd, such as on macOS, keep this open in a terminal.",
            "macOS처럼 systemd가 없으면 터미널에서 다음 명령을 계속 실행해 두세요.",
          )}
        </p>
        <pre>akaito run</pre>
      </section>
      {welcome && (
        <section className={ready ? undefined : "mut"}>
          <span className="step-number">3</span>
          <b>{t("Create a department", "부서 만들기")}</b>
          <Button
            variant="outline"
            size="sm"
            disabled={!ready}
            asChild={!!ready}
          >
            {ready ? (
              <a href={href(workspace.id, { kind: "new" })}>{create}</a>
            ) : (
              create
            )}
          </Button>
        </section>
      )}
    </div>
  );
}

function Machines({ onMenu }: Menu) {
  const { machines } = useWorkspace();
  const [open, setOpen] = useState(false);
  const label = labels(machines);
  return (
    <Page
      title={machinesTitle}
      onMenu={onMenu}
      actions={
        <Dialog open={open} onOpenChange={setOpen}>
          <DialogTrigger asChild>
            <Button>{pairTitle}</Button>
          </DialogTrigger>
          <DialogContent className="product" showCloseButton={false}>
            <DialogTitle>{pairTitle}</DialogTitle>
            <DialogDescription>
              {t(
                "The single-use code expires in ten minutes.",
                "한 번만 사용할 수 있는 코드는 10분 후 만료됩니다.",
              )}
            </DialogDescription>
            {open && <Steps />}
            <DialogFooter onFocus={revealPairingControl}>
              <DialogClose asChild>
                <Button variant="outline">{t("Close", "닫기")}</Button>
              </DialogClose>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      }
    >
      <div className="stack setup-machines">
        {!machines.length && (
          <p className="row mut">
            <Monitor size={18} aria-hidden />
            {t("No machines paired yet.", "연결된 머신이 없습니다.")}
          </p>
        )}
        {machines.map((machine) => (
          <MachineRow
            key={machine.id}
            machine={machine}
            label={label(machine)}
          />
        ))}
        <p className="mut sm">
          {ko ? (
            <>
              에이전트는 이 머신에서 사용자 계정으로 실행되며 사용자가 읽을 수
              있는 파일에 접근합니다. 머신에서 <code>akaito repo add .</code>{" "}
              명령으로 저장소를 추가하세요.
            </>
          ) : (
            <>
              Agents run as your user on these machines and can read what you
              can. Run <code>akaito repo add .</code> at the root of each
              repository.
            </>
          )}
        </p>
      </div>
    </Page>
  );
}

function MachineRow({ machine, label }: { machine: Machine; label: string }) {
  const action = useAction();
  const [revokedHere, setRevokedHere] = useState(false);
  const revoked = machine.status === "revoked" || revokedHere;
  const connected = machine.status === "online";
  const repoLabel = labels(machine.repositories);

  return (
    <section className="list">
      <div className="row setup-machine">
        {revoked ? (
          <Ban className="mut shrink-0" size={16} aria-hidden />
        ) : (
          <i
            className={connected ? "machine-dot" : "machine-dot off"}
            aria-hidden
          />
        )}
        <div className="grow">
          <b>
            <bdi>{label}</bdi>
          </b>
          <p className="mut sm" role="status">
            {revoked ? (
              t(
                "Revoked. Pair again with a new private data directory.",
                "연결이 해제되었습니다. 새 비공개 데이터 디렉터리로 다시 연결하세요.",
              )
            ) : connected ? (
              <>
                {online} ·{" "}
                {machine.runtimes.map((r) => runtimeLabel(r)).join(", ") ||
                  t("No agents available", "사용 가능한 에이전트 없음")}
              </>
            ) : (
              <>
                {offline}
                {machine.last_seen_at !== null && (
                  <>
                    {" "}
                    · {t("Last seen ", "마지막 연결 ")}
                    {relativeTime(machine.last_seen_at)}
                  </>
                )}
                {ko ? (
                  <>
                    {" "}
                    · 작업은 계속될 수 있습니다. 머신에서 데몬이 실행 중인지
                    확인하세요.
                  </>
                ) : (
                  <>
                    . Work may continue. Check that the daemon is running there.
                  </>
                )}
              </>
            )}
          </p>
        </div>
        {!revoked && (
          <Dialog onOpenChange={action.clearError}>
            <DialogTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
                aria-label={ko ? label + " 옵션" : "Options for " + label}
              >
                <SlidersHorizontal aria-hidden />
              </Button>
            </DialogTrigger>
            <DialogContent className="product" showCloseButton={false}>
              <DialogTitle>
                {ko ? (
                  <>
                    <bdi>{label}</bdi> 연결을 해제할까요?
                  </>
                ) : (
                  <>
                    Revoke <bdi>{label}</bdi>?
                  </>
                )}
              </DialogTitle>
              <DialogDescription>
                {t(
                  "This permanently removes the machine’s access. Work may still be running. Check the machine before starting it elsewhere.",
                  "이 머신의 접근 권한이 영구적으로 취소됩니다. 이미 시작된 작업은 계속될 수 있으니 머신에서 확인하세요.",
                )}
              </DialogDescription>
              {action.error && <Problem>{action.error}</Problem>}
              <DialogFooter>
                <DialogClose asChild>
                  <Button autoFocus variant="outline">
                    {cancel}
                  </Button>
                </DialogClose>
                <Button
                  disabled={action.busy}
                  onClick={async () => {
                    if (await action.revoke(machine.id)) setRevokedHere(true);
                  }}
                >
                  {t("Revoke access", "연결 해제")}
                </Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        )}
      </div>
      {machine.repositories.map((repo) => (
        <div className="row sm setup-repo" key={repo.id}>
          <bdi className="grow">{repoLabel(repo)}</bdi>
          {repo.default_branch && (
            <code className="mut">
              <bdi>{repo.default_branch}</bdi>
            </code>
          )}
        </div>
      ))}
    </section>
  );
}

function Settings({
  departmentId,
  onMenu,
}: { departmentId: string | null } & Menu) {
  const detail = useDepartment(departmentId);
  const keys = useProviders();
  const { workspace } = useWorkspace();
  const department = detail.data?.department;
  return (
    <Page
      back={
        departmentId
          ? href(workspace.id, { kind: "home", departmentId })
          : undefined
      }
      title={
        !departmentId ? (
          newDepartment
        ) : department ? (
          <>
            <bdi>{department.name}</bdi>
            {t(" settings", " 설정")}
          </>
        ) : (
          t("Department settings", "부서 설정")
        )
      }
      onMenu={onMenu}
    >
      {(detail.loading || keys.state === undefined) && (
        <Loading>{t("Loading settings…", "설정을 불러오는 중…")}</Loading>
      )}
      {detail.error && (
        <div className="stack justify-items-start">
          <Problem>{detail.error}</Problem>
          <Button variant="outline" onClick={detail.refresh}>
            {text.retry}
          </Button>
        </div>
      )}
      {keys.state !== undefined && (department || !departmentId) && (
        <DepartmentForm
          keys={keys}
          department={department}
          unavailable={!!detail.error}
        />
      )}
    </Page>
  );
}

function repoName(name: string, machine: string) {
  return ko ? name + " · " + machine : name + " on " + machine;
}

function trimmed(name: string) {
  return name.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
}

function invalidName(name: string) {
  return !name || Array.from(name).length > 120 || /[\p{Cc}\p{Cs}]/u.test(name);
}

function DepartmentForm({
  keys,
  department,
  unavailable,
}: {
  keys: ReturnType<typeof useProviders>;
  department?: Department;
  unavailable: boolean;
}) {
  const { workspace, machines, error, partial } = useWorkspace();
  const action = useAction();
  const active = machines.filter((m) => m.status !== "revoked");
  const machineLabel = labels(machines);
  const repositories = active.flatMap((machine) =>
    machine.repositories.map((repo) => ({
      id: repo.id,
      name: repoName(repo.name, machineLabel(machine)),
      machine,
    })),
  );
  const repoLabel = labels(repositories);
  const available = repositories.filter((r) => r.machine.runtimes.length);
  const first =
    available.find((r) => r.machine.status === "online") ?? available[0];
  const saved = department?.coordinator_config;
  const initial = {
    server: !!saved,
    selection: saved ?? ({ provider: "openai", model: "" } as Selection),
    name: department?.name ?? "",
    coordinator: department?.name_overridden ? department.coordinator.name : "",
    repository: department?.repository.id ?? first?.id ?? "",
    runtime: department?.runtime ?? first?.machine.runtimes[0] ?? "",
    limit: String(department?.run_limit ?? 2),
  };
  type Draft = typeof initial;
  // Freeze all settings on the first edit. Index and thread polls may
  // replace every object even when these settings haven't changed.
  const [draft, setDraft] = useState<{
    base: Draft;
    values: Draft;
    repoLabel: string;
  } | null>(null);
  const [invalid, setInvalid] = useState<string | null>(null);
  const values = draft?.values ?? initial;
  const selected = repositories.find((r) => r.id === values.repository);
  const runtime = selected?.machine.runtimes.find((r) => r === values.runtime);
  // A lost receipt may be followed by a poll showing our own saved values.
  function matchesCurrent(draft: Draft) {
    return (
      draft.server === initial.server &&
      (!draft.server ||
        (draft.selection.provider === initial.selection.provider &&
          trimmed(draft.selection.model) === initial.selection.model)) &&
      trimmed(draft.name) === initial.name &&
      trimmed(draft.coordinator) === initial.coordinator &&
      draft.repository === initial.repository &&
      draft.runtime === initial.runtime &&
      Number(draft.limit) === Number(initial.limit)
    );
  }
  const changed =
    department &&
    draft &&
    !matchesCurrent(draft.base) &&
    !matchesCurrent(values);
  const blocked = !!(
    keys.busy ||
    (values.server &&
      (!keys.state?.available ||
        !keys.state[values.selection.provider].configured)) ||
    action.busy ||
    unavailable ||
    error ||
    changed ||
    !runtime
  );
  const back = href(
    workspace.id,
    department
      ? { kind: "home", departmentId: department.id }
      : { kind: "open" },
  );

  function edit(fields: Partial<Draft>) {
    action.clearError();
    setInvalid(null);
    const next = { ...values, ...fields };
    const repo = repositories.find((r) => r.id === next.repository);
    setDraft({
      base: changed && draft ? draft.base : initial,
      values: next,
      repoLabel: repo ? repoLabel(repo) : (draft?.repoLabel ?? ""),
    });
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (blocked || !selected || !runtime) return;
    const name = trimmed(values.name);
    const coordinator = trimmed(values.coordinator);
    const limit = Number(values.limit);
    const model = trimmed(values.selection.model);
    const problem = invalidName(name)
      ? "department-name"
      : coordinator && invalidName(coordinator)
        ? "coordinator-name"
        : values.server &&
            (!model ||
              Array.from(model).length > 240 ||
              /[\p{Cc}\p{Cs}\u2028\u2029]/u.test(model))
          ? "model"
          : !Number.isInteger(limit) || limit < 1 || limit > 255
            ? "run-limit"
            : null;
    if (problem) {
      setInvalid(problem);
      event.currentTarget
        .querySelector<HTMLInputElement>("#" + problem)
        ?.focus();
      return;
    }
    const settings = {
      name,
      coordinator_name: coordinator || null,
      coordinator: values.server ? { ...values.selection, model } : null,
      repository_id: selected.id,
      runtime,
      run_limit: limit,
    };
    const base = draft?.base ?? initial;
    const receipt = await action.submit(
      department
        ? {
            action: "save_department",
            department_id: department.id,
            expected_settings: {
              name: base.name,
              coordinator_name: base.coordinator || null,
              coordinator: base.server ? base.selection : null,
              repository_id: base.repository,
              runtime: base.runtime,
              run_limit: Number(base.limit),
            },
            settings,
          }
        : { action: "create_department", settings },
    );
    if (receipt) {
      const home = href(workspace.id, {
        kind: "home",
        departmentId: receipt.department_id,
      });
      if (department) location.hash = home;
      else location.replace(home);
    }
  }

  let missing = null;
  if (!active.length)
    missing = t("Pair a machine first.", "먼저 머신을 연결하세요.");
  else if (!repositories.length)
    missing = t(
      "Add a repository on your machine and start the daemon.",
      "머신에서 저장소를 추가하고 데몬을 실행하세요.",
    );
  else if (!available.length)
    missing = t(
      "No agents available. Check that the daemon is running.",
      "사용 가능한 에이전트가 없습니다. 데몬이 실행 중인지 확인하세요.",
    );
  else if (!selected || !selected.machine.runtimes.length)
    missing = t(
      "Choose an available repository.",
      "사용 가능한 저장소를 선택하세요.",
    );
  else if (!runtime)
    missing = t(
      "Choose an available agent.",
      "사용 가능한 에이전트를 선택하세요.",
    );
  const old = department?.repository;
  const machine =
    selected?.machine.name ?? old?.daemon_name ?? t("machine", "머신");
  const unavailableRepo =
    old && old.id === values.repository
      ? repoName(old.name, old.daemon_name)
      : (draft?.repoLabel ?? "");
  const limitError = t(
    "Enter a whole number from 1 to 255.",
    "1부터 255까지의 정수를 입력하세요.",
  );
  return (
    <form
      className="setup-settings"
      method="post"
      noValidate
      onSubmit={submit}
      aria-busy={action.busy}
    >
      <div className="sect">
        <div className="field">
          <Input
            id="department-name"
            label={t("Department name", "부서 이름")}
            value={values.name}
            onChange={(name) => edit({ name })}
            disabled={action.busy}
            autoComplete="off"
          />
          {invalid === "department-name" && (
            <Problem>{text.invalidWorkspaceName}</Problem>
          )}
        </div>
        <div className="field">
          <label htmlFor="repository">{t("Repository", "저장소")}</label>
          <Select
            value={selected?.id ?? ""}
            disabled={action.busy || !available.length}
            onValueChange={(repository) => {
              const machine = repositories.find(
                (r) => r.id === repository,
              )?.machine;
              if (machine)
                edit({
                  repository,
                  runtime:
                    machine.runtimes.find((r) => r === values.runtime) ??
                    machine.runtimes[0] ??
                    "",
                });
            }}
          >
            <SelectTrigger id="repository">
              <SelectValue
                placeholder={
                  values.repository ? (
                    <bdi>
                      {unavailableRepo} {t("(unavailable)", "(사용 불가)")}
                    </bdi>
                  ) : (
                    t("Select a repository", "저장소 선택")
                  )
                }
              />
            </SelectTrigger>
            <SelectContent className="product">
              {repositories.map((repo) => (
                <SelectItem
                  value={repo.id}
                  key={repo.id}
                  disabled={!repo.machine.runtimes.length}
                >
                  <bdi>
                    {repoLabel(repo)}
                    {repo.machine.status === "offline" && " · " + offline}
                  </bdi>
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {selected?.machine.status === "offline" && (
            <span className="mut sm">
              {t(
                "Worker jobs queue until the machine reconnects.",
                "머신이 다시 연결될 때까지 작업자는 대기합니다.",
              )}
            </span>
          )}
        </div>
      </div>
      <div className="sect">
        <div>
          <h3>{t("Coordinator", "코디네이터")}</h3>
          <p className="sm mut">
            {t(
              "Answers in chat and assigns issues to workers.",
              "채팅에 답하고 이슈를 만들어 작업자에게 맡깁니다.",
            )}
          </p>
        </div>
        <div className="field">
          <Input
            id="coordinator-name"
            label={t("Coordinator name", "코디네이터 이름")}
            placeholder={trimmed(values.name)}
            value={values.coordinator}
            onChange={(coordinator) => edit({ coordinator })}
            disabled={action.busy}
            autoComplete="off"
          />
          <span className="mut sm">
            {t(
              "Leave empty to use the department's name.",
              "비워 두면 부서 이름을 사용합니다.",
            )}
          </span>
          {invalid === "coordinator-name" && (
            <Problem>{text.invalidWorkspaceName}</Problem>
          )}
        </div>

        <Coordinator
          machine={machine}
          server={values.server}
          selection={values.selection}
          keys={keys}
          saved={saved}
          choose={(server, selection) => edit({ server, selection })}
          disabled={action.busy}
          invalid={invalid === "model"}
        />
      </div>
      <div className="sect">
        <div>
          <h3>{t("Workers", "작업자")}</h3>
          <p className="sm mut">
            {ko
              ? machine + "에서 이슈를 처리합니다."
              : "Handle issues on " + machine + "."}
          </p>
        </div>
        <div className="settings-pair">
          <div className="field">
            <label htmlFor="agent">{t("Agent", "에이전트")}</label>
            <Select
              value={runtime ?? ""}
              disabled={action.busy || !selected?.machine.runtimes.length}
              onValueChange={(value) => {
                const next = selected?.machine.runtimes.find(
                  (r) => r === value,
                );
                if (next) edit({ runtime: next });
              }}
            >
              <SelectTrigger id="agent">
                <SelectValue
                  placeholder={
                    values.runtime && selected
                      ? runtimeLabel(values.runtime) +
                        t(" (unavailable)", " (사용 불가)")
                      : t("Select an agent", "에이전트 선택")
                  }
                />
              </SelectTrigger>
              <SelectContent className="product">
                {selected?.machine.runtimes.map((r) => (
                  <SelectItem key={r} value={r}>
                    {runtimeLabel(r)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            {missing && (
              <div className="stack justify-items-start">
                {values.repository ? (
                  <Problem>{missing}</Problem>
                ) : (
                  <p className="row mut sm">
                    <Monitor aria-hidden size={16} />
                    {missing}
                  </p>
                )}
                {(partial.machines || partial.repositories) && (
                  <span className="mut sm">
                    {t(
                      "Some repositories are outside this list.",
                      "일부 저장소만 표시됩니다.",
                    )}
                  </span>
                )}
                <Button asChild variant="outline" size="sm">
                  <a href={href(workspace.id, { kind: "machines" })}>
                    {machinesTitle}
                  </a>
                </Button>
              </div>
            )}
          </div>
          <div className="field">
            <Input
              id="run-limit"
              type="number"
              label={t("Issues running at once", "동시에 실행할 이슈 수")}
              value={values.limit}
              onChange={(limit) => edit({ limit })}
              disabled={action.busy}
            />
            {invalid === "run-limit" && <Problem>{limitError}</Problem>}
          </div>
        </div>
      </div>
      <div className="sect">
        {changed && (
          <div className="stack justify-items-start">
            <Problem>
              {t(
                "Settings changed elsewhere. Reloading discards your edits.",
                "다른 곳에서 설정이 변경되었습니다. 다시 불러오면 편집한 내용이 사라집니다.",
              )}
            </Problem>
            <Button
              type="button"
              variant="outline"
              disabled={action.busy}
              onClick={() => {
                setDraft(null);
                setInvalid(null);
                action.clearError();
              }}
            >
              {t("Reload settings", "설정 다시 불러오기")}
            </Button>
          </div>
        )}
        {action.error && <Problem>{action.error}</Problem>}
        <div className="row">
          <Button type="submit" disabled={blocked}>
            {department
              ? t("Save changes", "변경 사항 저장")
              : t("Create department", "부서 만들기")}
          </Button>
          <Button variant="outline" asChild>
            <a href={back}>{cancel}</a>
          </Button>
        </div>
        <p className="mut sm setup-access">
          {t(
            "Departments organize work. Agents on a machine share the daemon user’s access to files and logins.",
            "부서는 업무를 구분합니다. 에이전트는 같은 머신에서 데몬을 실행하는 사용자 계정의 파일과 로그인 정보를 공유합니다.",
          )}
        </p>
      </div>
    </form>
  );
}
