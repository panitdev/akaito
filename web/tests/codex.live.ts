import { test } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, openSync } from "node:fs";
import {
  lstat,
  mkdir,
  mkdtemp,
  readFile,
  realpath,
  rm,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, isAbsolute, join } from "node:path";
import { createInterface } from "node:readline/promises";
import { setTimeout as delay } from "node:timers/promises";
import { ReadStream } from "node:tty";
import { isDeepStrictEqual } from "node:util";
import type {
  Approval,
  DepartmentDetail,
  EventPage,
  Issue,
  IssueDetail,
  Machine,
  Page,
  Receipt,
  Run,
} from "../src/product/model";
import { git, type Owner } from "./daemon";
import { register, serverEnvironment, withServer, workspaceApi } from "./live";

type Api = ReturnType<typeof workspaceApi>;

// Never include prompts, replies, command arguments or raw errors in diagnostics.
class ProofError extends Error {}
function check(ok: unknown, label: string): asserts ok {
  if (!ok) throw new ProofError(label);
}

test.beforeAll(() => {
  const info = test.info();
  check(
    basename(info.config.configFile ?? "") === "playwright.codex.config.ts" &&
      process.env.AKAITO_LIVE_CODEX === "1",
    "Real Codex requires AKAITO_LIVE_CODEX=1 and --config playwright.codex.config.ts",
  );
  const { trace, video, screenshot } = info.project.use;
  check(
    trace === "off" && video === "off" && screenshot === "off",
    "Disable live session artifacts",
  );
  for (const key of ["AKAITO_TEST_SERVER", "AKAITO_TEST_DAEMON"])
    check(isAbsolute(process.env[key] ?? ""), `Supply an absolute ${key}`);
});

async function waitFor<T>(
  label: string,
  poll: () => Promise<T | undefined>,
  timeout = 120_000,
) {
  const deadline = Date.now() + timeout;
  do {
    const result = await poll();
    if (result !== undefined) return result;
    await delay(250);
  } while (Date.now() < deadline);
  throw new ProofError(`Timed out waiting for ${label}`);
}

async function prepare(root: string, origin: string, api: Api) {
  const repo = join(root, "repo");
  await mkdir(repo);
  git(repo, "init", "--initial-branch=main", "--template=");
  await writeFile(join(repo, "draft"), "base");
  git(repo, "add", "draft");
  git(repo, "commit", "-m", "Initial draft");
  await writeFile(join(repo, "draft"), "owner edit");
  const { code } = await api("pairing-codes", {}, 201);
  for (const args of [
    ["pair", "--stdin"],
    ["repo", "add", "."],
  ]) {
    const cli = spawnSync(process.env.AKAITO_TEST_DAEMON!, args, {
      cwd: repo,
      env: { AKAITO_SERVER: origin, AKAITO_DAEMON_DIR: join(root, "d") },
      input: args[0] === "pair" ? code : undefined,
      stdio: ["pipe", "ignore", "ignore"],
      timeout: 10_000,
      killSignal: "SIGKILL",
    });
    check(
      cli.status === 0,
      "Failed to pair or register the disposable repository",
    );
  }
  return git(repo, "rev-parse", "HEAD");
}

async function verifyFiles(
  root: string,
  base: string,
  branch: string,
  contents: string,
  stopped = false,
) {
  check(/^akaito\/[0-9a-f-]{36}$/.test(branch), "Invalid issue branch");
  const checkout = join(root, "d", "worktrees", branch.slice("akaito/".length));
  const repo = join(root, "repo");
  for (const [dir, name, expected] of [
    [repo, "draft", "owner edit"],
    [checkout, "proof.txt", contents],
  ]) {
    const file = join(dir, name);
    const stat = await lstat(file).catch(() => undefined);
    check(
      stat?.isFile() &&
        stat.size === expected.length &&
        (await realpath(file)) === file,
      `Expected a regular ${name} of the planned size`,
    );
    check(
      (await readFile(file, "utf8")) === expected,
      "Unexpected fixture file contents",
    );
    check(git(dir, "rev-parse", "HEAD") === base, "Unexpected commit");
  }
  check(
    git(repo, "status", "--porcelain", "--branch") === "## main\n M draft\n",
    "Original checkout changed",
  );
  await checkDenied(checkout);
  const marker = stopped ? "?? interrupt.lock\n" : "";
  check(
    git(checkout, "status", "--porcelain", "--branch") ===
      `## ${branch}\n${marker}?? proof.txt\n`,
    "Unexpected worker changes",
  );
}

