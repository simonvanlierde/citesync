import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { inflateRawSync } from "node:zlib";
import { expect, test } from "@playwright/test";
import { openDisclosure } from "./disclosure-test.mjs";
import { blockUploads } from "./offline-test.mjs";

const cff = "crates/core/tests/fixtures/CITATION.cff";
const native = process.env.CITESYNC_BINARY ?? "target/release/citesync";

function zipEntries(buffer) {
  const entries = new Map();
  const end = buffer.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
  if (end < 0) throw new Error("Missing ZIP directory");
  const count = buffer.readUInt16LE(end + 10);
  let index = buffer.readUInt32LE(end + 16);
  for (let entry = 0; entry < count; entry++) {
    expect(buffer.readUInt32LE(index)).toBe(0x02014b50);
    const method = buffer.readUInt16LE(index + 10);
    const size = buffer.readUInt32LE(index + 20);
    const nameLength = buffer.readUInt16LE(index + 28);
    const extraLength = buffer.readUInt16LE(index + 30);
    const commentLength = buffer.readUInt16LE(index + 32);
    const local = buffer.readUInt32LE(index + 42);
    const name = buffer.toString("utf8", index + 46, index + 46 + nameLength);
    expect(buffer.readUInt32LE(local)).toBe(0x04034b50);
    const start = local + 30 + buffer.readUInt16LE(local + 26) + buffer.readUInt16LE(local + 28);
    const bytes = buffer.subarray(start, start + size);
    expect([0, 8]).toContain(method);
    entries.set(name, method === 0 ? bytes : inflateRawSync(bytes));
    index += 46 + nameLength + extraLength + commentLength;
  }
  expect(entries.size).toBe(count);
  return entries;
}

test("fresh Playground validates, converts and downloads exact files with upload blocked", async ({
  page,
  baseURL,
  browserName,
}, testInfo) => {
  const rejected = await blockUploads(page, baseURL);
  await page.addInitScript(() => {
    window.policyViolations = [];
    document.addEventListener("securitypolicyviolation", (event) => {
      window.policyViolations.push({
        directive: event.effectiveDirective,
        blocked: event.blockedURI,
        element: event.target?.tagName,
        styled: event.target?.hasAttribute?.("style") ?? false,
      });
    });
  });
  const arrival = performance.now();
  await page.goto("/");
  await expect(page.locator("#output")).toContainText("radiumatlas");
  const stage = performance.now();
  await page.locator("#file-picker").setInputFiles(cff);
  await expect(page.locator("#output")).toContainText("Ripple counter");
  const timings = {
    examplePreviewMs: Math.round(stage - arrival),
    selectedFilePreviewMs: Math.round(performance.now() - stage),
  };
  await testInfo.attach("preview timings", { body: JSON.stringify(timings), contentType: "application/json" });
  expect(await page.locator("#input").inputValue()).toContain("Ripple counter");

  const expected = JSON.parse(execFileSync(native, ["generate", "--json", "--archive", cff]));
  const archive = page.waitForEvent("download");
  await page.locator("#zip").click();
  const downloaded = await archive;
  const zip = readFileSync(await downloaded.path());
  expect(zip).toEqual(Buffer.from(expected.zip, "base64"));
  const entries = zipEntries(zip);
  expect([...entries.keys()].sort()).toEqual(Object.keys(expected.files).sort());
  for (const [name, text] of Object.entries(expected.files)) {
    expect(entries.get(name), name).toEqual(Buffer.from(text));
  }

  await openDisclosure(page.locator("#additional-workflows"));
  const validate = page.locator("#validate-workflow");
  await openDisclosure(validate);
  await validate.getByLabel("Metadata files").setInputFiles(cff);
  await validate.getByLabel("Report format").selectOption("jsonl");
  await validate.getByRole("button", { name: "Validate local files" }).click();
  await expect(validate.getByRole("region", { name: "Batch validation output preview" })).toContainText(
    '"file":"CITATION.cff"',
  );

  const repository = page.locator("#repository-workflow");
  await openDisclosure(repository);
  await repository.getByLabel("Add repository files").setInputFiles(cff);
  await repository.getByLabel("Operation").selectOption("export");
  await repository.getByLabel("Export format").selectOption("ris");
  await repository.getByRole("button", { name: "Run repository operation" }).click();
  const preview = repository.getByRole("region", { name: "Repository output preview" });
  await expect(preview).toContainText("Ripple counter");
  const citation = page.waitForEvent("download");
  await repository.getByRole("button", { name: "Download output" }).click();
  const result = await citation;
  expect(result.suggestedFilename()).toBe("citation.ris");
  expect(readFileSync(await result.path())).toEqual(entries.get("citation.ris"));
  const violations = await page.evaluate(() => window.policyViolations);
  // WebKit can report its own native select styling even when no style attribute exists.
  const relevant = violations.filter(
    (event) =>
      !(
        browserName === "webkit" &&
        event.directive === "style-src-attr" &&
        event.blocked === "inline" &&
        event.element === "SELECT" &&
        !event.styled
      ),
  );
  expect(relevant).toEqual([]);
  expect(rejected).toEqual([]);
});
