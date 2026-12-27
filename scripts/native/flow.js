import assert from "node:assert/strict";
import { randomBytes, randomUUID } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const command = process.argv.slice(2);
if (!command.length)
  throw Error("Usage: scripts/native-flow COMMAND [ARGS...] | --self-test");

const project = resolve(import.meta.dir, "../..");
const server = resolve(
  process.env.AKAITO_TEST_SERVER || project + "/target/debug/akaito-server",
);
const daemon = resolve(
  process.env.AKAITO_TEST_DAEMON || project + "/target/debug/akaito",
);
const web = resolve(process.env.AKAITO_WEB_DIR || project + "/web/dist");

const user = "mina";
const password = randomBytes(20).toString("hex");
const stream = "Waiting on the simulated connection.";
const script = {
  cancel_delay_ms: 1000,
  coordinator: [
    [
      {
        type: "create_issue",
        title: "Handle a delayed reconnect",
        body: "Replay unacknowledged events.",
      },
      { type: "start_issue" },
      { type: "text", text: "I opened an issue." },
      { type: "delay", ms: 600 },
      {
        type: "finish",
        outcome: "succeeded",
        result: "I opened an issue and started a worker.",
      },
    ],
  ],
  continued_coordinator: [
    [{ type: "finish", outcome: "succeeded", result: "I can follow up here." }],
  ],
  worker: [
    [
      {
        type: "progress",
        summary: "Read the task",
        update: "Checking event order",
        result: "Replay case identified",
      },
      {
        type: "approval",
        summary: "Continue with the replay test?",
        timeout_ms: 120_000,
      },
      { type: "text", text: stream },
      { type: "delay", ms: 120_000 },
      { type: "finish", outcome: "failed", result: "No stop received." },
    ],
  ],
  continued_worker: [
    [
      { type: "request_review" },
      {
        type: "finish",
        outcome: "succeeded",
        result: "Handled reconnects without restarting the job.",
      },
    ],
  ],
};

const listener = Bun.listen({
  hostname: "127.0.0.1",
  port: 0,
  socket: { data() {} },
});
const bind = "127.0.0.1:" + listener.port;
listener.stop(true);
const origin = "http://" + bind;
const root = mkdtempSync(resolve(process.env.TMPDIR || "/tmp", "ak-"));
const children = [];

function launch(cmd, options) {
  const child = Bun.spawn(cmd, {
    stdout: "inherit",
    stderr: "inherit",
    ...options,
  });
  children.push(child);
  return child;
}

function stop() {
  for (const child of children.toReversed())
    if (child.exitCode === null && !child.signalCode) child.kill("SIGKILL");
}
process.once("SIGINT", () => process.exit(130));
process.once("SIGTERM", () => process.exit(143));
process.once("exit", () => {
  stop();
  rmSync(root, { recursive: true, force: true });
});

async function startServer() {
  const child = launch([server], {
    cwd: root,
    env: {
      AKAITO_BIND: bind,
      AKAITO_ORIGIN: origin,
      AKAITO_PEPPER: randomBytes(32).toString("hex"),
      AKAITO_DATA_DIR: root + "/server",
      AKAITO_WEB_DIR: web,
    },
    stdout: "pipe",
  });
  // Do not send any requests until our own server has bound the port.
  const reader = child.stdout.getReader();
  const decoder = new TextDecoder();
  let output = "";
  const timer = setTimeout(() => child.kill("SIGKILL"), 10_000);
  try {
    while (!output.includes("\n")) {
      const { done, value } = await reader.read();
      if (done) throw Error("Server failed to start");
      output += decoder.decode(value, { stream: true });
    }
    assert.equal(output.trim(), "Akaito · " + origin);
  } finally {
    clearTimeout(timer);
    reader.releaseLock();
  }
}

function startDaemon(code) {
  const cwd = root + "/drafts";
  mkdirSync(cwd);
  const env = {
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_AUTHOR_NAME: "Fixture",
    GIT_AUTHOR_EMAIL: "test@example.invalid",
    GIT_COMMITTER_NAME: "Fixture",
    GIT_COMMITTER_EMAIL: "test@example.invalid",
  };
  const run = (cmd, env) => {
    const result = Bun.spawnSync(cmd, { cwd, env, timeout: 10_000 });
    // Never print the pairing code, other arguments or raw child output.
    if (!result.success) throw Error("Fixture failed during " + cmd[1]);
  };
  run(["/usr/bin/git", "init", "--initial-branch=main", "--template="], env);
  writeFileSync(cwd + "/draft", "base");
  run(["/usr/bin/git", "add", "draft"], env);
  run(["/usr/bin/git", "commit", "-m", "Initial draft"], env);
  writeFileSync(root + "/fake.json", JSON.stringify(script));
  const settings = {
    AKAITO_SERVER: origin,
    AKAITO_MACHINE_NAME: "desktop",
    AKAITO_DAEMON_DIR: root + "/daemon",
    AKAITO_FAKE_SCRIPT: root + "/fake.json",
  };
  run([daemon, "pair", code], settings);
  run([daemon, "repo", "add", "."], settings);
  launch([daemon, "run"], { cwd, env: settings });
}

