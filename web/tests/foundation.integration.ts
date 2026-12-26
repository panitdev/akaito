import { expect, test } from "@playwright/test";
import { mkdtemp, rm } from "node:fs/promises";
import {
  register,
  serverEnvironment,
  session,
  submit,
  submitPassword,
  withServer,
} from "./live";

// Two registrations and two password checks across a real server restart.
test.setTimeout(60_000);

test("two Pyratite accounts keep separate workspaces across a server restart", async ({
  browser,
}, info) => {
  const data = await mkdtemp(info.outputPath("data-"));
  try {
    const env = await serverEnvironment(data);
    const origin = env.AKAITO_ORIGIN;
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
        await submitPassword(
          page,
          korean ? "비밀번호" : "Password",
          password,
          "password",
        );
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
