import fs from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { openDisclosure } from "./disclosure-test.mjs";

const pinned = JSON.parse(fs.readFileSync(new URL("../src/citesync/mapping-local.json", import.meta.url)));
const source = fs.readFileSync(new URL("../src/citesync/MAPPING_SOURCE", import.meta.url), "utf8");

test("field lookup uses the pinned mapping without waiting for Wasm", async ({ page }, testInfo) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.goto("/");
  await expect(page.locator("#download")).toHaveCSS("transition-property", "transform");
  const disclosure = page.locator("#field-lookup > summary");
  await expect(disclosure).toContainText("Find a field in another format");
  await expect(disclosure).toContainText("it’s called name");
  await disclosure.focus();
  await page.keyboard.press("Enter");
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

test("lookup expands beside repository setup on desktop and stacks above it on phones", async ({ page }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  const lookup = page.locator("#field-lookup");
  const heading = page.getByRole("heading", { name: "Use citesync in your repository" });
  const resultTitle = page.locator("#result-title");
  const before = await heading.boundingBox();
  expect(before.x).toBeCloseTo((await resultTitle.boundingBox()).x, 0);
  await openDisclosure(lookup);
  await page.getByRole("searchbox", { name: "Find a field" }).fill("author");
  await expect(lookup.getByRole("table")).toHaveCount(1);
  const position = await heading.evaluate((node) => node.getBoundingClientRect().top + window.scrollY);
  expect(position).toBeCloseTo(before.y, 0);

  await page.setViewportSize({ width: 390, height: 844 });
  const left = await lookup.boundingBox();
  const repo = await heading.boundingBox();
  expect(repo.x).toBeCloseTo(left.x, 0);
  expect(repo.y).toBeGreaterThan(left.y + left.height);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
});

test("field lookup retains a typed search when loading fails and retries", async ({ page }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  let attempts = 0;
  await page.route("**/lookup.json", (route) => {
    attempts++;
    return attempts === 1 ? route.fulfill({ status: 503, body: "unavailable" }) : route.continue();
  });
  await page.goto("/");
  await openDisclosure(page.locator("#field-lookup"));
  await page.getByRole("searchbox", { name: "Find a field" }).fill("license");
  await expect(page.locator("#lookup-status")).toContainText("could not load");
  await page.getByRole("button", { name: "Retry field lookup" }).click();
  await expect(page.getByRole("table", { name: "license" }).getByRole("rowheader")).toHaveCount(6);
  const search = page.getByRole("searchbox", { name: "Find a field" });
  await expect(search).toHaveValue("license");
  await expect(search).toBeFocused();
  await expect(page.getByRole("button", { name: "Retry field lookup" })).toBeHidden();
});
