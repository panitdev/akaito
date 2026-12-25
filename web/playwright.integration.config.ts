import { defineConfig } from "@playwright/test";
import browser from "./playwright.config";

export default defineConfig({
  testDir: "./tests",
  testMatch: "**/*.integration.ts",
  outputDir: "../test-results/web-integration",
  use: { ...browser.use, baseURL: undefined },
});
