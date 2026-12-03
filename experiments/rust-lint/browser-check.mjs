import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { chromium } from "@playwright/test";

const fixtures = JSON.parse(await readFile(new URL("./target/browser-cases.json", import.meta.url), "utf8"));
const paths = new Map([
  ["/", ["browser/index.html", "text/html"]],
  ["/lint.mjs", ["browser/lint.mjs", "text/javascript"]],
  ["/pkg/citesync_rust.js", ["browser/pkg/citesync_rust.js", "text/javascript"]],
  ["/pkg/citesync_rust_bg.wasm", ["browser/pkg/citesync_rust_bg.wasm", "application/wasm"]],
]);
const rustPaths = [...paths.keys()];
const comparePython = process.argv.includes("--python");
const overrides = new Map();
if (comparePython) {
  paths.set("/python.html", ["browser/python.html", "text/html"]);
  const worker = await readFile(new URL("../../playground/worker.mjs", import.meta.url), "utf8");
  overrides.set(
    "/python/worker.mjs",
    worker
      .replace("} catch {", "} catch (error) { console.error(error);")
      .replace(/"https:\/\/cdn\.jsdelivr\.net\/pyodide\/[^"]+"/, 'new URL("./pyodide/", self.location.href).href'),
  );
  const manifest = "../../playground/runtime.json";
  paths.set("/python/runtime.json", [manifest, "application/json"]);
  const { wheels } = JSON.parse(await readFile(new URL(manifest, import.meta.url), "utf8"));
  for (const { name } of wheels) {
    paths.set(`/python/wheels/${name}`, [`../../playground/wheels/${name}`, "application/zip"]);
  }
  for (const [file, type] of [
    ["pyodide.mjs", "text/javascript"],
    ["pyodide.asm.mjs", "text/javascript"],
    ["pyodide.asm.wasm", "application/wasm"],
    ["python_stdlib.zip", "application/zip"],
    ["pyodide-lock.json", "application/json"],
  ]) {
    paths.set(`/python/pyodide/${file}`, [`target/pyodide/${file}`, type]);
  }
}
const server = createServer(async (req, res) => {
  const path = new URL(req.url, "http://localhost").pathname;
  if (req.method === "GET" && overrides.has(path)) {
    res.writeHead(200, { "Content-Type": "text/javascript", "Cache-Control": "no-store" }).end(overrides.get(path));
    return;
  }
  const entry = paths.get(path);
  if (req.method !== "GET" || !entry) {
    res.writeHead(404).end();
    return;
  }
  try {
    const bytes = await readFile(new URL(entry[0], import.meta.url));
    res.writeHead(200, { "Content-Type": entry[1], "Cache-Control": "no-store" }).end(bytes);
  } catch {
    res.writeHead(500).end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const url = `http://127.0.0.1:${server.address().port}/`;
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.CHROME_PATH });
  const context = await browser.newContext();
  const requests = [];
  context.on("request", (req) => requests.push([req.method(), req.url()]));
  const page = await context.newPage();
  await page.goto(url);
  const lint = page.getByRole("button", { name: "Lint" });
  await page.waitForFunction(() => !document.querySelector("#lint").disabled);
  assert.deepEqual(
    requests
      .map(([method, target]) => {
        assert.equal(method, "GET");
        assert.ok(target.startsWith(url));
        return new URL(target).pathname;
      })
      .sort(),
    rustPaths.sort(),
  );

  requests.length = 0;
  await context.setOffline(true);
  for (const fixture of fixtures) {
    await page.getByLabel("Filename").fill(fixture.file);
    await page.getByLabel("CodeMeta JSON").fill(fixture.input);
    await lint.click();
    assert.deepEqual(JSON.parse(await page.locator("#report").textContent()), fixture.report, fixture.file);
    assert.equal(
      await page.getByRole("status").textContent(),
      fixture.exit ? "Lint found errors" : "Lint finished without errors",
      fixture.file,
    );
  }
  assert.deepEqual(requests, [], "lint must not attempt any requests");
  await context.close();
  console.log(`Chromium ${browser.version()}: ${fixtures.length} cases passed offline with zero requests during lint`);

  const first = fixtures.find(({ file }) => file === "valid.json");
  const record = JSON.parse(first.input);
  const larger = {
    ...first,
    input: JSON.stringify({
      ...record,
      author: Array.from({ length: 100 }, (_, i) => ({
        "@type": "Person",
        givenName: "Ada",
        familyName: `Author ${i + 1}`,
      })),
    }),
  };
  for (const [label, fixture] of [
    ["one author", first],
    ["100 authors", larger],
  ]) {
    const samples = { Wasm: [], Python: [] };
    for (let i = 0; i < 18; i++) {
      const engines = comparePython ? (i % 2 ? ["Python", "Wasm"] : ["Wasm", "Python"]) : ["Wasm"];
      for (const engine of engines) {
        const { elapsed, requests } = await measure(browser, engine, fixture);
        if (i === 0) {
          const sizes = await Promise.all(
            requests.map(async (path) => {
              if (overrides.has(path)) return Buffer.byteLength(overrides.get(path));
              const [file] = paths.get(path);
              return (await readFile(new URL(file, import.meta.url))).length;
            }),
          );
          console.log(`${engine} ${label}: ${sizes.reduce((total, size) => total + size, 0)} response body bytes`);
        }
        if (i >= 3) samples[engine].push(elapsed);
      }
    }
    for (const [engine, times] of Object.entries(samples)) {
      if (!times.length) continue;
      times.sort((a, b) => a - b);
      console.log(
        `${engine} ${label}, navigation to first lint, ms: median ${times[7].toFixed(1)}, p95 ${times[14].toFixed(1)} (n=15)`,
      );
    }
  }
} finally {
  await browser?.close();
  server.close();
}

