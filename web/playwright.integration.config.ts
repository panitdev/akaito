import { defineConfig } from "@playwright/test";
import browser from "./playwright.config";

export default defineConfig({
  testDir: "./tests",
  testMatch: "**/*.integration.ts",
  outputDir: "../test-results/web-integration",
  // Each live worker runs a debug server and hashes real passwords.
  workers: 2,
  use: { ...browser.use, baseURL: undefined },
});
