import { readFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";
import { openDisclosure } from "./disclosure-test.mjs";

const api = "https://simonvanlierde.com/citesync/api/v1/";
const source =
  "https://raw.githubusercontent.com/simonvanlierde/citesync/68d2b9dbe330580dbcbb40b1937923b9bcbf67f1/CITATION.cff";
const doi = "10.1038/s41597-022-01710-x";

test.skip(process.env.CITESYNC_LIVE_API !== "1", "Set CITESYNC_LIVE_API=1 to check the public API.");

test("the shipped Fetch and Cite forms use the public API", async ({ page, baseURL }, testInfo) => {
  test.setTimeout(60_000);
  const replies = [];
  const errors = [];
  // The production Worker shares the Pages origin. Forward only these two fixture requests
  // so the test exercises the same relative URLs without changing the app's CSP.
  await page.route(/\/api\/v1\//, async (route) => {
    const request = route.request();
    const path = new URL(request.url());
    const op = path.pathname.split("/").at(-1);
    try {
      expect(path.origin).toBe(new URL(baseURL).origin);
      const target = new URL(op, api);
      if (op === "source") {
        expect(request.method()).toBe("GET");
        expect([...path.searchParams]).toEqual([["url", source]]);
        target.search = path.search;
      } else {
        expect(op).toBe("cite");
        expect(path.search).toBe("");
        expect(request.method()).toBe("POST");
        expect(request.postDataJSON()).toEqual({ identifier: doi, format: "bibtex", preferred: false, capture: true });
      }
      const response = await fetch(target, {
        method: request.method(),
        headers:
          op === "cite"
            ? { "content-type": "application/json" }
            : { accept: "application/json, application/problem+json" },
        body: request.postData() ?? undefined,
        redirect: "error",
        signal: AbortSignal.timeout(20_000),
      });
      const headers = Object.fromEntries(
        ["content-type", "cache-control", "x-content-type-options", "retry-after"].flatMap((key) => {
          const value = response.headers.get(key);
          return value === null ? [] : [[key, value]];
        }),
      );
      replies.push({ op, status: response.status, headers });
      await route.fulfill({ status: response.status, headers, body: Buffer.from(await response.arrayBuffer()) });
    } catch (error) {
      errors.push(String(error));
      await route.abort();
    }
  });
  await page.goto("/");
  await page.locator("#source-more > summary").click();
  await page.locator("#fetch-source > summary").click();
  await page.getByLabel("Published metadata URL").fill(source);
  const fetchResponse = page.waitForResponse((response) => new URL(response.url()).pathname === "/api/v1/source");
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  try {
    const fetched = await fetchResponse;
    expect(fetched.status()).toBe(200);
    const metadata = await fetched.json();
    expect(metadata.filename).toBe("CITATION.cff");
    expect(metadata.text).toContain("cff-version:");
    await expect(page.locator("#input")).toHaveValue(metadata.text);
    await expect(page.locator("#validate-message")).toContainText("Metadata loaded into the editor.");

    await openDisclosure(page.locator("#additional-workflows"));
    const cite = page.locator("#cite-workflow");
    await openDisclosure(cite);
    await cite.getByLabel("Public identifier").fill(doi);
    const capture = cite.getByLabel("Include source responses");
    await capture.press("Space");
    await expect(capture).toBeChecked();
    const citeResponse = page.waitForResponse((response) => new URL(response.url()).pathname === "/api/v1/cite");
    await cite.getByRole("button", { name: "Get citation" }).click();
    const cited = await citeResponse;
    expect(cited.status()).toBe(200);
    const result = await cited.json();
    expect(result.citation.text).toContain(doi);
    expect(result.capture.manifest.responses[0].provider).toBe("crossref");
    const output = cite.getByRole("region", { name: "Citation output preview" });
    await expect(output).toContainText(doi);
    for (const [filename, expected] of [
      ["citation.bib", result.citation.text],
      ["citation-capture.json", `${JSON.stringify(result.capture, null, 2)}\n`],
    ]) {
      await cite.getByLabel("Output file").selectOption(filename);
      const pending = page.waitForEvent("download");
      await cite.getByRole("button", { name: "Download output" }).click();
      const download = await pending;
      expect(download.suggestedFilename()).toBe(filename);
      expect(await readFile(await download.path())).toEqual(Buffer.from(expected));
    }
    expect(replies.map((reply) => reply.op)).toEqual(["source", "cite"]);
    expect(replies.every(({ headers }) => headers["content-type"]?.includes("application/json"))).toBe(true);
    expect(errors).toEqual([]);
  } finally {
    await testInfo.attach("public API status and headers", {
      body: JSON.stringify({ replies, errors }),
      contentType: "application/json",
    });
  }
});
