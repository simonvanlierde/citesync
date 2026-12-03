import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { stripTypeScriptTypes } from "node:module";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, expect, firefox, webkit } from "@playwright/test";

const engine = { chromium, firefox, webkit }[process.env.PLAYWRIGHT_BROWSER ?? "chromium"];
assert.ok(engine, "unknown browser");
const pkg = resolve(process.argv[2] ?? fileURLToPath(new URL("browser/pkg/", import.meta.url)));
const files = new Map([
  ["/", ["text/html; charset=utf-8", await readFile(new URL("browser/write.html", import.meta.url))]],
  [
    "/write.mjs",
    ["text/javascript", stripTypeScriptTypes(await readFile(new URL("browser/write.mts", import.meta.url), "utf8"))],
  ],
  ["/pkg/citesync_rust.js", ["text/javascript", await readFile(join(pkg, "citesync_rust.js"))]],
  ["/pkg/citesync_rust_bg.wasm", ["application/wasm", await readFile(join(pkg, "citesync_rust_bg.wasm"))]],
]);
const server = createServer((request, response) => {
  const file = request.method === "GET" && files.get(request.url);
  if (!file) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "Content-Type": file[0], "Cache-Control": "no-store" }).end(file[1]);
});
await new Promise((listen, reject) => server.once("error", reject).listen(0, "127.0.0.1", listen));
const origin = `http://127.0.0.1:${server.address().port}`;
let browser;
try {
  browser = await engine.launch({ executablePath: engine === chromium ? process.env.CHROME_PATH : undefined });
  const context = await browser.newContext();
  const requests = [];
  context.on("request", (request) => requests.push(request));

  const page = await context.newPage();
  const status = page.getByRole("status");
  await page.goto(origin);
  await expect(status).toHaveText("Ready");
  assert.deepEqual(
    requests
      .map((request) => {
        const url = new URL(request.url());
        assert.equal(url.origin, origin);
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        return url.pathname;
      })
      .sort(),
    [...files.keys()].sort(),
  );
  requests.length = 0;
  await context.setOffline(true);

  const source = JSON.stringify({
    "@context": "https://w3id.org/codemeta/4.0",
    "@type": "SoftwareSourceCode",
    name: "Rain Gauge",
    version: "0.2.0",
  });
  const original = [
    "cff-version: 1.2.0",
    "message: Cite this software.",
    "title: Rain Gauge",
    'version: "0.1.0" # Keep the release pin',
    "authors:",
    "  - family-names: Curie",
    "    given-names: Marie",
    "",
  ].join("\n");
  const expected = original.replace('"0.1.0"', '"0.2.0"');
  const target = page.getByLabel("Target record");
  const replacement = page.getByLabel("Proposed replacement");
  const plan = page.getByRole("button", { name: "Preview edit" });
  await page.getByLabel("Source format").selectOption("codemeta.json");
  await page.getByLabel("Target format").selectOption("CITATION.cff");
  await page.getByLabel("Field").selectOption("version");
  await page.getByLabel("Source record").fill(source);
  await target.fill(original);
  await plan.click();
  await expect(status).toHaveText("Replacement proposed.");
  const output = await replacement.inputValue();
  assert.equal(output, expected);
  await expect(target).toHaveValue(original);
  const report = page.locator("#report");
  const mismatches = JSON.parse(await report.textContent());
  assert.equal(mismatches.file, "CITATION.cff");
  assert.deepEqual(
    mismatches.findings.map(({ rule }) => rule),
    ["version-mismatch"],
  );

  await target.fill(output);
  await plan.click();
  await expect(status).toHaveText("No replacement proposed.");
  await expect(replacement).toHaveValue("");
  assert.deepEqual(JSON.parse(await report.textContent()), { file: "CITATION.cff", findings: [] });
  assert.deepEqual(requests, [], "editing must not attempt any requests");
  console.log(
    `${engine.name()} ${browser.version()}: offline CFF replacement preserves untouched bytes and is idempotent`,
  );
} finally {
  await browser?.close();
  server.close();
}
