import { defineConfig } from "@playwright/test";
import { existsSync } from "node:fs";

const baseURL = "http://127.0.0.1:4176";

export default defineConfig({
  testDir: "./tests",
  outputDir: "../test-results/web-auth/runs",
  webServer: {
    command:
      "bun run vite build && bun run vite preview --host 127.0.0.1 --port 4176 --strictPort",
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
