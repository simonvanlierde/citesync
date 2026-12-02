import fs from "node:fs";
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

test("the Validate tab follows the entry tab keyboard pattern and keeps the file draft", async ({ page }) => {
  await page.goto("/");
  await page.locator("#input").fill("[project]\n");
  await page.locator("#form-tab").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#validate-tab")).toBeFocused();
  await expect(page.locator("#file-panel")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator("#validate-panel")).toBeVisible();
  await expect(page.locator("#validate-tab")).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#output-pane")).toBeHidden();
  await expect(page.getByRole("heading", { name: "Findings" })).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#file-tab")).toBeFocused();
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
  await expect(page.locator("#record")).toBeFocused();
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