function client() {
  let cookie;
  let identity;
  async function request(path, body, expected = 200) {
    const headers = { Accept: "application/json" };
    if (cookie) headers.Cookie = cookie;
    if (body) {
      headers.Origin = origin;
      headers["Content-Type"] = "application/json";
      headers["X-Pyratite-CSRF"] = "1";
      if (identity) headers["X-Akaito-Expected-Identity"] = identity;
      if (path.endsWith("/actions")) headers["Idempotency-Key"] = randomUUID();
    }
    const response = await fetch(origin + path, {
      method: body ? "POST" : "GET",
      headers,
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(20_000),
      redirect: "error",
      proxy: null,
    });
    assert.equal(
      response.status,
      expected,
      "Unexpected HTTP status for " + path,
    );
    const session = response.headers.get("set-cookie")?.split(";")[0];
    if (session?.startsWith("pyratite_session=")) cookie = session;
    if (response.ok && expected !== 204) return response.json();
    await response.body?.cancel();
  }
  async function signIn(identifier, register, secret = password) {
    const { flow_id, csrf_token } = await request("/auth/v1/login");
    const flow = "/auth/v1/flows/" + flow_id;
    await request(flow + "/identify", { identifier, csrf_token });
    const body = { password: secret, csrf_token };
    if (register)
      await request(
        flow + "/register",
        { ...body, display_name: identifier },
        201,
      );
    else
      await request(flow + "/password", body, secret === password ? 200 : 401);
    if (secret === password)
      identity = (await request("/api/session")).identity_id;
  }
  return { request, signIn };
}

async function until(label, read) {
  const deadline = Date.now() + 20_000;
  do {
    const value = await read();
    if (value) return value;
    await Bun.sleep(150);
  } while (Date.now() < deadline);
  throw Error("Timeout waiting for " + label);
}

async function selfTest(base, department_id) {
  const other = client();
  await other.signIn(user, false, "incorrect-password");
  await other.request("/api/session", undefined, 401);
  await other.signIn("other", true);
  await other.request(base + "/departments", undefined, 404);
  const chat = {
    action: "chat",
    department_id,
    body: "Check the reconnect code.",
  };
  await other.request(base + "/actions", chat, 404);
  const owner = client();
  await owner.signIn(user, false);
  const api = (path, body) => owner.request(base + "/" + path, body);
  await api("actions", chat);
  const pending = await until(
    "approval",
    async () => (await api("approvals")).items[0],
  );
  const { run_id, issue_id } = pending;
  const decision = { decision: "allow_once" };
  const path = "approvals/" + pending.id + "/decision";
  await other.request(base + "/" + path, decision, 404);
  await api(path, decision);
  await until("stream", async () =>
    (await api("runs/" + run_id + "/events")).items.some(
      ({ event }) => event.type === "text_delta" && event.text === stream,
    ),
  );
  const status = async () =>
    (await api("issues/" + issue_id)).issue.latest_run.status;
  assert.equal(await status(), "running");
  await api("actions", { action: "stop_run", target_run_id: run_id });
  await until("confirmed stop", async () => (await status()) === "canceled");
  await api("actions", { action: "start_issue", issue_id });
  await until("continuation", async () => (await status()) === "succeeded");
  await owner.request("/auth/v1/logout", {}, 204);
  await owner.request("/api/session", undefined, 401);
}

async function verify(api, actor) {
  // A cached or filtered client test can exit zero without exercising anything.
  const { items } = await api("issues");
  assert.equal(items.length, 1, "Expected the coordinator to open one issue");
  const { issue, thread } = await api("issues/" + items[0].id);
  assert.equal(issue.opened_by.kind, "coordinator");
  assert.equal(issue.worker.kind, "worker");
  const home = await api("departments/" + issue.department_id);
  assert.equal(home.department.coordinator.id, issue.opened_by.id);
  const source = home.thread.messages.items.find(
    (message) => message.id === issue.origin_message_id,
  );
  assert.equal(source.actor.id, actor);
  assert.equal(source.actor.kind, "human");
  assert.deepEqual(
    thread.attempts.items.map((run) => run.status),
    ["canceled", "succeeded"],
  );
  for (const run of thread.attempts.items) {
    assert.equal(run.actor.id, issue.worker.id);
    assert.equal(run.initiated_by.id, actor);
  }
  const [approval] = (
    await api("approvals?run_id=" + thread.attempts.items[0].id)
  ).items;
  assert.equal(approval.actor_id, issue.worker.id);
  assert.equal(approval.decision, "allow_once");
  assert.equal(approval.decided_by, actor);
  assert.equal(approval.allowed, true);
}

async function main() {
  await startServer();
  const owner = client();
  await owner.signIn(user, true);
  const workspace = await owner.request(
    "/api/workspaces",
    { name: "Studio" },
    201,
  );
  const base = "/api/workspaces/" + workspace.id;
  const api = (path, body, expected) =>
    owner.request(base + "/" + path, body, expected);
  startDaemon((await api("pairing-codes", {}, 201)).code);
  const repo = await until("online repository", async () => {
    const [machine] = (await api("machines")).items;
    return machine.status === "online" && machine.repositories[0];
  });
  const { department_id } = await api("actions", {
    action: "create_department",
    settings: {
      name: "Backend",
      runtime: "fake",
      repository_id: repo.id,
      run_limit: 1,
    },
  });
  if (command[0] === "--self-test") await selfTest(base, department_id);
  else {
    const child = launch(command, {
      stdin: "inherit",
      env: {
        ...process.env,
        AKAITO_NATIVE_URL: origin,
        AKAITO_NATIVE_USER: user,
        AKAITO_NATIVE_PASSWORD: password,
      },
    });
    const status = await child.exited;
    if (status !== 0) return status;
  }
  await verify(api, workspace.actor_id);
  console.log("Native flow passed. 네이티브 흐름 검사 통과.");
  return 0;
}

try {
  process.exitCode = await main();
} finally {
  stop();
  await Promise.all(children.map((child) => child.exited));
}
