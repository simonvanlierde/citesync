import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

const address = "https://example.org/records/rain-gauge.json";
const clean = '{\n  "@context": "https://w3id.org/codemeta/3.0",\n  "name": "Rain Gauge Reader"\n}\n';

async function accessible(page) {
  expect((await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze()).violations).toEqual([]);
}
function envelope(findings) {
  return {
    schema_version: 1,
    tool: { name: "citesync", version: "0.9.0" },
    errors: [],
    summary: { files: 1, errors: 0, warnings: findings.length, info: 0 },
    findings,
  };
}
const foreign = {
  rule: "foreign-term",
  severity: "warning",
  file: address,
  term: "ex:gaugeModel",
  message: "not a CodeMeta 3.0 term; from another context",
  help: "Check the key is meant to come from that context, or use the CodeMeta term.",
  url: "https://simonvanlierde.com/citesync/docs/rules/#foreign-term",
  line: null,
  column: null,
};

test("the workspace mode tabs follow the keyboard pattern and keep the file draft", async ({ page }) => {
  await page.goto("/");
  await page.locator("#input").fill("[project]\n");
  await page.locator("#generate-tab").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#validate-tab")).toBeFocused();
  await expect(page.locator("#file-panel")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator("#validate-panel")).toBeVisible();
  await expect(page.locator("#validate-tab")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#output-pane")).toBeHidden();
  await expect(page.getByRole("heading", { name: "Findings" })).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#generate-tab")).toBeFocused();
  await page.keyboard.press("End");
  await expect(page.locator("#validate-tab")).toBeFocused();
  await page.keyboard.press("Home");
  await page.keyboard.press(" ");
  await expect(page.locator("#file-panel")).toBeVisible();
  await expect(page.locator("#findings-pane")).toBeHidden();
  await expect(page.locator("#input")).toHaveValue("[project]\n");
});

test("the example shows findings by severity and downloads them as JSON Lines", async ({ page }, testInfo) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await accessible(page);
  await page.locator("#validate-panel").getByRole("button", { name: "Try an example" }).click();
  await expect(page.locator("#findings-summary")).toHaveText("1 error, 2 warnings in the pasted record.", {
    timeout: 90000,
  });
  await expect(page.locator("#findings-title")).toBeFocused();
  await expect(page.locator("#findings h3")).toHaveText(["Errors (1)", "Warnings (2)"]);
  const error = page.locator(".findings").first().locator("li");
  await expect(error.locator("code").first()).toHaveText("programingLanguage");
  await expect(error).toContainText("did you mean 'programmingLanguage'?");
  await expect(error.getByRole("link", { name: "unknown-term" })).toHaveAttribute(
    "href",
    "https://simonvanlierde.com/citesync/docs/rules/#unknown-term",
  );
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download findings (.jsonl)" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("citesync-lint.jsonl");
  const lines = fs.readFileSync(await file.path(), "utf8").split("\n");
  expect(lines).toHaveLength(2);
  const line = JSON.parse(lines[0]);
  expect(line.file).toBe("codemeta.json");
  expect(line.findings.map((finding) => [finding.rule, finding.term])).toEqual([
    ["text-not-object", "publisher"],
    ["unknown-term", "programingLanguage"],
    ["foreign-term", "ex:gaugeModel"],
  ]);
  for (const [width, scheme] of [
    [1440, "light"],
    [390, "light"],
    [1440, "dark"],
    [390, "dark"],
  ]) {
    await page.setViewportSize({ height: 1000, width });
    await page.emulateMedia({ colorScheme: scheme });
    expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
    await accessible(page);
    await page.screenshot({ fullPage: true, path: testInfo.outputPath(`validate-findings-${width}-${scheme}.png`) });
  }
});

