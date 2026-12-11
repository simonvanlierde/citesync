import process from "node:process";
import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "playground",
  testMatch: "*.spec.mjs",
  testIgnore: "rust-*.spec.mjs",
  timeout: 120000,
  // One retry in CI marks a flaky test without hiding a real failure; a stray .only fails the run.
  retries: process.env.CI ? 1 : 0,
  forbidOnly: !!process.env.CI,
  outputDir: process.env.PLAYWRIGHT_OUTPUT_DIR ?? "test-results",
  use: {
    baseURL: "http://127.0.0.1:8469",
    trace: "on-first-retry",
  },
  projects: [
    { name: "chromium", use: { browserName: "chromium", launchOptions: { executablePath: process.env.CHROME_PATH } } },
    { name: "firefox", use: { browserName: "firefox" } },
    { name: "webkit", use: { browserName: "webkit" } },
  ],
  webServer: {
    command: "node playground/serve-proof.mjs",
    env: { PLAYGROUND_PORT: "8469" },
    reuseExistingServer: false,
    url: "http://127.0.0.1:8469",
  },
  workers: 4,
});
