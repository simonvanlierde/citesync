import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";

const fixtures = "crates/core/tests/fixtures";
const names = ["CITATION.cff", "Cargo.toml", "citesync.toml"];
const contents = (name) => readFileSync(join(fixtures, name));
const native = process.env.CITESYNC_BINARY ?? "target/debug/citesync";

for (const existing of [false, true]) {
  test(`native and Playground agree for ${existing ? "existing" : "missing"} CodeMeta`, async ({ page }) => {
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
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.port !== "8476" || /\/(?:api|wheels)\/|runtime\.json$/.test(url.pathname)) return route.abort();
        return route.continue();
      });
      await page.goto("/");
      await page.locator("#additional-workflows > summary").click();
      await page.locator("#repository-workflow > summary").click();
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
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
}