test("a clean record says what lint did and didn't check", async ({ page }, testInfo) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.locator("#record").fill(clean);
  await page.locator("#record").evaluate((element) => element.setSelectionRange(0, 0));
  await page.getByRole("button", { name: "Validate", exact: true }).click();
  await expect(page.locator("#findings-summary")).toHaveText("No findings in the pasted record.", { timeout: 90000 });
  await expect(page.locator("#findings")).toContainText("doesn’t check required fields");
  await expect(page.locator("#findings-title")).toBeFocused();
  await accessible(page);
  for (const [width, scheme] of [
    [1440, "light"],
    [390, "light"],
    [1440, "dark"],
    [390, "dark"],
  ]) {
    await page.setViewportSize({ height: 1000, width });
    await page.emulateMedia({ colorScheme: scheme });
    await page.screenshot({ fullPage: true, path: testInfo.outputPath(`validate-clean-${width}-${scheme}.png`) });
  }
  await page.locator("#record").fill("");
  await page.getByRole("button", { name: "Validate", exact: true }).click();
  await expect(page.locator("#validate-message")).toHaveText(
    "Paste a CodeMeta record first, or choose Try an example.",
  );
  await expect(page.locator("#record")).toBeFocused();
});

test("Fetch sends the address to the same-origin service and shows its findings", async ({ page }) => {
  const requests = [];
  await page.route("**/api/v1/lint?*", (route) => {
    requests.push(new URL(route.request().url()));
    return route.fulfill({ json: envelope([foreign]) });
  });
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await expect(page.locator("#address-hint")).toHaveText(/sends this address to the citesync service/);
  await page.locator("#address").fill(address);
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#findings-summary")).toHaveText(`1 warning in ${address}.`);
  await expect(page.locator("#findings-title")).toBeFocused();
  expect(requests).toHaveLength(1);
  expect(requests[0].origin).toBe(new URL(page.url()).origin);
  expect(requests[0].pathname).toBe("/api/v1/lint");
  expect(requests[0].searchParams.get("url")).toBe(address);
  expect(new URL(page.url()).hash).toBe(`#validate=url:${encodeURIComponent(address)}`);
  await accessible(page);
});

test("a failed fetch asks the user to paste the record instead", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.locator("#address").fill("example.org/record");
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#validate-message")).toHaveText(/starting with https:/);
  await expect(page.locator("#address")).toBeFocused();
  // the local server has no API, as in development
  await page.locator("#address").fill(address);
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#validate-message")).toHaveText(
    "The record could not be fetched. Open the address in your browser, copy the JSON and paste it here, then choose Validate.",
  );
  await expect(page.locator("#findings")).toContainText("Could not fetch record");
  await expect(page.locator("#address")).toBeFocused();
  await page.route("**/api/v1/lint?*", (route) =>
    route.fulfill({
      status: 502,
      contentType: "application/problem+json",
      body: JSON.stringify({
        type: "about:blank",
        title: "Bad Gateway",
        status: 502,
        detail: "The host returned 404.",
      }),
    }),
  );
  await page.locator("#address").press("Enter");
  await expect(page.locator("#validate-message")).toHaveText(
    /^The host returned 404\. The record could not be fetched/,
  );
  await expect(page.locator("#findings-summary")).toHaveText("Not checked.");
  await accessible(page);
});

