import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, relative, resolve } from "node:path";
import { buffer, text as streamText } from "node:stream/consumers";
import { fileURLToPath } from "node:url";
import { chromium, expect, firefox, webkit } from "@playwright/test";

const project = fileURLToPath(new URL("../../", import.meta.url));
const site = resolve(process.argv[2] ?? "experiments/rust-lint/target/site");
const pyodide = process.env.PYODIDE_DIR;
const privateName = "Local draft Zürich";
const batchOnly = process.env.BATCH_ONLY === "1";
const html = await readFile(join(site, "index.html"), "utf8");
const wasm = /<html\b[^>]*\sdata-wasm-lint[\s>]/.test(html);
const preview = /<html\b[^>]*\sdata-wasm-preview[\s>]/.test(html);
const mode = process.argv[3] ?? "preview";
assert.equal(preview ? "preview" : wasm ? "cutover" : "python", mode, "unexpected artifact mode");

const julia = 'name = "LensGauge"\nversion = "1.0.0"\nauthors = ["A. Example"]\n';
const exportRecord = JSON.stringify({
  "@context": "https://w3id.org/codemeta/4.0",
  "@type": "SoftwareSourceCode",
  name: privateName,
  author: [{ "@type": "Person", givenName: "Ada", name: "Lovelace Ada" }],
  version: "2.1.0",
  datePublished: "2025-01-02",
  license: "https://spdx.org/licenses/MIT",
  identifier: "https://doi.org/10.12345/lens-gauge",
  publisher: { "@type": "Organization", name: "Lens Laboratory" },
  codeRepository: "git+ssh://git@github.com/example/lens-gauge.git",
});
const exportFormats = ["csl-json", "bibtex", "ris", "endnote", "apa", "datacite", "jsonld"];
const expectedExports =
  !preview || batchOnly
    ? {}
    : JSON.parse(
        execFileSync(
          "uv",
          [
            "run",
            "--frozen",
            "--no-sync",
            "python",
            "-c",
            "import json, sys; from citesync.surface import run_local; files=json.load(sys.stdin); print(json.dumps({f:run_local('export', {'files':files, 'source':'codemeta.json', 'format':f}) for f in sys.argv[1:]}))",
            ...exportFormats,
            "cff",
          ],
          { cwd: project, encoding: "utf8", input: JSON.stringify({ "codemeta.json": exportRecord }) },
        ),
      );
const cases = [
  { label: "CFF 1.2.0 uses Wasm without Pyodide or uploads", cff: true },
  { label: "malformed CFF uses Python's diagnostic", cff: true, malformed: true },
  {
    label: "out-of-range CFF escape uses Python's diagnostic",
    cff: true,
    malformed: true,
    input: 'cff-version: 1.2.0\ntitle: "\\U00110000"\n',
  },
  { label: "CodeMeta 4.0 uses Wasm without Pyodide or uploads", version: "4.0" },
  { label: "CodeMeta 3.0 uses Wasm without Pyodide or uploads", version: "3.0" },
  { label: "CodeMeta 3.1 uses Wasm without Pyodide or uploads", version: "3.1" },
  { label: "CodeMeta 2.0 uses Wasm without Pyodide or uploads", version: "2.0" },
  { label: "malformed JSON uses Python's diagnostic", version: "4.0", malformed: true },
  {
    label: "a numeric context binding uses Python's exact diagnostic",
    filename: "codemeta.json",
    input: '{"@context":["https://w3id.org/codemeta/4.0",{"schema":{"@id":[1e-7]}}]}',
    summary: "1 warning in codemeta.json.",
    python: true,
  },
  {
    label: "a non-ASCII context version uses Python's diagnostic",
    version: "4.0",
    input: '{"@context":["https://w3id.org/codemeta/٤.٠","https://w3id.org/codemeta/4.0"]}',
    malformed: true,
  },
  { label: "a failed Wasm load falls back to the existing Python checker", version: "4.0", denyWasm: true },
  {
    label: "npm manifest lint uses Wasm without Pyodide",
    filename: "package.json",
    input: '{"name":"lensgrind","author":"A. Example"}',
    next: '{"name":"lensgrind","author":{"name":"A. Example"}}',
    summary: "No findings in package.json.",
  },
  {
    label: "RO-Crate lint uses Wasm without Pyodide",
    filename: "ro-crate-metadata.json",
    input: '{"@graph":[{"@id":"./","name":"Lens layouts"}]}',
    next: '{"@graph":[{"@id":"./","name":"Revised lens layouts"}]}',
    summary: "No findings in ro-crate-metadata.json.",
  },
  {
    label: "unusable dataset uses Python's diagnostic",
    filename: "ro-crate-metadata.json",
    input: '{"@graph":[]}',
    summary: "1 error in ro-crate-metadata.json.",
    malformed: true,
  },
  {
    label: "distribution licence omission uses Wasm without Pyodide",
    filename: "METADATA",
    input: "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.0\nLicense: Ask the author\n",
    next: "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.0\nLicense-Expression: MIT\n",
    summary: "1 warning in METADATA.",
  },
  ...["Project.toml", "JuliaProject.toml"].map((filename) => ({
    label: `${filename} uses Wasm without Pyodide`,
    filename,
    input: julia,
    next: julia.replace("1.0.0", "2.0.0"),
    summary: `No findings in ${filename}.`,
  })),
  {
    label: "Julia inline author tables stay on Python",
    filename: "Project.toml",
    input: 'authors = [{ name = "Lens Laboratory" }]\n',
    summary: "No findings in Project.toml.",
    python: true,
  },
  ...Object.entries({
    "_extension.yml": `title: ${privateName}\nversion: 1.0.0\n`,
    "_extension.yaml": `title: ${privateName}\nversion: 1.0.0\n`,
    DESCRIPTION: "Package: lensgauge\nVersion: 1.0.0\n",
    "pom.xml": `<project><modelVersion>4.0.0</modelVersion><name>${privateName}</name></project>`,
  }).map(([filename, input]) => ({
    label: `${filename} stays on Python`,
    filename,
    input,
    summary: `No findings in ${filename}.`,
    python: true,
  })),
].map((fixture) => ({
  ...fixture,
  filename: fixture.filename ?? (fixture.cff ? "CITATION.cff" : "codemeta.json"),
  input:
    fixture.input ??
    (fixture.cff && fixture.malformed
      ? "cff-version: 1.2.0\ntitle: ["
      : fixture.cff
        ? `cff-version: 1.2.0\nmessage: Cite this.\ntitle: ${privateName}\n`
        : fixture.malformed
          ? "{"
          : JSON.stringify({
              "@context": `https://w3id.org/codemeta/${fixture.version}`,
              name: privateName,
              "ex:Maßeinheit": "mm",
            })),
  summary:
    fixture.summary ??
    (fixture.cff && fixture.malformed
      ? "1 error in CITATION.cff."
      : fixture.cff
        ? "No findings in CITATION.cff."
        : fixture.malformed
          ? "1 error in codemeta.json."
          : fixture.version === "2.0"
            ? "No findings in codemeta.json."
            : "1 warning in codemeta.json."),
  selectFilename: Boolean(fixture.filename || fixture.malformed),
  python: Boolean(fixture.python || fixture.malformed || fixture.denyWasm),
}));
const engine = { chromium, firefox, webkit }[process.env.PLAYWRIGHT_BROWSER ?? "chromium"];
assert.ok(engine, "unknown browser");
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

