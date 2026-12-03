import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "playground",
  testMatch: "rust-*.spec.mjs",
  outputDir: process.env.PLAYWRIGHT_OUTPUT_DIR ?? join(tmpdir(), "citesync-playground-browser-results"),
  use: { baseURL: "http://127.0.0.1:8477", trace: "retain-on-failure" },
  projects: ["chromium", "firefox", "webkit"].map((browserName) => ({
    name: browserName,
    use: { browserName },
  })),
  webServer: {
    command: "node playground/serve-proof.mjs",
    env: { PLAYGROUND_PORT: "8477" },
    url: "http://127.0.0.1:8477",
    reuseExistingServer: false,
  },
});
