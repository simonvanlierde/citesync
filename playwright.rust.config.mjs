import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

const port = process.env.PLAYWRIGHT_RUST_PORT ?? "8477";
const baseURL = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: "playground",
  testMatch: "rust-*.spec.mjs",
  outputDir: process.env.PLAYWRIGHT_OUTPUT_DIR ?? join(tmpdir(), "citesync-playground-browser-results"),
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
