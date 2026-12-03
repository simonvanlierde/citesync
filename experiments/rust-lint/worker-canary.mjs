import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const requireFromApi = createRequire(here("../../api/package.json"));
const { Miniflare } = createRequire(requireFromApi.resolve("wrangler"))("miniflare");

const source = "worker-compute.mjs";
const binding = "citesync_rust.js";
const binary = "citesync_rust_bg.wasm";
let outbound = 0;
const worker = new Miniflare({
  cf: false,
  enableDevRegistry: false,
  host: "127.0.0.1",
  logRequests: false,
  port: 0,
  telemetry: { enabled: false },
  workers: [
    {
      config: {
        name: "citesync-local-canary",
        compatibilityDate: "2026-11-17",
        manifest: {
          mainModule: source,
          modules: {
            [source]: { type: "esm", contents: await readFile(here(source), "utf8") },
            [binding]: { type: "esm", contents: await readFile(here(`target/writer-wasm/${binding}`), "utf8") },
            [binary]: { type: "wasm", contents: await readFile(here(`target/writer-wasm/${binary}`)) },
          },
        },
      },
      dev: {
        outboundService: {
          type: "fetcher",
          handler: () => {
            outbound++;
            return new Response(null, { status: 502 });
          },
        },
      },
    },
  ],
});

try {
  const local = await worker.ready;
  const checks = spawn("uv", ["run", "--locked", "--no-sync", "python", here("compare_worker_canary.py"), local.href], {
    cwd: here("../../"),
    env: { ...process.env, PYTHONPATH: "src:api/src:." },
    stdio: "inherit",
  });
  const [code] = await once(checks, "exit");
  if (outbound !== 0) throw new Error("local compute attempted an outbound request");
  process.exitCode = code ?? 1;
} finally {
  await worker.dispose();
}