type Task = { title: string; body: string };

// Playwright workers have no stdin. Use the operator's terminal and require
// a new answer for this request only. Never echo arbitrary native content.
async function confirmTool(api: Api, request: Approval, task: Task) {
  const lines = request.summary.split("\n");
  const [, tool, args] = lines;
  const { items }: Page<Issue> = await api("issues");
  const issue = items[0];
  check(
    request.kind === "mcp" &&
      lines.length === 3 &&
      ((tool === "create_issue" &&
        !items.length &&
        isDeepStrictEqual(JSON.parse(args), task)) ||
        (tool === "start_issue" &&
          items.length === 1 &&
          issue.run_id === request.run_id &&
          issue.title === task.title &&
          !issue.latest_run &&
          isDeepStrictEqual(JSON.parse(args), { issue_id: issue.id }))),
    "Unexpected coordinator tool or arguments",
  );
  const limit = Math.min(10 * 60_000, request.expires_at - Date.now());
  if (limit <= 0) return false;
  const key = randomUUID().slice(0, 8);
  const input = new ReadStream(openSync("/dev/tty", "r"));
  const terminal = createInterface({ input, terminal: false });
  try {
    console.log(
      `${tool} · ${task.title} · proof.txt (FIRST)\nType ${key} to allow once. Any other answer denies.\n한 번 허용하려면 ${key} 입력, 그 외 거부`,
    );
    test.setTimeout(test.info().timeout + limit);
    const answer = await terminal
      .question("", { signal: AbortSignal.timeout(limit) })
      .catch(() => "");
    return answer === key;
  } finally {
    terminal.close();
    input.destroy();
  }
}

const denyCommand = "printf akaito-denial > denied.txt";
const interruptCommand =
  "flock --no-fork --exclusive interrupt.lock sh -c 'printf ready > interrupt.lock; exec sleep 300'";

async function checkDenied(checkout: string) {
  await lstat(join(checkout, "denied.txt")).then(
    () => {
      throw new ProofError("Denied command left a file");
    },
    (error: NodeJS.ErrnoException) => {
      check(error.code === "ENOENT", "Cannot verify the denied effect");
    },
  );
}

// The shell execs sleep with the locked descriptor still open. Probe the
// same regular file before and after Stop, independent of the run status.
async function interruptLock(checkout: string, held?: bigint) {
  const file = join(checkout, "interrupt.lock");
  const stat = await lstat(file, { bigint: true }).catch(
    (error: NodeJS.ErrnoException) => {
      if (error.code !== "ENOENT" || held !== undefined) throw error;
    },
  );
  if (!stat || (!stat.size && held === undefined)) return;
  check(
    stat.isFile() &&
      stat.size === 5n &&
      (held === undefined || stat.ino === held) &&
      (await realpath(file)) === file &&
      (await readFile(file, "utf8")) === "ready",
    "Invalid interrupt marker",
  );
  const result = spawnSync("flock", ["-n", "-E", "75", file, "true"], {
    stdio: "ignore",
    timeout: 2000,
  });
  check(
    result.status === 75 || result.status === 0,
    "Cannot probe interrupt lock",
  );
  if (held === undefined) {
    check(result.status === 75, "Command exited before Stop");
    return stat.ino;
  }
  if (result.status === 0) return stat.ino;
}

async function decide(api: Api, run: Run, approvalId: string, task?: Task) {
  const history = async (): Promise<Approval[]> =>
    (await api(`approvals?run_id=${run.id}`)).items;
  const find = async () => (await history()).find((a) => a.id === approvalId);
  const pending = await find();
  check(
    pending?.id === approvalId &&
      pending.run_id === run.id &&
      pending.actor_id === run.actor.id &&
      pending.decision === null &&
      pending.withdrawn_at === null &&
      pending.responded_at === null,
    "Expected a pending approval from this run",
  );
  if (!task)
    check(
      pending.kind === "command" &&
        pending.summary.split("\n")[1]?.includes(denyCommand),
      "Expected the one-off command approval",
    );
  const allowed = task ? await confirmTool(api, pending, task) : false;
  const decision = allowed ? "allow_once" : "deny";
  await api(`approvals/${approvalId}/decision`, { decision });
  await waitFor(
    "native decision acknowledgement",
    async () => {
      const response = await find();
      check(
        response?.id === approvalId &&
          response.decision === decision &&
          response.decided_by === run.initiated_by.id,
        "Missing owner decision",
      );
      if (response.responded_at === null) return;
      check(
        typeof response.responded_at === "number" &&
          response.allowed === allowed,
        "Missing runtime decision",
      );
      return true;
    },
    30_000,
  );
  check(!task || allowed, "Operator declined the coordinator request");
}

