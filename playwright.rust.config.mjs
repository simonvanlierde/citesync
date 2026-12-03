import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "playground",
  testMatch: "rust-project.spec.mjs",
  outputDir: join(tmpdir(), "citesync-rust-browser-results"),
  use: { baseURL: "http://127.0.0.1:8476" },
  projects: ["chromium", "firefox", "webkit"].map((browserName) => ({
    name: browserName,
    use: { browserName },
  })),
  webServer: {
    command: "node playground/serve-proof.mjs",
    url: "http://127.0.0.1:8476",
    reuseExistingServer: false,
  },
});
