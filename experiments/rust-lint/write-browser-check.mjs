import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { stripTypeScriptTypes } from "node:module";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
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
  browser = process.env.PW_TEST_CONNECT_WS_ENDPOINT
    ? await engine.connect(process.env.PW_TEST_CONNECT_WS_ENDPOINT)
    : await engine.launch({ executablePath: engine === chromium ? process.env.CHROME_PATH : undefined });
  const context = await browser.newContext();
  const requests = [];
  context.on("request", (request) => requests.push(request));

  const page = await context.newPage();
  const status = page.getByRole("status", { name: "Edit status" });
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
  const intercepted = [];
  await context.route("**/*", async (route) => {
    intercepted.push(route.request().url());
    await route.abort();
  });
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
  const [clean, unsupported, fallback] = await page.evaluate(async (record) => {
    const { lint_json: lint, try_lint_playground: tryLint } = await import("/pkg/citesync_rust.js");
    const older = record.replace("cff-version: 1.2.0", "cff-version: 1.1.0");
    return [
      JSON.parse(tryLint("CITATION.cff", record)),
      JSON.parse(lint("CITATION.cff", older)),
      tryLint("CITATION.cff", older),
    ];
  }, original);
  assert.deepEqual(clean, { file: "CITATION.cff", findings: [] });
  assert.equal(unsupported.exit, 1);
  assert.equal(unsupported.report.findings[0].rule, "unreadable");
  assert.equal(unsupported.report.findings[0].message, "cff-version '1.1.0', citesync reads 1.2.0");
  assert.equal(fallback, undefined);
  const target = page.getByLabel("Target record");
  const replacement = page.getByLabel("Proposed replacement");
  const plan = page.getByRole("button", { name: "Preview edit" });
  await page.getByLabel("Source format").selectOption("codemeta.json");
  await page.getByLabel("Target format").selectOption("CITATION.cff");
  await page.getByLabel("Field", { exact: true }).selectOption("version");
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
  await page.getByLabel("Field", { exact: true }).selectOption("codeRepository");
  await page
    .getByLabel("Source record")
    .fill(JSON.stringify({ ...JSON.parse(source), codeRepository: "https://github.com/example/rain-gauge" }));
  const withRepo = `${original}repository-code: "https://github.com/example/old-gauge" # Keep this note\n`;
  await target.fill(withRepo);
  await plan.click();
  await expect(status).toHaveText("Replacement proposed.");
  assert.equal(await replacement.inputValue(), withRepo.replace("/old-gauge", "/rain-gauge"));
  const fixture = (name) => readFile(new URL(`tests/fixtures/citation-export/${name}`, import.meta.url), "utf8");
  const software = await readFile(
    new URL("../../tests/fixtures/synthetic-agree/codemeta.json", import.meta.url),
    "utf8",
  );
  const sourceInput = page.getByLabel("Source record");
  const sourceFormat = page.getByLabel("Source format");
  const citationFormat = page.getByLabel("Citation format");
  const citationOutput = page.getByLabel("Citation output");
  const citationButton = page.getByRole("button", { name: "Export citation" });
  const exportStatus = page.getByRole("status", { name: "Citation export status" });

  await sourceInput.fill(software);
  await citationFormat.selectOption("csl-json");
  await citationButton.click();
  await expect(exportStatus).toHaveText("Citation generated.");
  assert.equal(await citationOutput.inputValue(), await fixture("software.csl.json"));
  await citationFormat.selectOption("endnote");
  await citationButton.click();
  await expect(exportStatus).toHaveText("Citation generated.");
  assert.equal(await citationOutput.inputValue(), await fixture("software.enw"));
  await expect(sourceInput).toHaveValue(software);
  await sourceInput.fill(await fixture("datacite.codemeta.json"));
  await citationFormat.selectOption("datacite");
  await citationButton.click();
  await expect(exportStatus).toHaveText("Citation generated.");
  assert.equal(await citationOutput.inputValue(), await fixture("software.datacite.xml"));
  await sourceInput.fill(software);

  await page.getByLabel("Dataset CodeMeta version").selectOption("4.0");
  await page.getByLabel("Dataset licence (optional)").fill("CC-BY-4.0");
  const createDataset = page.getByRole("button", { name: "Create dataset record" });
  await createDataset.click();
  await expect(page.getByRole("status", { name: "Dataset creation status" })).toHaveText("Dataset record generated.");
  const datasetOutput = await page.getByLabel("Dataset output").inputValue();
  const dataset = JSON.parse(datasetOutput);
  assert.equal(dataset["@context"], "https://w3id.org/codemeta/4.0");
  assert.equal(dataset["@type"], "https://schema.org/Dataset");
  assert.equal(dataset.name, "synthagree");
  assert.equal(dataset.license, "https://spdx.org/licenses/CC-BY-4.0");
  assert.deepEqual(dataset.author, JSON.parse(software).author);
  assert.equal(dataset.identifier, undefined);
  await expect(page.getByRole("list", { name: "Fields not copied to the dataset" })).toContainText(
    "identifier: the software identifier is not assumed to identify the dataset",
  );
  await expect(sourceInput).toHaveValue(software);

  await page.getByRole("button", { name: "Use dataset as source" }).click();
  await expect(sourceFormat).toHaveValue("dataset.codemeta.json");
  await expect(sourceInput).toHaveValue(datasetOutput);
  await expect(createDataset).toBeDisabled();
  await expect(citationFormat).toBeFocused();
  await citationFormat.selectOption("ris");
  await citationButton.click();
  await expect(exportStatus).toHaveText("Citation generated.");
  const generatedRis = (await fixture("software.ris"))
    .replace("TY  - COMP", "TY  - DATA")
    .replace(/^DO {2}- .+\n/m, "");
  assert.equal(await citationOutput.inputValue(), generatedRis);

  await sourceInput.fill(await fixture("dataset.codemeta.json"));
  await citationFormat.selectOption("csl-json");
  await citationButton.click();
  await expect(exportStatus).toHaveText("Citation generated.");
  assert.equal(await citationOutput.inputValue(), await fixture("dataset.csl.json"));
  await expect(page.getByRole("list", { name: "Citation export notes" })).toContainText("leaving out roles");
  await citationFormat.selectOption("apa");
  await citationButton.click();
  await expect(exportStatus).toHaveText("apa does not support citation kind 'dataset'");
  await expect(citationOutput).toHaveValue("");
  await expect(page.getByRole("list", { name: "Citation export notes" })).toBeHidden();

  const accessibility = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
  assert.deepEqual(accessibility.violations, []);

  assert.deepEqual(intercepted, [], "offline workflows must not attempt requests");
  assert.deepEqual(requests, [], "offline workflows must not attempt requests");
  assert.deepEqual(await page.evaluate(() => [localStorage.length, sessionStorage.length]), [0, 0]);
  console.log(
    `${engine.name()} ${browser.version()}: CFF edit is byte-preserving and idempotent; citation export and dataset creation pass offline`,
  );
} finally {
  await browser?.close();
  server.close();
}