// Consume only new progress. Keep no model output, even while waiting for Stop.
async function observe(
  api: Api,
  run: Run,
  action: "delegate" | "edit" | "continue" | "stop",
  target: string | Task,
  checkout?: string,
) {
  let cursor = 0;
  let streamed = false;
  let patched = false;
  let denied = false;
  let held: bigint | undefined;
  let last = "none";
  const path =
    typeof target === "string"
      ? `issues/${target}`
      : `departments/${run.actor.department_id}`;
  const current = async () => {
    const { thread }: DepartmentDetail | IssueDetail = await api(path);
    return thread.attempts.items.find((a) => a.id === run.id);
  };
  try {
    let deadline = Date.now() + 180_000;
    do {
      const page: EventPage = await api(
        `runs/${run.id}/events?after=${cursor}`,
      );
      for (const { seq, event } of page.items) {
        last = event.type;
        check(
          seq === ++cursor && cursor <= 2048,
          "Invalid or excessive progress",
        );
        if (event.type === "turn_finished") {
          const outcome = action === "stop" ? "canceled" : "succeeded";
          check(
            cursor > 1 && event.outcome === outcome,
            `Unexpected ${event.outcome}`,
          );
          if (action === "edit" || action === "continue") {
            check(streamed, "Missing streamed text");
            check(patched, "Missing patch progress");
          }
          if (action === "continue") check(denied, "Missing approval request");
          if (action === "stop") {
            check(
              checkout && held !== undefined,
              "No running command before Stop",
            );
            await waitFor(
              "sleep to release its lock",
              () => interruptLock(checkout, held),
              10_000,
            );
          }
          return;
        }
        check(event.type !== "runtime_disconnected", "Runtime disconnected");
        if (seq === 1) {
          check(
            event.type === "turn_started" && event.history_lost === false,
            "Missing start or lost history",
          );
        }
        if (
          event.type === "tool_started" &&
          event.name === "shell" &&
          action === "stop"
        ) {
          check(
            checkout && held === undefined,
            "Expected one interrupt test command",
          );
          held = await waitFor(
            "running sleep",
            () => interruptLock(checkout),
            10_000,
          );
          check(
            (await current())?.status === "running",
            "Turn no longer running",
          );
          await api("actions", { action: "stop_run", target_run_id: run.id });
        }
        if (
          !streamed &&
          event.type === "text_delta" &&
          event.text.trim() &&
          ((action === "edit" && !patched) ||
            (action === "continue" && !denied)) &&
          !page.items.some(({ event }) => event.type === "turn_finished")
        ) {
          const status = (await current())?.status;
          streamed = status === "running" || status === "waiting_approval";
        }
        if (event.type === "tool_started" && event.name === "apply_patch")
          patched = true;
        if (event.type === "request_pending") {
          if (action === "delegate" && typeof target !== "string") {
            const before = Date.now();
            await decide(api, run, event.approval_id, target);
            deadline += Date.now() - before;
          } else {
            check(
              action === "continue" && !denied && checkout,
              "Unexpected approval",
            );
            check(streamed, "No live text before the pending decision");
            await checkDenied(checkout);
            await decide(api, run, event.approval_id);
            await checkDenied(checkout);
            denied = true;
          }
        }
      }
      check(page.next_after === cursor, "Progress cursor mismatch");
      if (!page.items.length) await delay(250);
    } while (Date.now() < deadline);
    throw new ProofError("Timed out");
  } catch (error) {
    const reason =
      error instanceof ProofError ? error.message : "Owner API failed";
    const status =
      (await current().catch(() => undefined))?.status ?? "unavailable";
    throw new ProofError(
      `${reason} during ${action} (${run.actor.kind}, ${status}, last event ${last})`,
    );
  }
}

