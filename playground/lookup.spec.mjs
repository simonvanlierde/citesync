import fs from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { openTool } from "./disclosure-test.mjs";

const pinned = JSON.parse(fs.readFileSync(new URL("../src/citesync/mapping-local.json", import.meta.url)));
const source = fs.readFileSync(new URL("../src/citesync/MAPPING_SOURCE", import.meta.url), "utf8");

test("field lookup uses the pinned mapping without waiting for Wasm", async ({ page }, testInfo) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.goto("/");
  await expect(page.locator("#download")).toHaveCSS("transition-property", "transform");
  const panel = page.locator("#field-lookup");
  await openTool(panel);
  await expect(panel.getByRole("heading", { level: 2 })).toHaveText("Find a field in another format");
  await expect(panel).toContainText("it’s called name");
  const results = page.locator("#lookup-results");
  const table = results.getByRole("table", { name: "name", exact: true });
  const search = page.getByRole("searchbox", { name: "Find a field" });
  await expect(page.locator("#lookup-source")).toBeVisible();
  await expect(results.getByRole("table")).toHaveCount(0);
  await search.fill("title");
  await expect(results.getByRole("heading")).toHaveText(["name"]);
  await expect(table.getByRole("columnheader")).toHaveText(["File", "Path"]);
  await expect(table.getByRole("rowheader")).toHaveText([
    "CITATION.cff",
    "codemeta.json",
    ".zenodo.json",
    "pyproject.toml",
    "Cargo.toml",
    "package.json",
  ]);
  const mapping = await page.evaluate(async () => {
    const script = document.querySelector('script[src$="main.mjs"]');
    return (await fetch(new URL("lookup.json", script.src))).json();
  });
  expect(mapping.rows).toEqual(pinned.rows);
  expect(source).toContain(`tag ${mapping.tag}\n`);
  expect(source).toContain(`commit ${mapping.commit}\n`);
  await expect(page.locator("#lookup-source")).toHaveAttribute(
    "href",
    `https://github.com/simonvanlierde/codemeta-drift/tree/${mapping.commit}`,
  );

  await search.fill("  TITLE ");
  await expect(page.locator("#lookup-status")).toHaveText("1 matching field");
  await expect(table.getByRole("row", { name: "CITATION.cff title" })).toBeVisible();
  await expect(table.getByRole("row", { name: "pyproject.toml project.name" })).toBeVisible();
  await search.fill("doi");
  await expect(results.getByRole("table", { name: "identifier" })).toBeVisible();
  await expect(results.getByRole("row", { name: "Cargo.toml Not represented in this mapping" })).toBeVisible();
  await expect(search).toBeFocused();
  await search.fill("nothing-matches");
  await expect(results.getByRole("table")).toHaveCount(0);
  await expect(page.locator("#lookup-status")).toContainText("No matching fields");
  await search.fill("   ");
  await expect(results.getByRole("table")).toHaveCount(0);
  await expect(page.locator("#lookup-status")).toBeEmpty();
  const match = page.getByRole("combobox", { name: "Matching term", exact: true });
  await expect(match).toBeHidden();
  await search.fill("author");
  await expect(results.getByRole("table")).toHaveCount(1, { timeout: 3000 });
  await expect(match).toHaveValue("author");
  await expect(results.getByRole("table", { name: "author", exact: true })).toBeVisible();
  await expect(match.getByRole("option")).toContainText(["author.givenName", "author.familyName"]);
  await match.focus();
  await match.selectOption("author.familyName");
  await expect(match).toBeFocused();
  await expect(results.getByRole("table", { name: "author.familyName", exact: true })).toBeVisible();
  await expect(results.getByRole("table")).toHaveCount(1);
  await search.fill("author.family");
  await expect(match).toBeHidden();
  await expect(results.getByRole("table", { name: "author.familyName", exact: true })).toBeVisible();

  await search.fill("codeRepository");
  const repo = results.getByRole("table", { name: "codeRepository", exact: true });
  await expect(repo.getByRole("rowheader")).toHaveCount(6);
  for (const width of [1440, 390]) {
    await page.setViewportSize({ width, height: 900 });
    for (const [colorScheme, forcedColors] of [
      ["light", "none"],
      ["dark", "none"],
      ["light", "active"],
    ]) {
      await page.emulateMedia({ colorScheme, forcedColors });
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      expect(await repo.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
      expect((await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze()).violations).toEqual(
        [],
      );
      if (colorScheme === "light" && forcedColors === "none") {
        await page.locator("#field-lookup").screenshot({ path: testInfo.outputPath(`lookup-${width}.png`) });
      }
    }
  }
});

test("tools share one workbench and the tool row fits a phone without scrolling", async ({ page }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const lookup = page.locator("#field-lookup");
  const heading = page.getByRole("heading", { name: "Use citesync in your repository" });
  await openTool(lookup);
  await expect(page.locator("#panel-convert")).toBeHidden();
  await page.getByRole("searchbox", { name: "Find a field" }).fill("author");
  await expect(lookup.getByRole("table")).toHaveCount(1);
  await expect(heading).toBeVisible();
  await page.getByRole("tab", { name: "Convert and check" }).click();
  await expect(lookup).toBeHidden();
  await expect(page.locator("#panel-convert")).toBeVisible();

  for (const width of [390, 360, 320]) {
    await page.setViewportSize({ width, height: 844 });
    const tools = page.getByRole("tablist", { name: "Tools" });
    expect(await tools.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
    for (const tab of await tools.getByRole("tab").all()) {
      const box = await tab.boundingBox();
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(width + 0.5);
      expect(box.height).toBeGreaterThanOrEqual(44);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
  }
});

test("field lookup retains a typed search when loading fails and retries", async ({ page }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  let attempts = 0;
  await page.route("**/lookup.json", (route) => {
    attempts++;
    return attempts === 1 ? route.fulfill({ status: 503, body: "unavailable" }) : route.continue();
  });
  await page.goto("/");
  await openTool(page.locator("#field-lookup"));
  await page.getByRole("searchbox", { name: "Find a field" }).fill("license");
  await expect(page.locator("#lookup-status")).toContainText("could not load");
  await page.getByRole("button", { name: "Retry field lookup" }).click();
  await expect(page.getByRole("table", { name: "license" }).getByRole("rowheader")).toHaveCount(6);
  const search = page.getByRole("searchbox", { name: "Find a field" });
  await expect(search).toHaveValue("license");
  await expect(search).toBeFocused();
  await expect(page.getByRole("button", { name: "Retry field lookup" })).toBeHidden();
});
