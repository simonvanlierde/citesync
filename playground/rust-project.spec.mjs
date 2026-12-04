import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { blockUploads } from "./offline-test.mjs";

const fixtures = "crates/core/tests/fixtures";
const names = ["CITATION.cff", "Cargo.toml", "citesync.toml"];
const contents = (name) => readFileSync(join(fixtures, name));
const native = process.env.CITESYNC_BINARY ?? "target/release/citesync";

for (const existing of [false, true]) {
  test(`native and Playground agree for ${existing ? "existing" : "missing"} CodeMeta`, async ({ page, baseURL }) => {
    const dir = mkdtempSync(join(tmpdir(), "citesync-parity-"));
    const inputs = existing ? [...names, "codemeta.json"] : names;
    try {
      for (const name of inputs) writeFileSync(join(dir, name), contents(name));
      let cli;
      try {
        execFileSync(native, ["write", "--dry-run", "--json", "--root", dir]);
        throw new Error("expected the authored Cargo mismatch");
      } catch (error) {
        expect(error.status).toBe(1);
        cli = JSON.parse(error.stdout);
      }
      const rejected = await blockUploads(page, baseURL);
      await page.goto("/");
      await expect(page.locator("#output")).toContainText("radiumatlas");
      const tools = page.locator("#additional-workflows");
      await tools.locator(":scope > summary").press("Enter");
      const repository = tools.locator("#repository-workflow");
      const summary = repository.locator(":scope > summary");
      await expect(summary).toBeVisible();
      await summary.press("Enter");
      await expect(repository.locator("#repository-operation")).toBeVisible();
      await page.locator("#repository-files").setInputFiles(inputs.map((name) => join(dir, name)));
      await page.locator("#repository-operation").selectOption("write");
      await page.locator("#repository-form button[type=submit]").click();
      const output = page.locator("#repository-output-file");
      await expect(output).toBeVisible();
      const preview = page.getByRole("region", { name: "Repository output preview" });
      await output.selectOption("repository-report.json");
      const { files, ...browser } = JSON.parse(await preview.textContent());
      expect(browser).toEqual(cli);
      expect(Buffer.from(files["codemeta.json"])).toEqual(Buffer.from(cli.edits[0].bytes));
      await output.selectOption("codemeta.json");
      const download = page.waitForEvent("download");
      await page.getByRole("button", { name: "Download output" }).click();
      const result = await download;
      expect(readFileSync(await result.path())).toEqual(Buffer.from(cli.edits[0].bytes));
      expect(rejected).toEqual([]);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
}