const expected = new Map();
const tmp = await mkdtemp(join(tmpdir(), "citesync-wasm-playground-"));
try {
  for (const fixture of !preview || batchOnly ? [] : cases) {
    await writeFile(join(tmp, fixture.filename), fixture.input, "utf8");
    try {
      expected.set(
        fixture.label,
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
            fixture.filename,
            "--format",
            "jsonl",
          ],
          {
            cwd: tmp,
            encoding: "utf8",
          },
        ),
      );
    } catch (error) {
      // Malformed input intentionally exits with a finding.
      if (!fixture.malformed || error.status !== 1) throw error;
      expected.set(fixture.label, error.stdout);
    }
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
function pythonValidation(files, format) {
  return JSON.parse(
    execFileSync(
      "uv",
      [
        "run",
        "--frozen",
        "--no-sync",
        "python",
        "-c",
        "import json, sys; from citesync.surface import validate; print(json.dumps(validate(json.load(sys.stdin))))",
      ],
      { cwd: project, encoding: "utf8", input: JSON.stringify({ files, format }) },
    ),
  );
}
async function openDisclosure(section) {
  if ((await section.getAttribute("open")) === null) await section.locator(":scope > summary").click();
}
async function checkPages() {
  const name = "Lens Gauge cutover";
  const record = JSON.stringify({
    "@context": "https://w3id.org/codemeta/4.0",
    "@type": "SoftwareSourceCode",
    name,
    author: [{ "@type": "Person", givenName: "Ada", familyName: "Lovelace" }],
  });
  const expected = JSON.parse(
    execFileSync(
      "uv",
      [
        "run",
        "--frozen",
        "--no-sync",
        "python",
        "-c",
        "import json,sys; from citesync.surface import run_local; print(json.dumps(run_local('generate', json.load(sys.stdin))))",
      ],
      { cwd: project, encoding: "utf8", input: JSON.stringify({ filename: "codemeta.json", text: record, archive: true }) },
    ),
  );
  for (const denyWasm of wasm ? [false, true] : [false]) {
    const context = await browser.newContext();
    try {
      const requests = [];
      context.on("request", (request) => requests.push(request));
      if (denyWasm)
        await context.route(
          (url) => wasmBinary.test(url.pathname),
          (route) => route.abort(),
        );
      const page = await context.newPage();
      const start = performance.now();
      await page.goto(origin);
      await expect(page.getByRole("button", { name: "Generate citation files" })).toBeHidden();
      await page.locator("#input").fill(record);
      await page.locator("#input").press("Control+Enter");
      await expect(page.locator("#output")).toContainText(name, { timeout: 90000 });
      const elapsed = Math.round(performance.now() - start);
      assert.equal((await context.request.get(`${origin}/docs/index.html`)).status(), 200);
      await expect(page.locator("#findings-summary")).toHaveText("No findings in codemeta.json.");
      await openDisclosure(page.locator("#findings-pane"));
      const findings = page.waitForEvent("download");
      await page.getByRole("button", { name: "Download findings (.jsonl)" }).click();
      assert.equal(
        await streamText(await (await findings).createReadStream()),
        pythonValidation({ "codemeta.json": record }, "jsonl").jsonl,
      );
      const download = page.waitForEvent("download");
      await page.getByRole("button", { name: "Download file", exact: true }).click();
      const file = await download;
      assert.equal(await streamText(await file.createReadStream()), expected.files[file.suggestedFilename()]);
      const paths = requests.map((request) => {
        const url = new URL(request.url());
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        assert.ok(!url.pathname.includes("/api/"));
        assert.ok(!decodeURI(url.href).includes(name));
        return url.pathname;
      });
      assert.equal(
        paths.some((path) => wasmBinary.test(path)),
        wasm,
      );
      assert.equal(
        paths.some((path) => pythonRuntime.test(path)),
        !wasm || denyWasm,
      );
      const enginePaths = [...new Set(paths)].filter(
        (path) =>
          pythonRuntime.test(path) ||
          path.startsWith(mirrorPrefix) ||
          /\/(?:rust-lint-[^/]+\.mjs|citesync_rust\.js)$/.test(path) ||
          (!denyWasm && wasmBinary.test(path)),
      );
      const sizes = await Promise.all(
        enginePaths.map((path) =>
          stat(path.startsWith(mirrorPrefix) ? join(pyodide, path.slice(mirrorPrefix.length)) : join(site, path)),
        ),
      );
      const bytes = sizes.reduce((sum, file) => sum + file.size, 0);
      const measured = pyodide || (wasm && !denyWasm) ? `, ${bytes} uncompressed engine asset bytes from loopback` : "";
      console.log(
        `PASS: ${wasm ? (denyWasm ? "failed Wasm download → Pyodide" : "Wasm") : "Python-only rebuild"}: automatic Pages preview and exact download (${elapsed} ms${measured})`,
      );
      if (wasm && !denyWasm) {
        const cff = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lens Gauge\n";
        await page.locator("#input").fill(cff);
        await page.locator("#input").press("Control+Enter");
        await expect(page.locator("#findings-summary")).toHaveText("No findings in CITATION.cff.", { timeout: 90000 });
        assert.ok(requests.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
        await page.locator("#input").fill(record);
        await page.locator("#input").press("Control+Enter");
        await expect(page.locator("#output")).toContainText(name, { timeout: 90000 });
      }
      const archive = page.waitForEvent("download");
      await page.getByRole("button", { name: "Citation ZIP" }).click();
      const zip = await archive;
      assert.equal(zip.suggestedFilename(), "citesync-files.zip");
      assert.deepEqual(await buffer(await zip.createReadStream()), Buffer.from(expected.zip, "base64"));
    } finally {
      await context.close();
    }
  }
}

async function checkPreview() {
  if (!batchOnly) {
    const context = await browser.newContext();
    try {
      const requests = [];
      context.on("request", (request) => requests.push(request));
      await context.route(
        (url) => url.origin !== origin || /\/api\//.test(url.pathname),
        (route) => route.abort(),
      );
      const text = JSON.stringify({
        "@context": "https://w3id.org/codemeta/4.0",
        "@type": "SoftwareSourceCode",
        name: "lensgrind",
        version: "2.1.0",
        description: privateName,
        author: [
          {
            "@type": "Person",
            givenName: "Ada",
            familyName: "Lovelace",
            "@id": "https://orcid.org/0000-0002-1825-0097",
          },
        ],
      });
      const expected = JSON.parse(
        execFileSync(
          "uv",
          [
            "run",
            "--frozen",
            "--no-sync",
            "python",
            "-c",
            "import json, sys; from citesync.playground import generate; print(json.dumps(generate(json.load(sys.stdin))))",
          ],
          { cwd: project, encoding: "utf8", input: JSON.stringify({ filename: "codemeta.json", text }) },
        ),
      );
      const page = await context.newPage();
      await page.goto(origin);
      await page.locator("#source-format").selectOption("codemeta.json", { force: true });
      await page.locator("#input").fill(text);
      await expect(page.locator("#findings-summary")).toHaveText("No findings in codemeta.json.");
      await page.getByRole("button", { name: "Generate citation files" }).click();
      await expect(page.locator("#output")).toContainText("title: lensgrind", { timeout: 30000 });
      assert.equal(await page.locator("#output").textContent(), expected.files["CITATION.cff"]);
      assert.ok(!requests.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
      // Go offline once both Wasm assets are loaded. Subsequent requests stay in the local worker.
      await context.setOffline(true);
      for (const [filename, body] of Object.entries({ ...expected.files, ...expected.templates })) {
        await page.locator("#output-file").selectOption(filename, { force: true });
        assert.equal(await page.locator("#output").textContent(), body, filename);
      }
      const result = await page.evaluate(async (text) => {
        const main = document.querySelector('script[src$="/main.mjs"]').src;
        const { generateInWasm } = await import(new URL("./rust-lint-client.mjs", main));
        return generateInWasm({ filename: "codemeta.json", text, archive: false });
      }, text);
      assert.deepEqual(result, expected);
      await page.locator("#output-file").selectOption("CITATION.cff", { force: true });
      const [download] = await Promise.all([
        page.waitForEvent("download"),
        page.getByRole("button", { name: "Citation ZIP" }).click(),
      ]);
      assert.equal(download.suggestedFilename(), "citesync-files.zip");
      const contents = JSON.parse(
        execFileSync(
          "uv",
          [
            "run",
            "--frozen",
            "--no-sync",
            "python",
            "-c",
            "import io, json, sys, zipfile; z=zipfile.ZipFile(io.BytesIO(sys.stdin.buffer.read())); print(json.dumps([(n, z.read(n).decode()) for n in z.namelist()]))",
          ],
          { cwd: project, encoding: "utf8", input: await buffer(await download.createReadStream()) },
        ),
      );
      assert.deepEqual(contents, Object.entries(expected.files));
      const paths = requests.map((request) => {
        const url = new URL(request.url());
        assert.equal(url.origin, origin);
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        assert.ok(!decodeURI(url.href).includes(privateName));
        assert.ok(!url.pathname.includes("/api/"));
        return url.pathname;
      });
      assert.ok(paths.some((path) => path.endsWith("/writer/citesync_rust_bg.wasm")));
      assert.ok(!paths.some((path) => pythonRuntime.test(path)));
      console.log("PASS: Wasm generation, package templates and ZIP match Python without uploads or Pyodide");
    } finally {
      await context.close();
    }
  }
  if (!batchOnly) {
    const context = await browser.newContext();
    try {
      let fallback;
      let attempts = 0;
      await context.route("**/worker.mjs", (route) => {
        attempts++;
        fallback = route;
      });
      const page = await context.newPage();
      await page.goto(origin);
      const record = {
        "@context": "https://w3id.org/codemeta/4.0",
        "@type": "SoftwareSourceCode",
        name: "Supported replacement",
        author: [{ "@type": "Person", givenName: "Ada", familyName: "Lovelace" }],
      };
      const unsupported = JSON.stringify({ ...record, identifier: "https://doi.org/10.12345/lens-gauge" });
      await page.locator("#input").fill(unsupported);
      await page.getByRole("button", { name: "Generate citation files" }).click();
      await expect.poll(() => attempts).toBe(1);
      await page.locator("#input").fill(JSON.stringify(record));
      await page.locator("#input").press("Control+Enter");
      await fallback.abort();
      await expect(page.locator("#output")).toContainText("title: Supported replacement");
      await expect(page.locator("#download")).toBeEnabled();
      assert.equal(attempts, 1, "the newer supported draft must not restart Python");
      await page.locator("#input").fill(unsupported);
      await page.locator("#input").press("Control+Enter");
      await expect.poll(() => attempts).toBe(2);
      await fallback.abort();
      await expect(page.locator("#retry")).toBeVisible();
      await page.evaluate(
        (text) => {
          const input = document.querySelector("#input");
          input.value = text;
          input.dispatchEvent(new Event("input", { bubbles: true }));
          document.querySelector("#retry").click();
        },
        JSON.stringify({ ...record, name: "Supported retry" }),
      );
      await expect(page.locator("#output")).toContainText("title: Supported retry");
      await expect(page.locator("#download")).toBeEnabled();
      assert.equal(attempts, 2, "retrying a supported draft must not warm Python");
      console.log("PASS: A failed Python fallback cannot block a newer Wasm generation");
    } finally {
      await context.close();
    }
  }
  if (!batchOnly) {
    const rulesContext = await browser.newContext();
    try {
      const expected = JSON.parse(
        execFileSync(
          "uv",
          [
            "run",
            "--frozen",
            "--no-sync",
            "python",
            "-c",
            "import json; from citesync.surface import run_local; print(json.dumps([run_local('rules', {}), run_local('explain', {'rule':'version-mismatch'})]))",
          ],
          { cwd: project, encoding: "utf8" },
        ),
      );
      const requests = [];
      rulesContext.on("request", (request) => requests.push(request));
      const page = await rulesContext.newPage();
      await page.goto(origin);
      await openDisclosure(page.locator("#additional-workflows"));
      const rules = page.locator("#rules-workflow");
      await openDisclosure(rules);
      const preview = rules.getByRole("region", { name: "Rules output preview" });
      await rules.getByRole("button", { name: "List rules" }).click();
      await expect(preview).toContainText('"rules"', { timeout: 90000 });
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[0]);
      assert.ok(!requests.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
      assert.ok(requests.some((request) => wasmBinary.test(new URL(request.url()).pathname)));
      const loaded = requests.length;
      await rulesContext.setOffline(true);
      await rules.getByLabel("Rule ID").fill("version-mismatch");
      await rules.getByRole("button", { name: "Explain rule" }).click();
      await expect(preview).toContainText('"details"');
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[1]);
      await rules.getByLabel("Rule ID").fill("not-a-rule");
      await rules.getByRole("button", { name: "Explain rule" }).click();
      await expect(rules.getByRole("alert")).toHaveText("unknown rule; see the rule list");
      assert.equal(requests.length, loaded);
      console.log("PASS: Rules and explanations match Python, including unknown rules, without loading Pyodide");
    } finally {
      await rulesContext.close();
    }
    const planContext = await browser.newContext();
    try {
      const files = {
        "CITATION.cff": `cff-version: 1.2.0\nmessage: Cite this.\ntitle: ${privateName}\nversion: '2.0.0'\n`,
        "codemeta.json": JSON.stringify({
          "@context": "https://w3id.org/codemeta/4.0",
          "@type": "SoftwareSourceCode",
          name: privateName,
          version: "1.0.0",
        }),
      };
      const authorFiles = {
        "CITATION.cff": `${files["CITATION.cff"]}authors:\n  - given-names: Ada\n    family-names: Lovelace\n`,
        "codemeta.json": JSON.stringify(
          {
            ...JSON.parse(files["codemeta.json"]),
            author: [{ "@type": "Person", givenName: "Ada", familyName: "Byron" }],
          },
          null,
          2,
        ),
      };
      const config = "ignore = ['version-mismatch']\n";
      const initSource = {
        "codemeta.json": JSON.stringify({
          "@context": "https://w3id.org/codemeta/4.0",
          "@type": "SoftwareSourceCode",
          name: "Lens gauge",
          version: "2.0.0",
          author: [{ "@type": "Person", givenName: "Ada", familyName: "Lovelace" }],
        }),
      };
      const expected = JSON.parse(
        execFileSync(
          "uv",
          [
            "run",
            "--frozen",
            "--no-sync",
            "python",
            "-c",
            "import json,sys; from citesync.surface import run_local; files,config,init,authors=json.load(sys.stdin); print(json.dumps([run_local('check',{'files':files}), run_local('write',{'files':files}), run_local('check',{'files':files|{'citesync.toml':config}}), run_local('init',{'files':init,'source':'codemeta.json'}), run_local('check',{'files':authors})]))",
          ],
          { cwd: project, encoding: "utf8", input: JSON.stringify([files, config, initSource, authorFiles]) },
        ),
      );
      const requests = [];
      planContext.on("request", (request) => requests.push(request));
      const page = await planContext.newPage();
      await page.goto(origin);
      await openDisclosure(page.locator("#additional-workflows"));
      const repository = page.locator("#repository-workflow");
      await openDisclosure(repository);
      const input = repository.getByLabel("Add repository files");
      const run = repository.getByRole("button", { name: "Run repository operation" });
      const select = repository.getByLabel("Output file");
      const preview = repository.getByRole("region", { name: "Repository output preview" });
      const addFiles = (files) =>
        input.setInputFiles(
          Object.entries(files).map(([name, text]) => ({
            name,
            mimeType: "text/plain",
            buffer: Buffer.from(text),
          })),
        );
      await addFiles(files);
      await run.click();
      await expect(preview).toContainText('"version-mismatch"');
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[0]);
      assert.ok(!requests.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
      assert.ok(requests.some((request) => /\/writer\/citesync_rust_bg\.wasm$/.test(new URL(request.url()).pathname)));
      const loaded = requests.length;
      await planContext.setOffline(true);
      await repository.getByLabel("Operation").selectOption("write");
      await run.click();
      await expect(select).toHaveValue("citesync.patch");
      assert.equal(await preview.textContent(), expected[1].diff);
      await select.selectOption("repository-report.json");
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[1]);
      await select.selectOption("codemeta.json");
      const download = page.waitForEvent("download");
      await repository.getByRole("button", { name: "Download output" }).click();
      assert.equal(await streamText(await (await download).createReadStream()), expected[1].files["codemeta.json"]);

      const remove = (name) => repository.getByRole("button", { name: `Remove ${name} (file` }).click();
      await remove("CITATION.cff");
      await remove("codemeta.json");
      await addFiles(authorFiles);
      await repository.getByLabel("Operation").selectOption("check");
      await run.click();
      await expect(preview).toContainText('"author-mismatch"');
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[4]);
      assert.equal(requests.length, loaded);

      await remove("CITATION.cff");
      await remove("codemeta.json");
      await addFiles(initSource);
      await repository.getByText("Source, dataset and release tags", { exact: true }).click();
      const source = repository.getByLabel("Source path (optional)");
      await source.fill("codemeta.json");
      await repository.getByLabel("Operation").selectOption("init");
      await run.click();
      await expect(select).toHaveValue("citesync.patch");
      assert.equal(await preview.textContent(), expected[3].diff);
      await select.selectOption("repository-report.json");
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[3]);
      assert.equal(requests.length, loaded);

      await planContext.setOffline(false);
      await remove("codemeta.json");
      await addFiles({ ...files, "citesync.toml": config });
      await source.fill("");
      await select.selectOption("CITATION.cff");
      await repository.getByLabel("Operation").selectOption("check");
      await run.click();
      await expect(select).toHaveValue("repository-report.json", { timeout: 90000 });
      assert.deepEqual(JSON.parse(await preview.textContent()), expected[2]);
      assert.ok(requests.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
      for (const request of requests) {
        const url = new URL(request.url());
        assert.ok(url.origin === origin || (!pyodide && url.origin === "https://cdn.jsdelivr.net"));
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        assert.ok(!url.pathname.includes("/api/"));
        assert.ok(!decodeURI(url.href).includes(privateName));
      }
      console.log(
        "PASS: Repository check, write preview and CFF creation match Python offline, while project config still falls back",
      );
    } finally {
      await planContext.close();
    }
    const context = await browser.newContext();
    try {
      const requests = [];
      context.on("request", (request) => requests.push(request));
      const page = await context.newPage();
      await page.goto(origin);
      await openDisclosure(page.locator("#additional-workflows"));
      const repository = page.locator("#repository-workflow");
      await openDisclosure(repository);
      await repository.getByLabel("Add repository files").setInputFiles({
        name: "codemeta.json",
        mimeType: "application/json",
        buffer: Buffer.from(exportRecord),
      });
      await repository.getByLabel("Operation").selectOption("export");
      await repository.getByText("Source, dataset and release tags", { exact: true }).click();
      await repository.getByLabel("Source path (optional)").fill("codemeta.json");
      const preview = repository.getByRole("region", { name: "Repository output preview" });
      const choose = repository.getByLabel("Output file");
      const fileNames = [
        "citation.csl.json",
        "citation.bib",
        "citation.ris",
        "citation.enw",
        "citation.apa.txt",
        "citation.datacite.xml",
        "schema.jsonld",
      ];
      for (const [index, format] of exportFormats.entries()) {
        await repository.getByLabel("Export format").selectOption(format);
        await repository.getByRole("button", { name: "Run repository operation" }).click();
        await expect(repository.getByRole("status")).toHaveText("Output ready.", { timeout: 90000 });
        await choose.selectOption("repository-report.json");
        assert.deepEqual(JSON.parse(await preview.textContent()), expectedExports[format]);
        await choose.selectOption(fileNames[index]);
        const download = page.waitForEvent("download");
        await repository.getByRole("button", { name: "Download output" }).click();
        assert.equal(await streamText(await (await download).createReadStream()), expectedExports[format].text);
        if (index === 0) {
          assert.ok(!requests.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
          assert.ok(
            requests.some((request) => /\/writer\/citesync_rust_bg\.wasm$/.test(new URL(request.url()).pathname)),
          );
          await context.setOffline(true);
        }
      }
      for (const request of requests) {
        const url = new URL(request.url());
        assert.equal(url.origin, origin);
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        assert.ok(!url.pathname.includes("/api/"));
        assert.ok(!decodeURI(url.href).includes(privateName));
      }
      console.log("PASS: Seven repository citation exports match Python downloads and work offline after Wasm loads");
      await context.setOffline(false);
      const requestCount = requests.length;
      await repository.getByLabel("Export format").selectOption("cff");
      await repository.getByRole("button", { name: "Run repository operation" }).click();
      await expect(repository.getByLabel("Output file")).toHaveValue("CITATION.cff", { timeout: 90000 });
      await repository.getByLabel("Output file").selectOption("repository-report.json");
      assert.deepEqual(JSON.parse(await preview.textContent()), expectedExports.cff);
      const fallback = requests.slice(requestCount);
      assert.ok(fallback.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
      for (const request of fallback) {
        const url = new URL(request.url());
        assert.ok(url.origin === origin || (!pyodide && url.origin === "https://cdn.jsdelivr.net"));
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        assert.ok(!url.pathname.includes("/api/"));
        assert.ok(!decodeURI(url.href).includes(privateName));
      }
      console.log("PASS: Repository export falls back to Python for an unsupported format");
    } finally {
      await context.close();
    }
  }
  for (const { label, input, summary, filename, cff, version, denyWasm, python, selectFilename, next } of batchOnly
    ? []
    : cases) {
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
      if (selectFilename) await page.locator("#source-format").selectOption(filename, { force: true });
      await page.locator("#input").fill(input);
      await page.locator("#input").press("Control+Enter");
      await expect(page.locator("#findings-summary")).toHaveText(summary, { timeout: 90000 });
      await openDisclosure(page.locator("#findings-pane"));
      const download = page.waitForEvent("download");
      await page.getByRole("button", { name: "Download findings (.jsonl)" }).click();
      assert.equal(await streamText(await (await download).createReadStream()), expected.get(label), label);

      const paths = requests.map((request) => {
        const url = new URL(request.url());
        assert.equal(request.method(), "GET", label);
        assert.equal(request.postData(), null, label);
        assert.ok(!url.pathname.includes("/api/"), label);
        assert.ok(!decodeURI(url.href).includes(privateName), label);
        assert.ok(
          url.origin === origin || (python && !pyodide && url.origin === "https://cdn.jsdelivr.net"),
          `${label}: unexpected request to ${url.href}`,
        );
        return url.pathname;
      });
      const usedPython = paths.some((path) => pythonRuntime.test(path));
      assert.ok(
        paths.some((path) => rustWorker.test(path)),
        label,
      );
      assert.ok(
        paths.some((path) => wasmBinary.test(path)),
        label,
      );
      assert.equal(usedPython, python, label);
      if (denyWasm) assert.ok(denied > 0, label);
      if (!usedPython) {
        assert.equal(
          paths.some((path) => path.includes("/writer/")),
          filename !== "codemeta.json",
          "CodeMeta does not need the writer build",
        );
        assert.ok(
          paths.every((path) => path === "/" || (!path.startsWith(mirrorPrefix) && extname(path) in mime)),
          label,
        );
        const requestCount = requests.length;
        await context.setOffline(true);
        await page.locator("#file-picker").setInputFiles({
          name: filename,
          mimeType: cff ? "text/plain" : "application/json",
          buffer: Buffer.from(
            next ??
              (cff
                ? input.replace(privateName, "Revised local title")
                : JSON.stringify({
                    "@context": "https://w3id.org/codemeta/4.0",
                    "@type": "SoftwareSourceCode",
                    name: privateName,
                    identifier: "https://doi.org/10.12345/lens-gauge",
                    author: [{ "@type": "Person", givenName: "Ada", familyName: "Lovelace" }],
                  })),
          ),
        });
        await page.getByRole("button", { name: "Discard edits" }).click();
        await expect(page.locator("#findings-summary")).toHaveText(`No findings in ${filename}.`);
        assert.equal(requests.length, requestCount, "opening a file after Wasm loads requires no network requests");
        assert.deepEqual(await page.evaluate(() => [localStorage.length, sessionStorage.length]), [0, 0]);
        if (version === "4.0") {
          await context.setOffline(false);
          await page.getByRole("button", { name: "Generate citation files" }).click();
          await expect(page.locator("#output")).toContainText(privateName, { timeout: 90000 });
          const conversion = requests.slice(requestCount);
          assert.ok(conversion.some((request) => pythonRuntime.test(new URL(request.url()).pathname)));
          for (const request of conversion) {
            const url = new URL(request.url());
            assert.equal(request.method(), "GET");
            assert.equal(request.postData(), null);
            assert.ok(!url.pathname.includes("/api/"));
            assert.ok(!decodeURI(url.href).includes(privateName));
            assert.ok(url.origin === origin || (!pyodide && url.origin === "https://cdn.jsdelivr.net"));
          }
          console.log("PASS: Citation generation starts Python on demand, without uploading the file");
        }
      }
      console.log(`PASS: ${label}`);
    } finally {
      await context.close();
    }
  }
  for (const [label, extras] of [
    ["CodeMeta", {}],
    ["CFF and CodeMeta", { "CITATION.cff": `cff-version: 1.2.0\ntitle: ${privateName}\n` }],
    [
      "CodeMeta, package, dataset, distribution and Julia metadata",
      {
        "package.json": '{"name":"lens-gauge"}',
        "ro-crate-metadata.json": '{"@graph":[{"@id":"./"}]}',
        METADATA: "Metadata-Version: 2.6\nName: lens-gauge\nVersion: 1.0\nLicense: Ask the author\n",
        "JuliaProject.toml": julia,
      },
    ],
  ]) {
    const context = await browser.newContext();
    try {
      const requests = [];
      context.on("request", (request) => requests.push(request));
      await context.route(
        (url) => url.origin !== origin || /\/api\//.test(url.pathname),
        (route) => route.abort(),
      );
      const page = await context.newPage();
      await page.goto(origin);
      await openDisclosure(page.locator("#additional-workflows"));
      const batch = page.locator("#validate-workflow");
      await openDisclosure(batch);
      await batch.getByText("Paste another document").click();

      const document = (fields) => JSON.stringify({ "@context": "https://w3id.org/codemeta/4.0", ...fields });
      const files = {
        "dataset.codemeta.json": document({ "@type": "Dataset", name: privateName, "ex:Maßeinheit": "mm" }),
        ...extras,
      };
      const reportFiles = { ...files, "nested/codemeta.json": document({ author: 1 }) };
      await batch.getByLabel("Metadata files").setInputFiles(
        Object.entries(files).map(([name, text]) => ({
          name,
          mimeType: name.endsWith(".json") ? "application/json" : "text/plain",
          buffer: Buffer.from(text),
        })),
      );
      await batch.getByLabel("Filename").fill("nested/codemeta.json");
      await batch.getByLabel("Metadata text").fill(reportFiles["nested/codemeta.json"]);
      const preview = batch.getByRole("region", { name: "Batch validation output preview" });
      for (const format of ["jsonl", "json"]) {
        const expected = pythonValidation(reportFiles, format);
        await batch.getByLabel("Report format").selectOption(format);
        await batch.getByRole("button", { name: "Validate local files" }).click();
        await expect(batch.getByLabel("Output file")).toHaveValue(`validation.${format}`);
        const actual = await preview.textContent();
        if (format === "jsonl") {
          assert.equal(actual, expected.jsonl, "batch JSONL must match the Python bytes");
          await context.setOffline(true);
        } else {
          assert.deepEqual(JSON.parse(actual), expected);
        }
      }
      const paths = requests.map((request) => {
        const url = new URL(request.url());
        assert.equal(url.origin, origin);
        assert.equal(request.method(), "GET");
        assert.equal(request.postData(), null);
        assert.ok(!decodeURI(url.href).includes(privateName));
        assert.ok(!url.pathname.includes("/api/"));
        return url.pathname;
      });
      assert.ok(paths.some((path) => wasmBinary.test(path)));
      assert.ok(!paths.some((path) => pythonRuntime.test(path)));
      assert.equal(
        paths.some((path) => path.includes("/writer/")),
        Object.keys(extras).length > 0,
      );
      console.log(`PASS: Batch ${label} JSON/JSONL matches Python and runs offline after Wasm loads`);
    } finally {
      await context.close();
    }
  }
  if (!batchOnly) {
    const mixed = await browser.newContext();
    try {
      const requests = [];
      mixed.on("request", (request) => requests.push(request));
      const page = await mixed.newPage();
      await page.goto(origin);
      await openDisclosure(page.locator("#additional-workflows"));
      const batch = page.locator("#validate-workflow");
      await openDisclosure(batch);
      const files = {
        "CITATION.cff": "cff-version: 1.2.0\ntitle: Lens gauge\n",
        "codemeta.json": JSON.stringify({ "@context": "https://w3id.org/codemeta/4.0", name: privateName }),
        "package.json": '{"author":[]}',
      };
      for (const [label, batchFiles] of [
        ["unreadable member", files],
        [
          "R, Maven and Quarto",
          {
            "codemeta.json": files["codemeta.json"],
            DESCRIPTION: "Package: lensgauge\nVersion: 1.0.0\n",
            "pom.xml": "<project><name>Lens gauge</name></project>",
            "_extension.yml": "title: Lens gauge\nversion: 1.0.0\n",
            "_extension.yaml": "title: Lens gauge\nversion: 1.0.0\n",
          },
        ],
      ]) {
        const expected = pythonValidation(batchFiles, "jsonl").jsonl;
        await batch.getByLabel("Metadata files").setInputFiles(
          Object.entries(batchFiles).map(([name, text]) => ({
            name,
            mimeType: name.endsWith(".json") ? "application/json" : "text/plain",
            buffer: Buffer.from(text),
          })),
        );
        await batch.getByLabel("Report format").selectOption("jsonl");
        const preview = batch.getByRole("region", { name: "Batch validation output preview" });
        await batch.getByRole("button", { name: "Validate local files" }).click();
        await expect(preview).toContainText('"file": "codemeta.json"', { timeout: 90000 });
        await expect.poll(() => preview.textContent(), { timeout: 90000 }).toBe(expected);
        console.log(`PASS: Whole batch with ${label} matches offline Python bytes`);
        await mixed.setOffline(true);
      }
      const paths = requests.map((request) => {
        const url = new URL(request.url());
        assert.ok(!url.pathname.includes("/api/"));
        assert.ok(!decodeURI(url.href).includes(privateName));
        assert.equal(request.postData(), null);
        return url.pathname;
      });
      assert.ok(paths.some((path) => pythonRuntime.test(path)));
      assert.ok(paths.some((path) => rustWorker.test(path)));
    } finally {
      await mixed.close();
    }
  }
}

let browser;
try {
  browser = process.env.PW_TEST_CONNECT_WS_ENDPOINT
    ? await engine.connect(process.env.PW_TEST_CONNECT_WS_ENDPOINT)
    : await engine.launch({ executablePath: engine === chromium ? process.env.CHROME_PATH : undefined });
  if (preview) await checkPreview();
  else await checkPages();
} finally {
  await browser?.close();
  server.close();
}
