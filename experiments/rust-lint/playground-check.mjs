import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, expect } from "@playwright/test";

const project = fileURLToPath(new URL("../../", import.meta.url));
const site = resolve(process.argv[2] ?? "experiments/rust-lint/target/site");
const pyodide = process.env.PYODIDE_DIR;
const privateName = "Local draft Zürich";
const input = (version) =>
  JSON.stringify({ "@context": `https://w3id.org/codemeta/${version}`, name: privateName, "ex:Maßeinheit": "mm" });
const wasmBinary = /\/citesync_rust_bg\.wasm$/;
const rustWorker = /\/rust-lint-worker\.mjs$/;
const pythonRuntime = /\/(?:worker\.mjs|runtime\.json|wheels\/[^/]+)$/;
const mirrorPrefix = "/__pyodide__/";
const mime = {
  ".css": "text/css",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".json": "application/json",
  ".mjs": "text/javascript",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".wasm": "application/wasm",
  ".woff2": "font/woff2",
  ".zip": "application/zip",
};
const preview = await readFile(join(site, "index.html"), "utf8");
assert.ok(/<html\b[^>]*\bdata-wasm-lint\b/.test(preview), "build an opt-in Wasm playground first");

const expected = new Map();
const tmp = await mkdtemp(join(tmpdir(), "citesync-wasm-playground-"));
try {
  for (const version of ["4.0", "3.0"]) {
    await writeFile(join(tmp, "codemeta.json"), input(version), "utf8");
    expected.set(
      version,
      execFileSync(
        "uv",
        [
          "run",
          "--frozen",
          "--no-sync",
          "--project",
          project,
          "citesync",
          "lint",
          "codemeta.json",
          "--format",
          "jsonl",
        ],
        {
          cwd: tmp,
          encoding: "utf8",
        },
      ),
    );
  }
} finally {
  await rm(tmp, { recursive: true, force: true });
}

const server = createServer(async (req, res) => {
  if (req.method !== "GET") {
    res.writeHead(405).end();
    return;
  }
  try {
    const path = decodeURIComponent(new URL(req.url, "http://localhost").pathname);
    const mirrored = pyodide && path.startsWith(mirrorPrefix);
    const root = mirrored ? resolve(pyodide) : site;
    const filename = resolve(
      root,
      mirrored ? path.slice(mirrorPrefix.length) : `.${path === "/" ? "/index.html" : path}`,
    );
    const localPath = relative(root, filename);
    if (!localPath || localPath.startsWith("..")) {
      res.writeHead(404).end();
      return;
    }
    let bytes = await readFile(filename);
    if (pyodide && path.endsWith("/worker.mjs")) {
      // Only relocate the existing Pyodide distribution for an offline integration run.
      bytes = bytes
        .toString("utf8")
        .replace(
          /"https:\/\/cdn\.jsdelivr\.net\/pyodide\/[^"]+\/full\/"/,
          `new URL("${mirrorPrefix}", self.location.href).href`,
        );
    }
    res.writeHead(200, { "Content-Type": mime[extname(filename)] ?? "application/octet-stream" }).end(bytes);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((listen, reject) => server.once("error", reject).listen(0, "127.0.0.1", listen));
const origin = `http://127.0.0.1:${server.address().port}`;
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.CHROME_PATH });
  for (const [label, version, denyWasm] of [
    ["CodeMeta 4.0 uses Wasm without Pyodide or uploads", "4.0", false],
    ["CodeMeta 3.0 uses the existing Python checker", "3.0", false],
    ["a failed Wasm load falls back to the existing Python checker", "4.0", true],
  ]) {
    const context = await browser.newContext();
    try {
      const requests = [];
      context.on("request", (request) => requests.push(request));
      let denied = 0;
      if (denyWasm) {
        await context.route(
          (url) => wasmBinary.test(url.pathname),
          async (route) => {
            denied++;
            await route.abort();
          },
        );
      }
      const page = await context.newPage();
      await page.goto(origin);
      await page.getByRole("tab", { name: "Validate metadata" }).click();
      await page.locator("#record").fill(input(version));
      await page.getByRole("button", { name: "Validate", exact: true }).click();
      await expect(page.locator("#findings-summary")).toHaveText("1 warning in the pasted record.", { timeout: 90000 });
      const download = page.waitForEvent("download");
      await page.getByRole("button", { name: "Download findings (.jsonl)" }).click();
      assert.equal(await readFile(await (await download).path(), "utf8"), expected.get(version), label);

      const paths = requests.map((request) => {
        const url = new URL(request.url());
        assert.equal(request.method(), "GET", label);
        assert.equal(request.postData(), null, label);
        assert.ok(!url.pathname.includes("/api/"), label);
        assert.ok(!decodeURI(url.href).includes(privateName), label);
        assert.ok(
          url.origin === origin ||
            ((denyWasm || version === "3.0") && !pyodide && url.origin === "https://cdn.jsdelivr.net"),
          `${label}: unexpected request to ${url.href}`,
        );
        return url.pathname;
      });
      const usedPython = paths.some((path) => pythonRuntime.test(path));
      if (version === "4.0") {
        assert.ok(
          paths.some((path) => rustWorker.test(path)),
          label,
        );
        assert.ok(
          paths.some((path) => wasmBinary.test(path)),
          label,
        );
      }
      assert.equal(usedPython, denyWasm || version === "3.0", label);
      if (denyWasm) assert.ok(denied > 0, label);
      if (!usedPython) {
        assert.ok(
          paths.every((path) => path === "/" || (!path.startsWith(mirrorPrefix) && extname(path) in mime)),
          label,
        );
        const requestCount = requests.length;
        await context.setOffline(true);
        await page.locator("#validate-file-picker").setInputFiles({
          name: "codemeta.json",
          mimeType: "application/json",
          buffer: Buffer.from(JSON.stringify({ "@context": "https://w3id.org/codemeta/4.0", name: privateName })),
        });
        await expect(page.locator("#findings-summary")).toHaveText("No findings in the pasted record.");
        assert.equal(requests.length, requestCount, "opening a file after Wasm loads requires no network requests");
        assert.deepEqual(await page.evaluate(() => [localStorage.length, sessionStorage.length]), [0, 0]);
      }
      console.log(`PASS: ${label}`);
    } finally {
      await context.close();
    }
  }
} finally {
  await browser?.close();
  server.close();
}
