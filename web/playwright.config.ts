import { defineConfig } from "@playwright/test";
import { existsSync } from "node:fs";

const portText = process.env.AKAITO_TEST_PORT ?? "4176";
const port = Number(portText);
if (!/^[1-9]\d*$/.test(portText) || port < 1024 || port > 65535) {
  throw new Error("AKAITO_TEST_PORT must be an integer between 1024 and 65535");
}
const baseURL = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: "./tests",
  outputDir: "../test-results/web-auth/runs",
  webServer: {
    command: `bun run vite build && bun run vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: baseURL,
  },
  use: {
    baseURL,
    locale: "en-US",
    colorScheme: "light",
    reducedMotion: "reduce",
    launchOptions: {
      executablePath:
        process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE ||
        (existsSync("/usr/bin/chromium") ? "/usr/bin/chromium" : undefined),
      chromiumSandbox: true,
    },
  },
});
