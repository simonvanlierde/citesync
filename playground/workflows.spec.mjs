import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { openDisclosure, openTool } from "./disclosure-test.mjs";

const file = (name, text) => ({ name, mimeType: "text/plain", buffer: Buffer.from(text) });
const cff =
  "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lens Toolkit\nversion: 1.0.0\nauthors:\n  - given-names: Antonie\n    family-names: van Leeuwenhoek\n";
const codemeta =
  '{"@context":"https://w3id.org/codemeta/3.0","name":"Old Toolkit","version":"0.9.0","author":[{"givenName":"Antonie","familyName":"van Leeuwenhoek"}],"identifier":"https://doi.org/10.12345/example","publisher":{"@type":"Organization","name":"Example Press"},"datePublished":"2026-01-01"}\n';
const identifier = "10.12345/Example";
const hash = (data) => createHash("sha256").update(data).digest("hex");
const response = Buffer.from(
  JSON.stringify({ message: { DOI: identifier, title: ["Lens calibration"], type: "journal-article" } }),
);
const capture = {
  manifest: {
    schema_version: 1,
    mapping_sha256: hash(readFileSync(new URL("../src/citesync/mapping-local.json", import.meta.url))),
    responses: [
      {
        provider: "crossref",
        url: "https://api.crossref.org/works/10.12345%2FExample",
        status: 200,
        retrieved_at: "2026-01-01T00:00:00+00:00",
        sha256: hash(response),
        file: "response-1.bin",
      },
    ],
  },
  files: { "response-1.bin": response.toString("base64") },
};

function workflow(page, name) {
  const section = page.locator(`#${name}-workflow`);
  return {
    section,
    preview: section.getByRole("region", { name: /output preview/i }),
    output: section.getByLabel("Output file"),
    alert: section.locator(".workflow-error"),
  };
}

