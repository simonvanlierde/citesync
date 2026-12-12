import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { defineConfig } from "@playwright/test";

const port = process.env.PLAYWRIGHT_RUST_PORT ?? "8477";
const baseURL = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: "playground",
  testMatch: "rust-*.spec.mjs",
  outputDir: process.env.PLAYWRIGHT_OUTPUT_DIR ?? join(tmpdir(), "citesync-playground-browser-results"),
  // As in playwright.config.mjs.
  retries: process.env.CI ? 1 : 0,
  forbidOnly: !!process.env.CI,
  use: { baseURL, trace: "retain-on-failure" },
  projects: ["chromium", "firefox", "webkit"].map((browserName) => ({
    name: browserName,
    use: { browserName },
  })),
  webServer: {
    command: "node playground/serve-proof.mjs",
    env: { PLAYGROUND_PORT: port },
    url: baseURL,
    reuseExistingServer: false,
  },
});