async function measure(browser, engine, { file, input }) {
  const context = await browser.newContext();
  try {
    const page = await context.newPage();
    const diagnostics = [];
    const requests = [];
    context.on("request", (request) => requests.push([request.method(), request.url()]));
    page.on("console", (message) => {
      if (message.type() === "error") diagnostics.push(message.text());
    });
    page.on("response", (response) => {
      if (response.status() >= 400) diagnostics.push(`${response.status()} ${response.url()}`);
    });
    await page.addInitScript(
      ({ engine, file, input }) => {
        document.addEventListener("DOMContentLoaded", () => {
          if (engine === "Python") {
            const worker = new Worker("/python/worker.mjs", { type: "module" });
            worker.onmessage = ({ data }) => {
              if (data.type === "result" && data.result.findings.length === 0) {
                performance.mark("lint-complete");
              } else if (data.type === "result" || data.type.endsWith("error")) {
                document.body.textContent = data.message ?? data.error ?? JSON.stringify(data.result);
                performance.mark("lint-failed");
              }
            };
            worker.postMessage({
              id: 1,
              type: "request",
              operation: "lint",
              payload: { filename: "codemeta.json", text: input },
            });
            return;
          }
          document.querySelector("#filename").value = file;
          document.querySelector("#input").value = input;
          const button = document.querySelector("#lint");
          if (!button.disabled) button.click();
          else {
            new MutationObserver((_, observer) => {
              if (!button.disabled) {
                observer.disconnect();
                button.click();
              }
            }).observe(button, { attributes: true });
          }
        });
      },
      { engine, file, input },
    );
    await page.goto(engine === "Wasm" ? url : `${url}python.html`);
    const sample = await page.waitForFunction(
      () =>
        performance.getEntriesByName("lint-complete")[0]?.startTime ??
        (performance.getEntriesByName("lint-failed").length ? -1 : undefined),
      null,
      { timeout: 15_000 },
    );
    const elapsed = await sample.jsonValue();
    if (elapsed < 0) throw new Error([await page.locator("body").textContent(), ...diagnostics].join("\n"));
    if (engine === "Wasm") assert.equal(JSON.parse(await page.locator("#report").textContent()).findings.length, 0);
    return {
      elapsed,
      requests: requests.map(([method, target]) => {
        assert.equal(method, "GET");
        assert.ok(target.startsWith(url));
        return new URL(target).pathname;
      }),
    };
  } finally {
    await context.close();
  }
}