test("local batch validation, repository previews, and rules do not call the API", async ({ page }) => {
  const calls = [];
  page.on("request", (request) => {
    if (request.url().includes("/api/v1/")) calls.push(request.url());
  });
  await page.goto("/");
  const validate = workflow(page, "validate");
  await openTool(validate.section);
  await validate.section
    .getByLabel("Metadata files")
    .setInputFiles([file("CITATION.cff", cff), file("codemeta.json", codemeta)]);
  await validate.section.getByLabel("Report format").selectOption("jsonl");
  await validate.section.getByRole("button", { name: "Validate local files" }).click();
  await expect(validate.preview).toContainText('"file":"CITATION.cff"', { timeout: 90000 });
  await expect(validate.preview).toContainText('"file":"codemeta.json"');

  const repository = workflow(page, "repository");
  await openTool(repository.section);
  await repository.section
    .getByLabel("Add repository files")
    .setInputFiles([
      file("CITATION.cff", cff),
      file("citesync.toml", 'source = "CITATION.cff"\n'),
      file("unused.txt", "unused"),
    ]);
  await repository.section.getByLabel("Add repository files").setInputFiles(file("codemeta.json", codemeta));
  await repository.section.getByRole("button", { name: "Remove unused.txt" }).click();
  await expect(repository.section.getByLabel("Path for unused.txt")).toHaveCount(0);
  await repository.section.getByLabel("Add repository files").setInputFiles(file("codemeta.json", codemeta));
  const paths = repository.section.getByLabel("Path for codemeta.json");
  await paths.first().fill("nested/codemeta.json");
  await paths.last().fill("other/codemeta.json");
  await repository.section.getByRole("button", { name: /Remove other\/codemeta\.json/ }).click();
  await expect(paths).toHaveCount(1);
  const run = repository.section.getByRole("button", { name: "Run repository operation" });
  await repository.section.getByLabel("Operation").selectOption("check");
  await run.click();
  await expect(repository.preview).toContainText('"rule": "name-mismatch"');
  await repository.section.getByLabel("Operation").selectOption("init");
  await run.click();
  await expect(repository.alert).toContainText("CITATION.cff already exists");
  await expect(repository.preview).toContainText('"rule": "name-mismatch"');
  await repository.section.getByLabel("Operation").selectOption("export");
  await repository.section.getByLabel("Export format").selectOption("ris");
  await run.click();
  await expect(repository.output).toHaveValue("citation.ris");
  await expect(repository.preview).toContainText("Lens Toolkit");
  await repository.section.getByLabel("Operation").selectOption("write");
  await run.click();
  await expect(repository.alert).toContainText("explicit [managed]");
  await repository.section.getByRole("button", { name: /Remove citesync\.toml/ }).click();
  await repository.section
    .getByLabel("Add repository files")
    .setInputFiles(
      file("citesync.toml", 'source = "CITATION.cff"\n[managed]\n"nested/codemeta.json" = "codemeta-3.0"\n'),
    );
  await run.click();
  await repository.output.selectOption("nested/codemeta.json");
  await expect(repository.preview).toContainText("Lens Toolkit");
  const download = page.waitForEvent("download");
  await repository.section.getByRole("button", { name: "Download output" }).click();
  expect((await download).suggestedFilename()).toBe("codemeta.json");

  const rules = workflow(page, "rules");
  await openTool(rules.section);
  await rules.section.getByRole("button", { name: "List rules" }).click();
  await expect(rules.preview).toContainText('"rules": [');
  await rules.section.getByLabel("Rule ID").fill("name-mismatch");
  await rules.section.getByLabel("Rule ID").press("Enter");
  await expect(rules.preview).toContainText('"rule": "name-mismatch"');
  await expect(rules.preview).not.toContainText('"rules": [');
  await rules.section.getByLabel("Rule ID").fill("not-a-rule");
  await rules.section.getByLabel("Rule ID").press("Enter");
  await expect(rules.alert).toContainText("Unknown rule");
  await expect(rules.preview).toContainText('"rule": "name-mismatch"');
  expect(calls).toEqual([]);
  await page.setViewportSize({ width: 320, height: 900 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
  expect((await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze()).violations).toEqual([]);
});

test("SARIF encodes pasted paths and matches the API report", async ({ page }) => {
  await page.goto("/");
  const validate = workflow(page, "validate");
  await openTool(validate.section);
  await openDisclosure(validate.section.locator(".field-help"));
  await validate.section.getByLabel("Filename").fill("draft#2/codemeta.json");
  await validate.section.getByLabel("Metadata text").fill('{"unknownField":"example"}');
  await validate.section.getByLabel("Report format").selectOption("sarif");
  await validate.section.getByRole("button", { name: "Validate local files" }).click();
  await expect(validate.preview).toContainText('"uri": "draft%232/codemeta.json"');
  await expect(validate.preview).toContainText('"columnKind": "unicodeCodePoints"');
  await expect(validate.preview).toContainText('"defaultConfiguration": {');
  await expect(validate.preview).toContainText('"shortDescription": {');
});

test("only explicit public inputs go to the corresponding API endpoints", async ({ page }) => {
  await page.addInitScript(() => {
    const stringify = JSON.stringify;
    window.prettyPrintedCaptures = 0;
    JSON.stringify = (value, replacer, space) => {
      if (space && (value?.manifest || value?.capture?.manifest)) window.prettyPrintedCaptures++;
      return stringify(value, replacer, space);
    };
  });
  await page.route("**/citesync_wasm_bg.wasm", (route) => route.abort());
  await page.route("**/api/v1/source?*", (route) => {
    const request = route.request();
    expect(request.method()).toBe("GET");
    expect(Object.fromEntries(new URL(request.url()).searchParams)).toEqual({
      url: "https://example.org/citation",
    });
    return route.fulfill({ json: { filename: "CITATION.cff", text: cff } });
  });
  await page.route("**/api/v1/cite", (route) => {
    expect(route.request().postDataJSON()).toEqual({ identifier, format: "bibtex", preferred: false, capture: true });
    return route.fulfill({ json: { citation: { format: "bibtex", text: "Lens calibration" }, capture } });
  });
  await page.goto("/");
  await page.locator("#source-more > summary").click();
  await page.locator("#fetch-source > summary").click();
  await page.locator("#address").fill("http://example.org/citation");
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  await expect(page.locator("#validate-message")).toContainText("starting with https://");
  await page.locator("#address").fill("https://example.org/citation");
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  await expect(page.locator("#input")).toHaveValue(cff);
  const cite = workflow(page, "cite");
  await openTool(cite.section);
  await cite.section.getByLabel("Public identifier").fill(identifier);
  await cite.section.getByLabel("Include source responses").check();
  await cite.section.getByRole("button", { name: "Get citation" }).click();
  await expect(cite.preview).toHaveText("Lens calibration");
  expect(await page.evaluate(() => window.prettyPrintedCaptures)).toBe(0);
  await cite.output.selectOption("citation-capture.json");
  await expect(cite.preview).toContainText("response-1.bin");
  expect(await page.evaluate(() => window.prettyPrintedCaptures)).toBe(1);
});

test("a large capture preview is cut and the download keeps the whole file", async ({ page }) => {
  const large = { ...capture, files: { ...capture.files, "response-2.bin": "A".repeat(400 * 1024) } };
  await page.route("**/api/v1/cite", (route) =>
    route.fulfill({ json: { citation: { format: "bibtex", text: "Lens calibration" }, capture: large } }),
  );
  await page.goto("/");
  const cite = workflow(page, "cite");
  await openTool(cite.section);
  await cite.section.getByLabel("Public identifier").fill(identifier);
  await cite.section.getByLabel("Include source responses").check();
  await cite.section.getByRole("button", { name: "Get citation" }).click();
  await expect(cite.preview).toHaveText("Lens calibration");
  await expect(cite.section.getByRole("button", { name: "Show all" })).toBeHidden();
  await cite.output.selectOption("citation-capture.json");
  const whole = `${JSON.stringify(large, null, 2)}\n`;
  expect((await cite.preview.textContent()).length).toBeLessThan(whole.length);
  const download = page.waitForEvent("download");
  await cite.section.getByRole("button", { name: "Download output" }).click();
  expect(readFileSync(await (await download).path(), "utf8")).toBe(whole);
  await cite.section.getByRole("button", { name: "Show all" }).click();
  await expect(cite.section.getByRole("button", { name: "Show all" })).toBeHidden();
  await expect(cite.preview).toBeFocused();
  expect(await cite.preview.textContent()).toBe(whole);
});

test("batch alerts repeat and keep the previous report on invalid input", async ({ page }) => {
  await page.goto("/");
  const validate = workflow(page, "validate");
  await openTool(validate.section);
  const files = validate.section.getByLabel("Metadata files");
  const run = validate.section.getByRole("button", { name: "Validate local files" });
  await files.setInputFiles(file("CITATION.cff", cff));
  await run.click();
  await expect(validate.preview).toContainText('"files": 1', { timeout: 90000 });
  await files.setInputFiles([]);
  await run.click();
  await expect(validate.alert).toHaveText("Choose at least one file.");
  await expect(validate.preview).toContainText('"files": 1');
  // The page's one live region reads the repeated error out again.
  const announcer = page.locator("#announcer");
  await expect(announcer).toHaveText("Choose at least one file.");
  for (const element of [validate.alert, announcer]) {
    await element.evaluate((element) => {
      element.dataset.seen = "";
      new MutationObserver(() => {
        element.dataset.seen += `${element.textContent}\n`;
      }).observe(element, { childList: true });
    });
  }
  await run.click();
  await expect(validate.alert).toHaveAttribute("data-seen", "\nChoose at least one file.\n");
  await expect(announcer).toHaveAttribute("data-seen", "Choose at least one file.\n");
  await expect(validate.preview).toContainText('"files": 1');
});

test("local workflows check file sizes before reading and report citation network failures", async ({ page }) => {
  await page.route("**/citesync_wasm_bg.wasm", (route) => route.abort());
  await page.route("**/api/v1/cite", (route) => route.abort());
  await page.addInitScript(() => {
    const size = Object.getOwnPropertyDescriptor(Blob.prototype, "size").get;
    Object.defineProperty(File.prototype, "size", {
      get() {
        if (this.name.startsWith("big-file")) return 1_000_001;
        if (this.name.startsWith("full-file")) return 1_000_000;
        return size.call(this);
      },
    });
    File.prototype.arrayBuffer = File.prototype.text = () => {
      throw new Error("This file must not be read.");
    };
  });
  await page.goto("/");
  const validate = workflow(page, "validate");
  await openTool(validate.section);
  const files = validate.section.getByLabel("Metadata files");
  const run = validate.section.getByRole("button", { name: "Validate local files" });
  await files.setInputFiles(file("big-file.cff", ""));
  await run.click();
  await expect(validate.alert).toContainText("larger than 1 MB");
  await files.setInputFiles(Array.from({ length: 17 }, (_, index) => file(`full-file-${index}.cff`, "")));
  await run.click();
  await expect(validate.alert).toContainText("no more than 16 MB");
  const cite = workflow(page, "cite");
  await openTool(cite.section);
  await cite.section.getByLabel("Public identifier").fill(identifier);
  await cite.section.getByRole("button", { name: "Get citation" }).click();
  await expect(cite.alert).toHaveText(/citesync API.*try again/);
});

test("a timed-out transfer replaces its worker and the next request can finish", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(() => {
    window.terminatedWorkers = 0;
    let nextWorker = 0;
    window.Worker = class {
      number = ++nextWorker;
      postMessage(data) {
        if (data.type === "warmup") {
          queueMicrotask(() => this.onmessage({ data: { type: "ready", version: "test" } }));
        } else if (data.operation !== "rules") {
          queueMicrotask(() =>
            this.onmessage({ data: { id: data.id, type: "input-error", error: "No preview in this fixture." } }),
          );
        } else if (this.number > 1) {
          queueMicrotask(() => this.onmessage({ data: { id: data.id, type: "result", result: { rules: [] } } }));
        }
      }
      terminate() {
        window.terminatedWorkers++;
      }
    };
  });
  await page.goto("/");
  const rules = workflow(page, "rules");
  await openTool(rules.section);
  const run = rules.section.getByRole("button", { name: "List rules" });
  await run.click();
  await expect(rules.section.locator(".workflow-status")).toHaveText("Working…");
  await page.clock.fastForward(90000);
  await page.clock.runFor(60);
  expect(await page.evaluate(() => window.terminatedWorkers)).toBe(1);
  await expect(rules.alert).toContainText("timed out");
  await run.click();
  await expect(rules.preview).toContainText('"rules": []');
  await expect(page.locator("#retry")).toBeVisible();
});

test("citation checkboxes and long repository paths fit on mobile", async ({ page }) => {
  await page.goto("/");
  const cite = workflow(page, "cite");
  await openTool(cite.section);
  for (const width of [1440, 320]) {
    await page.setViewportSize({ width, height: 900 });
    for (const checkbox of await cite.section.getByRole("checkbox").all()) {
      expect((await checkbox.boundingBox()).width).toBeLessThanOrEqual(24);
      // 43.99 allows Firefox sub-pixel layout, which reports 43.99993896484375 for a 44 px row.
      expect((await checkbox.locator("..").boundingBox()).height).toBeGreaterThanOrEqual(43.99);
    }
  }
  const repository = workflow(page, "repository");
  await openTool(repository.section);
  const long = `${"long-folder/".repeat(10)}codemeta.json`;
  await repository.section
    .getByLabel("Add repository files")
    .setInputFiles([
      file("CITATION.cff", cff),
      file("citesync.toml", `source = "CITATION.cff"\n[managed]\n"${long}" = "codemeta-3.0"\n`),
      file("codemeta.json", codemeta),
    ]);
  await repository.section.getByLabel("Path for codemeta.json").fill(long);
  await repository.section.getByLabel("Operation").selectOption("write");
  await repository.section.getByRole("button", { name: "Run repository operation" }).click();
  await repository.output.selectOption(long, { timeout: 90000 });
  await expect(repository.preview).toContainText("Lens Toolkit");
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
  const button = await repository.section.getByRole("button", { name: "Download output" }).boundingBox();
  expect(button.y + button.height).toBeLessThanOrEqual((await repository.preview.boundingBox()).y);
});

test("the status slot mirrors the open tool's status and Convert restores its own", async ({ page }) => {
  await page.route("**/api/v1/cite", (route) =>
    route.fulfill({ status: 503, contentType: "text/plain", body: "down" }),
  );
  await page.goto("/");
  const word = page.locator("#status-word");
  const detail = page.locator("#status-detail");
  await expect(word).toHaveText("Example");
  const converter = await detail.textContent();
  const announcer = page.locator("#announcer");
  await expect(announcer).toContainText("Example.");
  await announcer.evaluate((element) => {
    element.dataset.count = "0";
    new MutationObserver(() => {
      element.dataset.count = String(Number(element.dataset.count) + 1);
    }).observe(element, { childList: true, characterData: true, subtree: true });
  });
  const mirrors = async (id, tone, expectedWord) => {
    const panel = page.locator(`#${id}`);
    await openTool(panel);
    const own = panel.locator(".workflow-error:not(:empty), .workflow-status:not(:empty), #lookup-status:not(:empty)");
    await expect(own).toHaveCount(1);
    await expect(page.locator("#status-slot")).toHaveAttribute("data-tone", tone);
    await expect(word).toHaveText(expectedWord);
    await expect(detail).toHaveText((await own.textContent()).trim());
  };
  const empty = async (id) => {
    await openTool(page.locator(`#${id}`));
    await expect(word).toHaveText("Ready");
    await expect(detail).toHaveText("Nothing to show yet.");
  };

  await empty("validate-workflow");
  await page.locator("#validate-workflow").getByRole("button", { name: "Validate local files" }).click();
  await mirrors("validate-workflow", "error", "Error");

  await empty("repository-workflow");
  await page.locator("#repository-workflow").getByRole("button", { name: "Run repository operation" }).click();
  await mirrors("repository-workflow", "error", "Error");

  await openTool(page.locator("#cite-workflow"));
  await page.locator("#cite-identifier").fill(identifier);
  await page.locator("#cite-workflow form button[type=submit]").click();
  await mirrors("cite-workflow", "error", "Error");

  await openTool(page.locator("#field-lookup"));
  await page.getByRole("searchbox", { name: "Find a field" }).fill("title");
  await mirrors("field-lookup", "ok", "Done");

  await openTool(page.locator("#rules-workflow"));
  await page.locator("#list-rules").click();
  await mirrors("rules-workflow", "ok", "Done");

  const convert = page.locator('[role="tab"][aria-controls="panel-convert"]');
  await convert.press("Enter");
  await expect(word).toHaveText("Example");
  await expect(detail).toHaveText(converter);
  // Switching tabs and mirroring never reach the live region; only the tools' own messages do.
  const tools = Number(await announcer.getAttribute("data-count"));
  await openTool(page.locator("#validate-workflow"));
  await convert.press("Enter");
  await expect(word).toHaveText("Example");
  expect(Number(await announcer.getAttribute("data-count"))).toBe(tools);
});
