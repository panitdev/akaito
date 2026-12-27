import { expect, test as base } from "@playwright/test";
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { lstat, mkdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  register,
  serverEnvironment,
  track,
  withServer,
  workspaceApi,
} from "./live";

const timeout = 10_000;

export function git(cwd: string, ...args: string[]) {
  const result = spawnSync(
    "/usr/bin/git",
    [
      "-c",
      "core.hooksPath=/dev/null",
      "-c",
      "user.name=Fixture",
      "-c",
      "user.email=test@example.invalid",
      ...args,
    ],
    {
      cwd,
      env: {
        PATH: "/usr/bin:/bin",
        GIT_CONFIG_NOSYSTEM: "1",
        GIT_CONFIG_GLOBAL: "/dev/null",
        GIT_ATTR_NOSYSTEM: "1",
        GIT_ALLOW_PROTOCOL: "",
        GIT_OPTIONAL_LOCKS: "0",
        GIT_TERMINAL_PROMPT: "0",
      },
      timeout,
      killSignal: "SIGKILL",
      encoding: "utf8",
    },
  );
  expect(result.status, `fixture git ${args[0]}`).toBe(0);
  return result.stdout;
}

async function startDaemon(
  root: string,
  origin: string,
  code: string,
  script: object,
) {
  const binary = process.env.AKAITO_TEST_DAEMON;
  if (!binary) throw Error("Run ./scripts/check to set AKAITO_TEST_DAEMON");
  const data = join(root, "d");
  const repo = join(root, "drafts");
  const file = join(root, "fake.json");
  await writeFile(file, JSON.stringify(script));
  await mkdir(repo);
  git(repo, "init", "--initial-branch=main", "--template=");
  await writeFile(join(repo, "draft"), "base");
  git(repo, "add", "draft");
  git(repo, "commit", "-m", "Initial draft");
  await writeFile(join(repo, "draft"), "owner edit");

  const env = {
    AKAITO_SERVER: origin,
    AKAITO_MACHINE_NAME: "desktop",
    AKAITO_DAEMON_DIR: data,
    AKAITO_FAKE_SCRIPT: file,
  };
  // Never include CLI arguments, the environment or raw diagnostics in failures.
  const cli = (args: string[], dir = data) =>
    spawnSync(binary, args, {
      cwd: repo,
      input: args[0] === "pair" ? code : undefined,
      env: { ...env, AKAITO_DAEMON_DIR: dir },
      timeout,
      killSignal: "SIGKILL",
      encoding: "utf8",
    });
  expect(cli(["pair", "--stdin"]).status, "pair").toBe(0);
  expect((await lstat(data)).mode & 0o7777).toBe(0o700);
  expect((await lstat(join(data, "daemon.db"))).mode & 0o7777).toBe(0o600);
  // A second directory forces server redemption instead of the local pairing guard.
  const replay = cli(["pair", "--stdin"], join(root, "second"));
  expect(replay.status).toBe(1);
  expect(replay.stderr.startsWith("Request a new pairing code.")).toBe(true);
  expect(cli(["repo", "add", "."]).status, "repo add").toBe(0);

  let diagnostic = "";
  const daemon = track(() => {
    const child = spawn(binary, ["run"], {
      cwd: repo,
      env,
      stdio: ["ignore", "ignore", "pipe"],
    });
    diagnostic = "";
    child.stderr.setEncoding("utf8").on("data", (text) => {
      diagnostic = (diagnostic + text).slice(-512);
    });
    return child;
  });
  return {
    repo,
    data,
    signal: daemon.signal,
    restart: daemon.restart,
    dispose: daemon.dispose,
    async expectRevoked() {
      const [status] = await daemon.wait();
      expect(status).toBe(1);
      expect(diagnostic.includes("This daemon connection was revoked.")).toBe(
        true,
      );
      const retry = cli(["run"]);
      expect(retry.status).toBe(1);
      expect(
        retry.stderr.startsWith("The server rejected the daemon credential."),
      ).toBe(true);
    },
  };
}

export type Owner = Awaited<ReturnType<typeof register>>;

export const test = base.extend<{
  script: object;
  paired: {
    owner: Owner;
    other: Owner;
    daemon: Awaited<ReturnType<typeof startDaemon>>;
    restartServer: () => Promise<void>;
  };
}>({
  script: {},
  paired: async ({ browser, script }, use) => {
    const root = mkdtempSync(join(tmpdir(), "ak-"));
    const cleanup = () => rmSync(root, { recursive: true, force: true });
    // Cover worker exit during setup, before Playwright can enter use().
    process.once("exit", cleanup);
    try {
      const env = await serverEnvironment(join(root, "server"));
      const origin = env.AKAITO_ORIGIN;
      await withServer(env, async (restartServer) => {
        const owner = await register(browser, origin, false);
        const other = await register(browser, origin, true);
        const { code } = await workspaceApi(owner)("pairing-codes", {}, 201);
        const daemon = await startDaemon(root, origin, code, script);
        try {
          await use({ owner, other, daemon, restartServer });
        } finally {
          await daemon.dispose();
          await owner.page.close();
          await other.page.close();
        }
      });
    } finally {
      process.off("exit", cleanup);
      cleanup();
    }
  },
});
