import { defineConfig } from "@playwright/test";
import browser from "./playwright.config";

// A failure must not persist the page containing the conversation.
process.env.PLAYWRIGHT_NO_COPY_PROMPT = "1";

export default defineConfig({
  testDir: "./tests",
  testMatch: "**/codex.live.ts",
  outputDir: "../test-results/web-codex",
  preserveOutput: "never",
  workers: 1,
  retries: 0,
  timeout: 18 * 60_000,
  use: {
    ...browser.use,
    baseURL: undefined,
    trace: "off",
    screenshot: "off",
    video: "off",
  },
});