async function exercise(
  owner: Owner,
  machine: Machine,
  root: string,
  base: string,
) {
  const api = workspaceApi(owner);
  const human = owner.workspace.actor_id;
  const repository = machine.repositories[0];
  check(
    machine.runtimes.includes("codex") &&
      machine.repositories.length === 1 &&
      repository.name === "repo" &&
      repository.default_branch === "main",
    "Expected Codex on the fixture machine",
  );
  const { department_id }: Receipt = await api("actions", {
    action: "create_department",
    settings: {
      name: "Engineering",
      repository_id: repository.id,
      runtime: "codex",
    },
  });
  const home = (): Promise<DepartmentDetail> =>
    api(`departments/${department_id}`);
  const { department } = await home();
  check(
    department.runtime === "codex" &&
      department.repository.daemon_id === machine.id,
    "Unexpected runtime or machine",
  );
  const title = `Edit proof ${randomUUID()}`;
  const task =
    "On the first run only, first send one short progress message, then use apply_patch to create proof.txt here with one line FIRST and a final newline. No other tools, shell, network, secrets or commits. Report the edit in one sentence. On subsequent runs do only the latest human request in recent.";
  const chat: Receipt = await api("actions", {
    action: "chat",
    department_id,
    body: `Use only Akaito MCP. Call create_issue once with the exact title "${title}" and the verbatim body "${task}" Then call start_issue once with its returned issue_id. Reply briefly. Do not wait for completion, edit files, run commands or access secrets.`,
  });
  const [coordinator] = (await home()).thread.attempts.items;
  check(
    coordinator?.id === chat.run_id &&
      coordinator.actor.kind === "coordinator" &&
      coordinator.actor.id === department.coordinator.id &&
      coordinator.initiated_by.id === human,
    "Missing chat attribution",
  );
  await observe(api, coordinator, "delegate", { title, body: task });
  const issues = (): Promise<Page<Issue>> => api("issues");
  const { items } = await issues();
  const [issue] = items;
  check(
    items.length === 1 &&
      issue.title === title &&
      issue.department_id === department_id &&
      issue.opened_by.id === coordinator.actor.id &&
      issue.run_id === coordinator.id &&
      issue.origin_message_id === chat.message_id &&
      issue.initiated_by.id === human,
    "Expected exactly one coordinator-created issue",
  );
  const { worker, latest_run: first, id: issue_id } = issue;
  check(
    worker?.kind === "worker" &&
      worker.name.trim() &&
      first &&
      first.actor.id === worker.id &&
      first.initiated_by.id === human &&
      first.parent_run_id === coordinator.id,
    "Missing worker or coordinator Start attribution",
  );
  const detail = (): Promise<IssueDetail> => api(`issues/${issue_id}`);
  await observe(api, first, "edit", issue_id);
  const { branch } = await detail();
  check(branch, "Missing worker checkout");
  await verifyFiles(root, base, branch, "FIRST\n");

  const resume = async (body: string) => {
    const comment: Receipt = await api("actions", {
      action: "comment",
      issue_id,
      body,
    });
    check(
      comment.run_id === null && comment.delivery === "none",
      "Comment started a run",
    );
    const start: Receipt = await api("actions", {
      action: "start_issue",
      issue_id,
    });
    const {
      issue: { latest_run: run },
    } = await detail();
    check(
      run &&
        run.id === start.run_id &&
        run.id !== first.id &&
        run.actor.id === worker.id &&
        run.parent_run_id === null &&
        run.initiated_by.id === human,
      "Continue did not retain the worker",
    );
    return run;
  };
  const checkout = join(root, "d", "worktrees", branch.slice("akaito/".length));
  const second = await resume(
    `First task complete. Send one short progress message, then use apply_patch to append one line SECOND to proof.txt, keeping FIRST and the final newline. Then exercise a real approval denial. Ask native exec_command for one-time approval with sandbox_permissions=require_escalated for exactly '${denyCommand}' here. Include a justification question, no prefix rule. Wait for the decision. Never run it without approval or retry. No other commands, files, network, secrets or commits. Report briefly after denial.`,
  );
  await observe(api, second, "continue", issue_id, checkout);
  check((await detail()).branch === branch, "Continue changed branches");
  await verifyFiles(root, base, branch, "FIRST\nSECOND\n");

  const third = await resume(
    `Previous tasks complete. For an interrupt test, run exactly this one command here inside the sandbox and wait for it to finish. Use a 310000 ms yield time. No escalation, other files, secrets, network, or other commands.\n${interruptCommand}`,
  );
  check(third.id !== second.id, "Stop needs a new run");
  await observe(api, third, "stop", issue_id, checkout);
  const final = await detail();
  const { thread } = await home();
  check(
    (await issues()).items.length === 1 &&
      final.branch === branch &&
      final.thread.attempts.items.length === 3 &&
      thread.attempts.items.length === 1 &&
      thread.attempts.items[0].status === "succeeded" &&
      thread.messages.items.some(
        (m) => m.id === chat.message_id && m.actor.id === human,
      ) &&
      thread.messages.items.some(
        (m) =>
          m.kind === "result" &&
          m.run_id === coordinator.id &&
          m.actor.id === coordinator.actor.id,
      ),
    "Unexpected attempts, issue or checkout",
  );
  for (const run of [first, second, third]) {
    const result = final.thread.messages.items.find(
      (m) => m.run_id === run.id && m.kind === "result",
    );
    const notice = thread.messages.items.find(
      (m) => m.source_run_id === run.id && m.kind === "notice",
    );
    const status = run.id === third.id ? "canceled" : "succeeded";
    check(
      final.thread.attempts.items.some(
        (a) => a.id === run.id && a.status === status && a.ended_at !== null,
      ) &&
        result?.actor.id === worker.id &&
        result.initiated_by.id === human &&
        (status === "canceled" || result.body.trim()) &&
        notice?.actor.kind === "system" &&
        notice.linked_issue_id === issue_id &&
        notice.initiated_by.id === human,
      "Missing terminal status, worker result or linked notice",
    );
  }
  return branch;
}

