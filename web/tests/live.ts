import { expect, type Browser, type Page } from "@playwright/test";
import { spawn, type ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { createServer } from "node:net";
import { createInterface } from "node:readline";

export async function serverEnvironment(data: string) {
  const socket = createServer().listen(0, "127.0.0.1");
  await once(socket, "listening");
  const address = socket.address();
  await new Promise<void>((resolve) => socket.close(() => resolve()));
  if (!address || typeof address === "string") throw Error("No TCP address");
  const bind = `127.0.0.1:${address.port}`;
  return {
    AKAITO_BIND: bind,
    AKAITO_ORIGIN: `http://${bind}`,
    AKAITO_DATA_DIR: data,
    AKAITO_PEPPER: randomBytes(32).toString("hex"),
  };
}

export function track<T extends ChildProcess>(launch: () => T) {
  const start = () => {
    const child = launch();
    return { child, closed: once(child, "close").catch(() => [null]) };
  };
  let current = start();
  let disposed = false;
  const stop = () => {
    disposed = true;
    const { child } = current;
    if (child.exitCode === null && child.signalCode === null)
      child.kill("SIGKILL");
  };
  // On worker exit stop owned children before removing their fixture directory.
  process.prependOnceListener("exit", stop);
  const wait = async () => {
    const limit = AbortSignal.timeout(10_000);
    const result = await Promise.race([current.closed, once(limit, "abort")]);
    limit.throwIfAborted();
    return result;
  };
  const signal = (name: "SIGKILL" | "SIGSTOP" | "SIGCONT") => {
    const { child } = current;
    if (
      disposed ||
      child.exitCode !== null ||
      child.signalCode !== null ||
      !child.kill(name)
    )
      throw Error(`Cannot send ${name} to the fixture process`);
  };
  return {
    wait,
    signal,
    get stdout(): T["stdout"] {
      return current.child.stdout;
    },
    async restart() {
      signal("SIGKILL");
      expect(await wait()).toEqual([null, "SIGKILL"]);
      // Playwright can begin teardown during the wait if the test times out.
      if (disposed) throw Error("Fixture already disposed");
      current = start();
    },
    async dispose() {
      stop();
      await wait();
      process.off("exit", stop);
    },
  };
}

export async function withServer<T>(
  env: NodeJS.ProcessEnv,
  run: (restartServer: () => Promise<void>) => Promise<T>,
) {
  const binary = process.env.AKAITO_TEST_SERVER;
  if (!binary) throw Error("Run ./scripts/check to set AKAITO_TEST_SERVER");
  const server = track(() =>
    spawn(binary, {
      cwd: "..",
      env,
      stdio: ["ignore", "pipe", "inherit"],
    }),
  );
  const listening = async () => {
    // The server announces its origin only after successfully binding the port.
    const output = createInterface({ input: server.stdout });
    const [ready] = await Promise.race([once(output, "line"), server.wait()]);
    expect(ready).toBe(`Akaito · ${env.AKAITO_ORIGIN}`);
  };
  try {
    await listening();
    return await run(async () => {
      await server.restart();
      await listening();
    });
  } finally {
    await server.dispose();
  }
}

export async function submit(page: Page, label: string, value: string) {
  const field = page.getByLabel(label, { exact: true });
  await field.fill(value);
  await field.press("Enter");
}

export async function submitPassword(
  page: Page,
  label: string,
  value: string,
  step: "register" | "password",
) {
  // Real password hashing in debug builds can outlast a DOM assertion.
  // Give the request the same bound as the client, then check the UI normally.
  const [response] = await Promise.all([
    page.waitForResponse(`**/auth/v1/flows/*/${step}`, { timeout: 20_000 }),
    submit(page, label, value),
  ]);
  expect(response.status()).toBe(step === "register" ? 201 : 200);
}

export async function session(page: Page) {
  return page.evaluate(async () => {
    const response = await fetch("/api/session");
    if (response.status !== 200) throw Error(`Session HTTP ${response.status}`);
    return response.json();
  });
}

export async function register(
  browser: Browser,
  origin: string,
  korean: boolean,
) {
  const page = await browser.newPage({ locale: korean ? "ko-KR" : "en-US" });
  const username = korean ? "jun" : "mina";
  const password = `local-test-password-${username}`;
  const name = korean ? "작업실" : "Studio";
  await page.goto(origin);
  await page
    .getByRole("button", { name: korean ? "계정 만들기" : "Create account" })
    .click();
  await submit(page, korean ? "사용자 이름" : "Username", username);
  await submitPassword(
    page,
    korean ? "새 비밀번호" : "New password",
    password,
    "register",
  );
  await expect(page.getByRole("heading")).toHaveText(username);
  expect((await session(page)).workspaces).toEqual([]);
  const created = page.waitForResponse("**/api/workspaces");
  await submit(page, korean ? "워크스페이스 이름" : "Workspace name", name);
  const response = await created;
  expect(response.status()).toBe(201);
  const workspace = await response.json();
  expect(workspace.name).toBe(name);
  await expect(page.getByRole("combobox")).toHaveText(name);
  const account = await session(page);
  expect(account.workspaces).toEqual([workspace]);
  return { page, username, password, korean, account, workspace };
}

export function workspaceApi(
  owner: Awaited<ReturnType<typeof register>>,
  workspace = owner.workspace.id,
) {
  return (path: string, body?: object, expected = 200) =>
    owner.page.evaluate(
      async ({ workspace, identity, path, body, expected }) => {
        const headers = new Headers({ Accept: "application/json" });
        if (body) {
          headers.set("Content-Type", "application/json");
          headers.set("X-Pyratite-CSRF", "1");
          headers.set("X-Akaito-Expected-Identity", identity);
          if (path === "actions")
            headers.set("Idempotency-Key", crypto.randomUUID());
        }
        const response = await fetch(`/api/workspaces/${workspace}/${path}`, {
          method: body ? "POST" : "GET",
          mode: "same-origin",
          redirect: "error",
          headers,
          body: JSON.stringify(body),
          signal: AbortSignal.timeout(5_000),
        });
        if (response.status !== expected)
          throw Error(`${path} HTTP ${response.status}, expected ${expected}`);
        if (response.headers.get("cache-control") !== "no-store")
          throw Error(`${path} may be cached`);
        const data = await response.json();
        if (
          expected === 404 &&
          (data.code !== "not_found" || Object.keys(data).length !== 1)
        )
          throw Error("Out-of-scope request did not return not_found");
        return data;
      },
      { workspace, identity: owner.account.identity_id, path, body, expected },
    );
}
