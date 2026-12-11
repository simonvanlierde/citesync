import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

const address = "https://example.org/records/rain-gauge.json";
const clean = JSON.stringify(
  {
    "@context": "https://w3id.org/codemeta/3.0",
    "@type": "SoftwareSourceCode",
    name: "Tidal Notes",
    author: [{ "@type": "Person", givenName: "Ada", familyName: "Lovelace" }],
  },
  null,
  2,
);
const cff = "cff-version: 1.2.0\ntitle: Tidal Notes\nmessage: Cite this.\nauthors:\n  - family-names: Curie\n";
const api = "**/api/v1/source?*";

async function openSourceOptions(page) {
  const more = page.locator("#source-more");
  if (!(await more.evaluate((node) => node.open))) await more.locator("summary").first().click();
}
async function sourceAction(page, id) {
  await openSourceOptions(page);
  await page.locator(id).click();
}

async function openFetch(page) {
  await openSourceOptions(page);
  await page.getByText("Fetch from a URL", { exact: true }).click();
  await page.locator("#address").fill(address);
}

test("the editable example opens in one workspace, and findings select their source line", async ({
  page,
}, testInfo) => {
  await page.goto("/");
  const input = page.locator("#input");
  await expect(page.locator("#panel-convert textarea:visible")).toHaveCount(1);
  await expect(input).toHaveValue(/radiumatlas/);
  await expect(page.locator("#example-cue")).toBeVisible();
  await expect(page.locator("#input-hint")).toContainText("Paste or drop a file (1 MB max).");
  // The first visit is calm: the example has no findings, and the status slot says so.
  await expect(page.locator("#findings-summary")).toHaveText("No findings in codemeta.json.");
  await expect(page.locator("#status-slot")).toHaveAttribute("data-tone", "ok");
  await expect(page.locator("#status-word")).toHaveText("Example");
  await page.getByRole("button", { name: "Load the example with problems" }).click();
  await expect(page.locator("#example-cue")).toContainText("two problems on purpose");
  await expect(page.locator("#findings-summary")).toHaveText("2 warnings in codemeta.json.", {
    timeout: 90000,
  });
  await expect(page.locator("#status-word")).toHaveText("2 warnings");
  await expect(page.locator("#status-detail")).toHaveText(
    /^Fix lines \d+ and \d+ and they clear\. The files still export\.$/,
  );
  await expect(page.locator("#findings h3")).toHaveText(["Warnings (2)"]);
  await expect(page.locator("#output")).toContainText("radiumatlas");
  const item = page.locator(".findings li").filter({ hasText: "publisher" });
  await expect(item).toContainText("publisher");
  await expect(item.getByRole("link", { name: "text-not-object" })).toHaveAttribute("href", /#text-not-object$/);
  await item.getByRole("button", { name: /Line \d+/ }).click();
  await expect(input).toBeFocused();
  expect(
    await input.evaluate((element) => element.value.slice(element.selectionStart, element.selectionEnd)),
  ).toContain('"publisher"');
  const publisherLine = (await input.inputValue()).split("\n").findIndex((line) => line.includes('"publisher"')) + 1;
  for (const width of [1440, 390]) {
    await page.setViewportSize({ width, height: 900 });
    await item.getByRole("button", { name: `Line ${publisherLine}`, exact: true }).click();
    const gutterOffset = await input.evaluate((element, lineNumber) => {
      const css = getComputedStyle(element);
      const marked = document.querySelector(`#line-gutter [data-severity="warning"][data-line="${lineNumber}"]`);
      const lineTop =
        element.getBoundingClientRect().top +
        Number.parseFloat(css.paddingTop) +
        (lineNumber - 1) * Number.parseFloat(css.lineHeight) -
        element.scrollTop;
      return Math.abs(marked.getBoundingClientRect().top - lineTop);
    }, publisherLine);
    expect(gutterOffset).toBeLessThan(2);
    for (const [colorScheme, forcedColors] of [
      ["light", "none"],
      ["dark", "none"],
      ["light", "active"],
    ]) {
      await page.emulateMedia({ colorScheme, forcedColors, reducedMotion: "reduce" });
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
      const audit = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
      expect(audit.violations).toEqual([]);
      await page.evaluate(() => scrollTo(0, 0));
      await page.screenshot({
        fullPage: true,
        path: testInfo.outputPath(`atlas-${width}-${colorScheme}-${forcedColors}.png`),
      });
    }
  }
});

test("a check reads out its result once, not its loading or checking steps", async ({ page }) => {
  // A slow converter keeps the workspace busy well past the live region's settle time.
  await page.route("**/*.wasm", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 2000));
    await route.continue();
  });
  await page.addInitScript(() => {
    window.said = [];
    document.addEventListener("DOMContentLoaded", () => {
      const announcer = document.querySelector("#announcer");
      new MutationObserver(() => window.said.push(announcer.textContent)).observe(announcer, { childList: true });
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Load the example with problems" }).click();
  await expect(page.locator("#status-word")).toHaveText("2 warnings", { timeout: 90000 });
  await expect(page.locator("#announcer")).toHaveText(/^2 warnings\. Fix lines/);
  const said = await page.evaluate(() => window.said);
  expect(said.filter((text) => /^(Loading|Checking)\./.test(text))).toEqual([]);
  expect(said.filter((text) => text.startsWith("2 warnings"))).toHaveLength(1);
});

test("each status tone has its own mark shape, also in forced colours and with reduced motion", async ({ page }) => {
  await page.goto("/");
  for (const forcedColors of ["none", "active"]) {
    await page.emulateMedia({ forcedColors, reducedMotion: "reduce" });
    const shapes = await page.locator("#status-slot").evaluate((slot) => {
      const tone = slot.dataset.tone;
      const shapes = {};
      for (const name of ["ok", "warn", "note", "stale", "error", "busy"]) {
        slot.dataset.tone = name;
        const css = getComputedStyle(slot.querySelector(".mark"));
        const sides = [css.borderTopColor, css.borderRightColor, css.borderBottomColor, css.borderLeftColor];
        shapes[name] = [
          css.backgroundColor === css.borderTopColor ? "solid" : "hollow",
          sides.includes("rgba(0, 0, 0, 0)") ? "open" : "closed",
          css.borderRadius,
          css.transform,
          css.clipPath,
        ].join(" ");
      }
      slot.dataset.tone = tone;
      return shapes;
    });
    expect(new Set(Object.values(shapes)).size, `${forcedColors}: ${JSON.stringify(shapes)}`).toBe(6);
  }
});

test("one edit invalidates both downloads and refreshes both results without moving focus", async ({ page }) => {
  await page.goto("/");
  const input = page.locator("#input");
  const findings = page.locator("#findings-summary");
  await page.getByRole("button", { name: "Load the example with problems" }).click();
  await expect(findings).toContainText("2 warnings", { timeout: 90000 });
  await input.fill(clean);
  // Read all three at once: the new check can finish before separate assertions run.
  expect(
    await page.evaluate(() => [
      document.querySelector("#download").disabled,
      document.querySelector("#download-findings").disabled,
      !document.querySelector("#findings-stale").hidden,
    ]),
  ).toEqual([true, true, true]);
  await expect(page.locator("#example-cue")).toBeVisible();
  await expect(findings).toHaveText("No findings in codemeta.json.", { timeout: 90000 });
  await expect(page.locator("#findings")).toContainText("doesn’t check required fields");
  await expect(page.locator("#output")).toContainText("Tidal Notes");
  await expect(page.locator("#download")).toBeEnabled();
  await expect(page.locator("#download-findings")).toBeEnabled();
  await expect(input).toBeFocused();
  await sourceAction(page, "#clear-input");
  await page.locator("#discard-proceed").click();
  await expect(page.locator("#example-cue")).toBeHidden();
  await expect(page.locator("#findings")).toBeEmpty();
  await expect(page.locator("#download")).toBeDisabled();
  await expect(page.locator("#clear-undo")).toBeVisible();
  await page.locator("#undo-clear").click();
  await expect(input).toHaveValue(clean);
  await expect(page.locator("#clear-undo")).toBeHidden();
});

test("switching to project details updates both results and retains prior file text until edited", async ({ page }) => {
  await page.goto("/");
  await page.locator("#input").fill(clean);
  await page.locator("#form-tab").click();
  await expect(page.locator("#title")).toHaveValue("Tidal Notes", { timeout: 90000 });
  await page.locator("#title").fill("Revised tides");
  await expect(page.locator("#findings-summary")).toHaveText("No findings in project details.");
  await expect(page.locator("#output")).toContainText("Revised tides");
  await page.locator("#file-tab").click();
  await expect(page.locator("#input")).toHaveValue(/Revised tides/);
});

test("Fetch sends only the URL, and the returned source is editable and checked locally", async ({ page }) => {
  const calls = [];
  await page.route(api, (route) => {
    calls.push(route.request());
    return route.fulfill({ json: { text: cff, filename: "CITATION.cff" } });
  });
  await page.goto("/");
  await expect(page.locator("#input")).toHaveValue(/radiumatlas/);
  expect(calls).toHaveLength(0);
  await openFetch(page);
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  await expect(page.locator("#input")).toHaveValue(cff);
  await expect(page.locator("#findings-summary")).toHaveText("No findings in CITATION.cff.", { timeout: 90000 });
  await expect(page.locator("#output")).toContainText("Tidal Notes");
  expect(calls).toHaveLength(1);
  expect(calls[0].method()).toBe("GET");
  expect(calls[0].postData()).toBeNull();
  const url = new URL(calls[0].url());
  expect(url.pathname).toBe("/api/v1/source");
  expect(url.searchParams.get("url")).toBe(address);
  expect(new URL(page.url()).hash).toBe(`#validate=url:${encodeURIComponent(address)}`);
  await page.locator("#input").fill(clean);
  expect(new URL(page.url()).hash).toBe("");
  await expect(page.locator("#findings-summary")).toHaveText("No findings in codemeta.json.");
});

test("Fetch can be cancelled after confirming replacement of an edited draft", async ({ page }) => {
  const wait = Promise.withResolvers();
  await page.route(api, async (route) => {
    await wait.promise;
    await route.fulfill({ json: { text: cff, filename: "CITATION.cff" } }).catch(() => {});
  });
  await page.goto("/");
  await page.locator("#input").fill(clean);
  await openFetch(page);
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  const requested = page.waitForRequest(api);
  await page.locator("#discard-proceed").click();
  await requested;
  try {
    await expect(page.locator("#cancel-fetch")).toBeVisible();
    await page.locator("#cancel-fetch").click();
    await expect(page.locator("#validate-message")).toHaveText("Fetch cancelled.");
    await expect(page.locator("#input")).toHaveValue(clean);
  } finally {
    wait.resolve();
  }
});

test("editing the Fetch URL dismisses the pending discard confirmation", async ({ page }) => {
  const calls = [];
  await page.route(api, (route) => {
    calls.push(new URL(route.request().url()).searchParams.get("url"));
    return route.fulfill({ json: { text: cff, filename: "CITATION.cff" } });
  });
  await page.goto("/");
  await page.locator("#input").fill(clean);
  await openFetch(page);
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  await expect(page.locator("#discard-confirm")).toBeVisible();
  await openSourceOptions(page);
  const updated = "https://example.org/records/tides.json";
  await page.locator("#address").fill(updated);
  await expect(page.locator("#discard-confirm")).toBeHidden();
  expect(calls).toEqual([]);

  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  await page.locator("#discard-proceed").click();
  await expect(page.locator("#input")).toHaveValue(cff);
  expect(calls).toEqual([updated]);
});

test("the existing Fetch link opens the URL field without fetching", async ({ page }) => {
  let calls = 0;
  await page.route(api, (route) => {
    calls++;
    return route.abort();
  });
  await page.goto(`/#validate=url:${encodeURIComponent(address)}`);
  await expect(page.locator("#address")).toBeVisible();
  await expect(page.locator("#address")).toHaveValue(address);
  expect(calls).toBe(0);
});

test("Fetch failures preserve the source and offer a way to paste it", async ({ page }) => {
  await page.route(api, (route) => route.fulfill({ status: 502, json: { detail: "No record found." } }));
  await page.goto("/");
  await openFetch(page);
  await page.getByRole("button", { name: "Fetch", exact: true }).click();
  await expect(page.locator("#validate-message")).toContainText("No record found.");
  await expect(page.locator("#validate-message")).toContainText("paste the metadata");
  await expect(page.locator("#input")).toHaveValue(/radiumatlas/);
});

for (const supersede of ["edit", "cancel"]) {
  test(` a pending Fetch cannot replace the draft after ${supersede}`.trim(), async ({ page }) => {
    let finish;
    const wait = new Promise((resolve) => {
      finish = resolve;
    });
    await page.route(api, async (route) => {
      await wait;
      await route.fulfill({ json: { text: cff, filename: "CITATION.cff" } }).catch(() => {});
    });
    await page.goto("/");
    await openFetch(page);
    const requested = page.waitForRequest(api);
    await page.getByRole("button", { name: "Fetch", exact: true }).click();
    await requested;
    try {
      if (supersede === "cancel") {
        await page.locator("#cancel-fetch").click({ timeout: 6000 });
        await expect(page.locator("#validate-message")).toHaveText("Fetch cancelled.");
      } else {
        await page.locator("#input").fill(clean);
      }
      await expect(page.locator("#fetch")).toBeEnabled();
    } finally {
      finish();
    }
    await expect(page.locator("#input")).toHaveValue(supersede === "cancel" ? /radiumatlas/ : clean);
    expect(new URL(page.url()).hash).toBe("");
  });
}

test("pasted metadata stays local and Ctrl+Enter checks it", async ({ page }) => {
  const requests = [];
  page.on("request", (request) => requests.push(request));
  await page.goto("/");
  await page.locator("#input").fill(cff);
  await page.locator("#input").press("Control+Enter");
  await expect(page.locator("#findings-summary")).toHaveText("No findings in CITATION.cff.", { timeout: 90000 });
  await expect(page.locator("#findings")).toContainText("parse or import problems");
  expect(
    requests.every((request) => request.method() === "GET" && !request.postData() && !request.url().includes("/api/")),
  ).toBe(true);
  expect(await page.evaluate(() => [localStorage.length, sessionStorage.length])).toEqual([0, 0]);
});

test("the findings download agrees with native lint and retains Unicode", async ({ page }) => {
  const record = clean.replace('"Tidal Notes"', '"Regenmesser Zürich",\n  "ex:Maßeinheit\\u007f": "mm"');
  await page.goto("/");
  await page.locator("#input").fill(record);
  await expect(page.locator("#findings-summary")).toHaveText("1 warning in codemeta.json.", { timeout: 90000 });
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download findings (.jsonl)" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("citesync-lint.jsonl");
  const browser = fs.readFileSync(await file.path());
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "citesync-lint-"));
  try {
    fs.writeFileSync(path.join(directory, "codemeta.json"), record);
    const binary = path.resolve(process.env.CITESYNC_BINARY ?? "target/release/citesync");
    const cli = spawnSync(binary, ["lint", "--json", "codemeta.json"], {
      cwd: directory,
      encoding: "utf8",
    });
    expect(cli.error).toBeUndefined();
    expect(browser.toString("utf8")).toContain("Maßeinheit");
    expect(JSON.parse(browser).findings).toEqual(JSON.parse(cli.stdout).findings);
  } finally {
    fs.rmSync(directory, { recursive: true });
  }
});