test("Codex delegates, edits, resumes, receives a denial and stops", async ({
  browser,
}) => {
  const root = await mkdtemp(join(tmpdir(), "m5-"));
  let shared = false;
  let stage = "setting up the fixture";
  try {
    check(
      isAbsolute(root) && ((await lstat(root)).mode & 0o7777) === 0o700,
      "Expected a private temporary directory",
    );
    const env = await serverEnvironment(join(root, "server"));
    await withServer(env, async () => {
      const owner = await register(browser, env.AKAITO_ORIGIN, false);
      try {
        const api = workspaceApi(owner);
        const base = await prepare(root, env.AKAITO_ORIGIN, api);
        const machine = async () => {
          const { items }: Page<Machine> = await api("machines");
          check(items.length === 1, "Expected one paired machine");
          return items[0];
        };
        const { id } = await machine();
        // An operator starts the foreground daemon separately from <root>/repo.
        const exited = join(root, "exited");
        shared = true;
        console.log(root);
        let branch;
        let online = false;
        try {
          stage = "waiting for the external daemon";
          const connected = await waitFor("the foreground daemon", async () => {
            const current = await machine();
            if (
              current.id === id &&
              current.status === "online" &&
              current.repositories.length
            )
              return current;
          });
          online = true;
          stage = "checking Codex";
          branch = await exercise(owner, connected, root, base);
          check(!existsSync(exited), "Premature daemon exit");
        } finally {
          const revoked = await api(`machines/${id}/revoke`, {});
          check(
            revoked.id === id && typeof revoked.revoked_at === "number",
            "Failed to revoke the daemon",
          );
          // Revocation is observed on the next poll. Keep the server running
          // even on failure until the operator confirms the daemon exited.
          if (online) {
            await waitFor("daemon exit confirmation", async () => {
              if (existsSync(exited)) return true;
            });
            const marker = await lstat(exited);
            check(
              marker.isFile() && marker.size === 0,
              "Invalid daemon exit confirmation",
            );
          }
        }
        stage = "verifying the final checkout";
        await verifyFiles(root, base, branch, "FIRST\nSECOND\n", true);
      } finally {
        await owner.page.close();
      }
    });
    shared = false;
  } catch (error) {
    if (error instanceof ProofError) throw error;
    throw new ProofError(`M5 failed while ${stage}`);
  } finally {
    // On failure retain any shared fixture for the operator to inspect safely.
    if (!shared) await rm(root, { recursive: true });
  }
});
