import { expect, test, type Browser, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { createInterface } from "node:readline";

async function loopback() {
  const socket = createServer().listen(0, "127.0.0.1");
  await once(socket, "listening");
  const address = socket.address();
  await new Promise<void>((resolve) => socket.close(() => resolve()));
  if (!address || typeof address === "string") throw Error("No TCP address");
  return `127.0.0.1:${address.port}`;
}

async function withServer<T>(env: NodeJS.ProcessEnv, run: () => Promise<T>) {
  const binary = process.env.AKAITO_TEST_SERVER;
  if (!binary) throw Error("Run ./scripts/check to set AKAITO_TEST_SERVER");
  const child = spawn(binary, {
    cwd: "..",
    env,
    stdio: ["ignore", "pipe", "inherit"],
  });
  const stop = () => child.kill();
  process.once("exit", stop);
  const closed = once(child, "close");
  try {
    // The server announces its origin only after successfully binding the port.
    const output = createInterface({ input: child.stdout });
    const [ready] = await Promise.race([
      once(output, "line", { signal: AbortSignal.timeout(10_000) }),
      closed,
    ]);
    expect(ready).toBe(`Akaito · ${env.AKAITO_ORIGIN}`);
    return await run();
  } finally {
    stop();
    process.off("exit", stop);
    await closed;
  }
}

async function submit(page: Page, label: string, value: string) {
  const field = page.getByLabel(label, { exact: true });
  await field.fill(value);
  await field.press("Enter");
}

async function session(page: Page) {
  return page.evaluate(async () => {
    const response = await fetch("/api/session");
    if (response.status !== 200) throw Error(`Session HTTP ${response.status}`);
    return response.json();
  });
}

async function register(browser: Browser, origin: string, korean: boolean) {
  const page = await browser.newPage({ locale: korean ? "ko-KR" : "en-US" });
  const username = korean ? "jun" : "mina";
  const password = `local-test-password-${username}`;
  const name = korean ? "작업실" : "Studio";
  await page.goto(origin);
  await page
    .getByRole("button", { name: korean ? "계정 만들기" : "Create account" })
    .click();
  await submit(page, korean ? "사용자 이름" : "Username", username);
  await submit(page, korean ? "새 비밀번호" : "New password", password);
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

test("two Pyratite accounts keep separate workspaces across a server restart", async ({
  browser,
}, info) => {
  const bind = await loopback();
  const origin = `http://${bind}`;
  const data = await mkdtemp(info.outputPath("data-"));
  try {
    const env = {
      AKAITO_BIND: bind,
      AKAITO_ORIGIN: origin,
      AKAITO_DATA_DIR: data,
      AKAITO_PEPPER: randomBytes(32).toString("hex"),
    };
    const owners = await withServer(env, async () => {
      const mina = await register(browser, origin, false);
      const jun = await register(browser, origin, true);
      expect(mina.account.identity_id).not.toBe(jun.account.identity_id);
      for (const [owner, other] of [
        [mina, jun],
        [jun, mina],
      ]) {
        const statuses = await owner.page.evaluate(
          async ({ own, foreign, stale }) => {
            const read = (id: string) => fetch(`/api/workspaces/${id}`);
            const write = await fetch("/api/workspaces", {
              method: "POST",
              headers: {
                "Content-Type": "application/json",
                "X-Pyratite-CSRF": "1",
                "X-Akaito-Expected-Identity": stale,
              },
              body: JSON.stringify({ name: "Wrong account" }),
            });
            return [
              (await read(own)).status,
              (await read(foreign)).status,
              write.status,
            ];
          },
          {
            own: owner.workspace.id,
            foreign: other.workspace.id,
            stale: other.account.identity_id,
          },
        );
        expect(statuses).toEqual([200, 404, 412]);
      }
      for (const { page, account } of [mina, jun])
        expect(await session(page)).toEqual(account);
      return [mina, jun];
    });

    await withServer(env, async () => {
      for (const {
        page,
        username,
        password,
        korean,
        account,
        workspace,
      } of owners) {
        await page.reload();
        const picker = page.getByRole("combobox");
        await expect(picker).toHaveText(workspace.name);
        expect(await session(page)).toEqual(account);
        await page
          .getByRole("button", { name: korean ? "로그아웃" : "Sign out" })
          .click();
        const identifier = korean
          ? "사용자 이름 또는 이메일"
          : "Username or email";
        await expect(page.getByLabel(identifier)).toBeVisible();
        expect(
          await page.evaluate(async () => (await fetch("/api/session")).status),
        ).toBe(401);
        await submit(page, identifier, username);
        await submit(page, korean ? "비밀번호" : "Password", password);
        await expect(page.getByRole("heading")).toHaveText(username);
        await picker.click();
        await expect(page.getByRole("option")).toHaveText([workspace.name]);
        expect(await session(page)).toEqual(account);
        await page.close();
      }
    });
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});