test("a validate permalink fills in the address without fetching it", async ({ page }) => {
  const requests = [];
  page.on("request", (request) => {
    if (request.url().includes("/api/")) requests.push(request.url());
  });
  await page.goto(`/#validate=url:${encodeURIComponent(address)}`);
  await expect(page.locator("#validate-tab")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#validate-panel")).toBeVisible();
  await expect(page.locator("#address")).toHaveValue(address);
  await page.waitForTimeout(500);
  expect(requests).toEqual([]);
});

const badGateway = {
  status: 502,
  contentType: "application/problem+json",
  body: JSON.stringify({ type: "about:blank", title: "Bad Gateway", status: 502, detail: "The host returned 404." }),
};
async function openValidate(page, url = "/") {
  await page.goto(url);
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.locator("#address").fill(address);
}
function gate() {
  let release;
  const opened = new Promise((resolve) => {
    release = resolve;
  });
  return { opened, release };
}

test("editing the address during Fetch keeps the old permalink cleared", async ({ page }) => {
  const { opened, release } = gate();
  await page.route("**/api/v1/lint?*", async (route) => {
    await opened;
    await route.fulfill({ json: envelope([foreign]) });
  });
  await page.goto(`/#validate=url:${encodeURIComponent(address)}`);
  await page.getByRole("button", { name: "Fetch" }).click();
  const differentAddress = "https://example.org/records/other.json";
  await page.locator("#address").fill(differentAddress);
  await expect(page).not.toHaveURL(/#validate=/);
  release();
  await expect(page.locator("#findings-summary")).toHaveText(`1 warning in ${address}.`);
  await expect(page.locator("#address")).toHaveValue(differentAddress);
  await expect(page).not.toHaveURL(/#validate=/);
});

test("ambiguous input moves keyboard focus to the visible format picker", async ({ page }) => {
  await openValidate(page);
  await page.locator("#record").fill('[project]\nname = "one"\n[package]\nname = "two"');
  await page.keyboard.press("Control+Enter");
  await expect(page.locator("#validate-message")).toContainText("Could be pyproject.toml or Cargo.toml");
  await expect(page.getByRole("combobox", { name: "Format to check" })).toBeFocused();
});

test("changing formats makes completed findings stale and cancels a pending check", async ({ page }) => {
  const { opened, release } = gate();
  let requests = 0;
  const requested = gate();
  await page.route("**/api/v1/lint?*", async (route) => {
    if (++requests === 2) {
      requested.release();
      await opened;
      await route.abort();
      return;
    }
    await route.fulfill({ json: envelope([foreign]) });
  });
  await openValidate(page);
  const picker = page.getByRole("combobox", { name: "Format to check" });
  const choose = async (name) => {
    await picker.fill(name);
    await picker.press("Enter");
  };
  await page.locator("#fetch").click();
  await expect(page.locator("#download-findings")).toBeEnabled();
  await choose("CITATION.cff");
  await expect(page.locator("#findings-stale")).toBeVisible();
  await expect(page.locator("#download-findings")).toBeDisabled();

  await page.locator("#fetch").click();
  await requested.opened;
  await expect(page.locator("#findings")).toHaveAttribute("aria-busy", "true");
  await choose("codemeta.json");
  await expect(page.locator("#fetch")).toBeEnabled();
  await expect(page.locator("#findings")).toHaveAttribute("aria-busy", "false");
  await expect(page.locator("#findings-empty")).toBeVisible();
  release();
});

test("clearing a record resets the busy findings region", async ({ page }) => {
  await page.route("**/api/v1/lint?*", () => {});
  await openValidate(page);
  await page.locator("#record").fill(clean);
  await page.locator("#fetch").click();
  await expect(page.locator("#findings")).toHaveAttribute("aria-busy", "true");
  await page.locator("#clear-record").click();
  await expect(page.locator("#findings-empty")).toBeVisible();
  await expect(page.locator("#findings")).toHaveAttribute("aria-busy", "false");
});

test("a failed run clears previous findings and an edited record marks them stale", async ({ page }) => {
  let reply = { json: envelope([foreign]) };
  await page.route("**/api/v1/lint?*", (route) => route.fulfill(reply));
  await openValidate(page);
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#findings-summary")).toHaveText(`1 warning in ${address}.`);
  await expect(page.locator("#download-findings")).toBeVisible();
  reply = badGateway;
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#validate-message")).toHaveText(/^The host returned 404\./);
  await expect(page.locator("#findings")).toContainText("Could not fetch record");
  await expect(page.locator("#findings-actions")).toBeHidden();
  reply = { json: envelope([foreign]) };
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#download-findings")).toBeVisible();
  await page.locator("#record").fill("{");
  await expect(page.locator("#findings")).toHaveAttribute("data-stale", "true");
  await expect(page.locator("#findings-stale")).toBeVisible();
  await expect(page.locator("#download-findings")).toBeDisabled();
  await expect(page.locator("#copy-findings")).toBeDisabled();
  await page.locator("#record").fill("");
  await expect(page.locator("#findings-empty")).toBeVisible();
  await expect(page.locator("#findings-actions")).toBeHidden();
  const hash = () => page.evaluate(() => location.hash);
  expect(await hash()).toBe(`#validate=url:${encodeURIComponent(address)}`);
  await page.locator("#address").fill("https://example.org/records/other.json");
  expect(await hash()).toBe("");
});

test("Fetch reports rate limits and findings it can't read", async ({ page }) => {
  let reply = { ...badGateway, status: 429, headers: { "Retry-After": "30" } };
  await page.route("**/api/v1/lint?*", (route) => route.fulfill(reply));
  await openValidate(page);
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#validate-message")).toHaveText("Too many checks; try again in 30 seconds.");
  reply = { json: envelope([{ ...foreign, message: undefined }]) };
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#validate-message")).toHaveText(/^The service sent findings this page can’t read\./);
  await expect(page.locator("#findings-summary")).toHaveText("Not checked.");
  reply = {
    json: envelope([
      { ...foreign, url: "javascript:alert(1)" },
      { ...foreign, severity: "fatal", rule: "future-rule" },
    ]),
  };
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#findings-summary")).toHaveText(`1 warning, 1 other in ${address}.`);
  await expect(page.locator("#findings h3")).toHaveText(["Warnings (1)", "Other (1)"]);
  await expect(page.locator(".findings").first()).toContainText("Rule: foreign-term");
  await expect(page.locator(".findings").first().locator("a")).toHaveCount(0);
  await expect(page.locator("#findings a")).toHaveText("future-rule");
});

test("Fetch reaches the service under the page's own path", async ({ page }) => {
  const requests = [];
  await page.route(
    (url) => url.pathname.startsWith("/citesync/"),
    async (route) => {
      const url = new URL(route.request().url());
      if (url.pathname.startsWith("/citesync/api/")) {
        requests.push(url);
        return route.fulfill({ json: envelope([foreign]) });
      }
      url.pathname = url.pathname.slice("/citesync".length);
      return route.fulfill({ response: await route.fetch({ url: url.href }) });
    },
  );
  await openValidate(page, "/citesync/");
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#findings-summary")).toHaveText(`1 warning in ${address}.`);
  expect(requests.map((url) => url.pathname)).toEqual(["/citesync/api/v1/lint"]);
});

test("a malformed permalink opens the tab with an empty address", async ({ page }) => {
  await page.goto("/#validate=url:%E0%A4%A");
  await expect(page.locator("#validate-panel")).toBeVisible();
  await expect(page.locator("#address")).toHaveValue("");
});

test("one Fetch runs at a time and a result never takes focus from another tab", async ({ page }) => {
  const requests = [];
  const { opened, release } = gate();
  await page.route("**/api/v1/lint?*", async (route) => {
    requests.push(route.request().url());
    await opened;
    await route.fulfill({ json: envelope([foreign]) });
  });
  await openValidate(page);
  await page.locator("#fetch").dblclick();
  await expect(page.locator("#fetch")).toBeDisabled();
  await expect(page.locator("#findings")).toHaveAttribute("aria-busy", "true");
  await page.getByRole("tab", { name: "Generate citation files" }).click();
  release();
  await expect(page.locator("#findings-summary")).toHaveText(`1 warning in ${address}.`);
  expect(requests).toHaveLength(1);
  await expect(page.locator("#file-panel")).toBeVisible();
  await expect(page.locator("#output-pane")).toBeVisible();
  await expect(page.locator("#generate-tab")).toBeFocused();
  await page.getByRole("tab", { name: "Validate" }).click();
  await expect(page.locator("#findings h3")).toHaveText(["Warnings (1)"]);
  await expect(page.locator("#fetch")).toBeEnabled();
});

test("a new run aborts a running Fetch, and Fetch gives up after 30 seconds", async ({ page }) => {
  const failed = [];
  page.on("requestfailed", (request) => {
    if (request.url().includes("/api/")) failed.push(request.url());
  });
  await page.route("**/api/v1/lint?*", () => {}); // never answers
  await page.clock.install();
  await openValidate(page);
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#fetch")).toBeDisabled();
  await page.locator("#record").fill("{}");
  await expect.poll(() => failed.length).toBe(1);
  await expect(page.locator("#fetch")).toBeEnabled();
  await page.getByRole("button", { name: "Fetch" }).click();
  await page.clock.runFor(30000);
  await expect(page.locator("#validate-message")).toHaveText(/^The service took longer than 30 seconds\./);
  await expect.poll(() => failed.length).toBe(2);
  await expect(page.locator("#fetch")).toBeEnabled();
});

test("Enter while composing text doesn't fetch", async ({ page }) => {
  const requests = [];
  await page.route("**/api/v1/lint?*", (route) => {
    requests.push(route.request().url());
    return route.fulfill({ json: envelope([]) });
  });
  await openValidate(page);
  await page.locator("#address").dispatchEvent("keydown", { key: "Enter", isComposing: true });
  await page.waitForTimeout(300);
  expect(requests).toEqual([]);
  await page.locator("#address").press("Enter");
  await expect(page.locator("#findings-summary")).toHaveText(`No findings in ${address}.`);
});

test("going back from Validate keeps the converter's message and shows a switch in progress", async ({ page }) => {
  const { opened, release } = gate();
  await page.goto("/");
  await page.getByRole("tab", { name: "Enter details" }).click();
  await expect(page.locator("#message")).toHaveText(/^Enter a software title/);
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.getByRole("tab", { name: "Generate citation files" }).click();
  await expect(page.locator("#message")).toHaveText(/^Enter a software title/);
  await page.route("**/runtime.json", async (route) => {
    await opened;
    await route.continue();
  });
  await page.locator("#title").fill("lensgrind");
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.getByRole("tab", { name: "Generate citation files" }).click();
  await page.getByRole("tab", { name: "Use a file" }).click();
  await expect(page.locator("#message")).toBeVisible();
  await expect(page.locator("#message")).toHaveText("Opening the file draft…");
  await expect(page.locator("#form-panel")).toBeVisible();
  release();
});

test("Cancel aborts a running Fetch and Ctrl+Enter validates the pasted record", async ({ page }) => {
  await page.route("**/api/v1/lint?*", () => {}); // never answers
  await openValidate(page);
  await page.getByRole("button", { name: "Fetch" }).click();
  await expect(page.locator("#cancel-fetch")).toBeVisible();
  await page.locator("#cancel-fetch").click();
  await expect(page.locator("#validate-message")).toHaveText("Fetch cancelled.");
  await expect(page.locator("#address")).toBeFocused();
  await page.locator("#record").fill(clean);
  await page.locator("#record").press("Control+Enter");
  await expect(page.locator("#findings-summary")).toHaveText("No findings in the pasted record.", { timeout: 90000 });
});

for (const change of ["edited", "cleared", "reopened"]) {
  test(`an in-flight record read leaves the newer draft alone when ${change}`, async ({ page }) => {
    await page.addInitScript(() => {
      const read = File.prototype.arrayBuffer;
      window.recordReads = {};
      File.prototype.arrayBuffer = async function () {
        const bytes = await read.call(this);
        if (this.name.startsWith("pending-")) {
          await new Promise((resolve) => {
            window.recordReads[this.name] = resolve;
          });
        }
        return bytes;
      };
    });
    await page.route("https://cdn.jsdelivr.net/**", (route) => route.abort());
    await page.goto("/");
    await page.getByRole("tab", { name: "Validate" }).click();
    const record = page.locator("#record");
    const choose = (name, value) =>
      page.locator("#validate-file-picker").setInputFiles({
        name,
        mimeType: "application/json",
        buffer: Buffer.from(value),
      });
    const waiting = (name) => page.waitForFunction((file) => Boolean(window.recordReads[file]), name);
    const release = (name) =>
      page.evaluate(async (file) => {
        window.recordReads[file]();
        await new Promise(requestAnimationFrame);
      }, name);

    const draft = clean.replace("Rain Gauge Reader", "New draft");
    await record.fill(clean);
    await choose("pending-first.json", '{"name":"older file"}');
    await waiting("pending-first.json");
    if (change === "edited") await record.fill(draft);
    if (change === "cleared") await page.locator("#clear-record").click();
    if (change === "reopened") {
      await choose("pending-second.json", draft);
      await waiting("pending-second.json");
    }
    await release("pending-first.json");
    await expect(record).toHaveValue({ edited: draft, cleared: "", reopened: clean }[change]);
    if (change === "reopened") {
      await release("pending-second.json");
      await expect(record).toHaveValue(draft);
    }
  });
}

test("Validate auto-detects and lints non-CodeMeta formats such as CITATION.cff", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await page
    .locator("#record")
    .fill("cff-version: 1.2.0\ntitle: lensgrind\nmessage: Cite this.\nauthors:\n  - family-names: Curie\n");
  await page.getByRole("button", { name: "Validate", exact: true }).click();
  await expect(page.locator("#findings-summary")).toHaveText("No findings in CITATION.cff.", { timeout: 90000 });
  await expect(page.locator(".findings-scope")).toContainText("parse or import problems");
});

test("a pasted record never leaves the browser", async ({ page }) => {
  const requests = [];
  page.on("request", (request) =>
    requests.push({ url: request.url(), method: request.method(), body: request.postData() }),
  );
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.locator("#record").fill(clean.replace("Rain Gauge Reader", "Hydrograph Private"));
  await page.getByRole("button", { name: "Validate", exact: true }).click();
  await expect(page.locator("#findings-summary")).toHaveText("No findings in the pasted record.", { timeout: 90000 });
  expect(
    requests.every(
      (request) =>
        request.method === "GET" &&
        request.body === null &&
        !request.url.includes("/api/") &&
        !request.url.includes("Hydrograph"),
    ),
  ).toBe(true);
  expect(await page.evaluate(() => [localStorage.length, sessionStorage.length])).toEqual([0, 0]);
});

test("the download matches citesync lint --format jsonl byte for byte", async ({ page }) => {
  const record = clean.replace('"Rain Gauge Reader"', '"Regenmesser Zürich",\n  "ex:Maßeinheit\\u007f": "mm"');
  await page.goto("/");
  await page.getByRole("tab", { name: "Validate" }).click();
  await page.locator("#record").fill(record);
  await page.getByRole("button", { name: "Validate", exact: true }).click();
  await expect(page.locator("#findings-summary")).toHaveText("1 warning in the pasted record.", { timeout: 90000 });
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download findings (.jsonl)" }).click();
  const browser = fs.readFileSync(await (await download).path());
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "citesync-lint-"));
  fs.writeFileSync(path.join(directory, "codemeta.json"), record);
  const cli = spawnSync(
    "uv",
    [
      "run",
      "--frozen",
      "--project",
      new URL("..", import.meta.url).pathname,
      "citesync",
      "lint",
      "codemeta.json",
      "--format",
      "jsonl",
    ],
    { cwd: directory, encoding: "buffer" },
  );
  fs.rmSync(directory, { recursive: true });
  expect(browser.toString("utf8")).toContain("\\u00df");
  expect(browser.equals(cli.stdout)).toBe(true);
});
