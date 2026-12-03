import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { inflateRawSync } from "node:zlib";
import { expect, test } from "@playwright/test";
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
}, testInfo) => {
  const rejected = await blockUploads(page, baseURL);
  const violations = [];
  page.on("console", (message) => {
    if (message.text().includes("Content Security Policy")) violations.push(message.text());
  });
  await page.goto("/");
  const stage = performance.now();
  await page.locator("#file-picker").setInputFiles(cff);
  await expect(page.locator("#output")).toContainText("Ripple counter");
  testInfo.annotations.push({ type: "file-to-preview-ms", description: String(Math.round(performance.now() - stage)) });
  expect(await page.locator("#input").inputValue()).toContain("Ripple counter");

  const expected = JSON.parse(execFileSync(native, ["generate", "--json", "--archive", cff]));
  const archive = page.waitForEvent("download");
  await page.locator("#zip").click();
  const downloaded = await archive;
  const entries = zipEntries(readFileSync(await downloaded.path()));
  expect([...entries.keys()].sort()).toEqual(Object.keys(expected.files).sort());
  for (const [name, text] of Object.entries(expected.files)) {
    expect(entries.get(name), name).toEqual(Buffer.from(text));
  }

  await page.locator("#additional-workflows > summary").click();
  const validate = page.locator("#validate-workflow");
  await validate.locator(":scope > summary").click();
  await validate.getByLabel("Metadata files").setInputFiles(cff);
  await validate.getByLabel("Report format").selectOption("jsonl");
  await validate.getByRole("button", { name: "Validate local files" }).click();
  await expect(validate.getByRole("region", { name: "Batch validation output preview" })).toContainText(
    '"file":"CITATION.cff"',
  );

  const repository = page.locator("#repository-workflow");
  await repository.locator(":scope > summary").click();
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
  expect(violations).toEqual([]);
  expect(rejected).toEqual([]);
});