test("the example with problems can be downloaded without fixing its warnings", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Load the example with problems" }).click();
  await expect(page.locator("#findings-summary")).toContainText("2 warnings", { timeout: 90000 });
  await expect(page.locator("#output")).toContainText("radiumatlas", { timeout: 90000 });
  await expect(page.locator("#download")).toBeEnabled({ timeout: 3000 });
  const download = page.waitForEvent("download");
  await page.locator("#download").click();
  expect((await download).suggestedFilename()).toBe("CITATION.cff");
});

for (const action of ["clear", "example", "open", "drop", "fetch"]) {
  test(`a cancelled ${action} keeps the edited source`, async ({ page }) => {
    await page.route("**/citesync_wasm_bg.wasm", (route) => route.abort());
    let requests = 0;
    await page.route(api, (route) => {
      requests++;
      return route.fulfill({ json: { text: cff, filename: "CITATION.cff" } });
    });
    await page.goto("/");
    const input = page.locator("#input");
    await input.fill(clean);
    if (action === "fetch") await openFetch(page);
    if (action === "clear") await sourceAction(page, "#clear-input");
    if (action === "example") await sourceAction(page, "#example");
    if (action === "open") {
      await page.locator("#file-picker").setInputFiles({
        name: "CITATION.cff",
        mimeType: "text/plain",
        buffer: Buffer.from(cff),
      });
    }
    if (action === "drop") {
      const dropped = await page.evaluateHandle(
        ({ text }) => {
          const data = new DataTransfer();
          data.items.add(new File([text], "CITATION.cff", { type: "text/plain" }));
          return data;
        },
        { text: cff },
      );
      await input.dispatchEvent("drop", { dataTransfer: dropped });
      await dropped.dispose();
    }
    if (action === "fetch") await page.locator("#fetch").click();
    await expect(page.locator("#discard-confirm")).toBeVisible();
    await page.locator("#discard-cancel").click();
    await expect(page.locator("#discard-confirm")).toBeHidden();
    await expect(input).toHaveValue(clean);
    expect(requests).toBe(0);
  });
}
