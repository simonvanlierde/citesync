import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { assertMixedJsonl, assertMixedReport, assertMixedSarif, mixedFiles } from "./wire-cases.mjs";

const api = (process.env.CITESYNC_WIRE_API ?? "https://simonvanlierde.com/citesync/api/v1").replace(/\/$/, "");
const release = process.env.CITESYNC_WIRE_RELEASE === "1";
const docsFixture =
  "https://raw.githubusercontent.com/simonvanlierde/citesync/6152c971f300ac79c834e737ea118d8173b85cdf/CITATION.cff";
const cff = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: River notebook\nauthors:\n  - family-names: Carberry\n";
const supported = {
  "/": ["get"],
  "/cite": ["post"],
  "/lint": ["get", "post"],
  "/openapi.json": ["get"],
  "/rules": ["get"],
  "/source": ["get"],
  "/validate": ["post"],
};

const json = (body) => ({
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify(body),
});

async function request(path, options = {}, expected = 200) {
  const res = await fetch(api + path, { ...options, redirect: "manual", signal: AbortSignal.timeout(15_000) });
  const body = await res.text();
  const route = path.split("?")[0];
  assert.equal(res.status, expected, route);
  assert.equal(res.headers.get("access-control-allow-origin"), "*", route);
  return { headers: res.headers, body };
}

function checkTag({ headers, body }) {
  const tag = `"${createHash("sha256").update(body).digest("hex").slice(0, 32)}"`;
  assert.equal(headers.get("etag")?.replace(/^W\//, ""), tag);
  return tag;
}

async function conditional(path, expectedCache) {
  const reply = await request(path);
  const tag = checkTag(reply);
  assert.equal(reply.headers.get("cache-control"), expectedCache);
  const cached = await request(path, { headers: { "if-none-match": `W/${tag}` } }, 304);
  assert.equal(cached.body, "");
  assert.equal(cached.headers.get("etag")?.replace(/^W\//, ""), tag);
  // Cloudflare may answer a static conditional request from its cache.
  if (expectedCache === "no-store") assert.equal(cached.headers.get("cache-control"), "no-store");
  return JSON.parse(reply.body);
}

test("OpenAPI includes the supported routes and rules can be cached", async () => {
  const spec = await conditional("/openapi.json", "public, max-age=3600");
  for (const [path, methods] of Object.entries(supported)) {
    for (const method of methods) assert.ok(spec.paths[path]?.[method]?.responses?.["200"], `${method} ${path}`);
  }
  const rules = await conditional("/rules", "public, max-age=3600");
  assert.ok(rules.rules.some(({ rule }) => rule === "name-mismatch"));
});

test("GET lint and source use a pinned public CFF, and raw lint accepts UTF-8 bytes", async () => {
  const query = new URLSearchParams({ url: docsFixture });
  const lint = await conditional(`/lint?${query}`, "no-store");
  assert.equal(lint.schema_version, 1);
  assert.equal(lint.summary.errors, 0);
  const source = await request(`/source?${query}`);
  assert.equal(source.headers.get("etag"), null);
  assert.equal(source.headers.get("cache-control"), "no-store");
  const document = JSON.parse(source.body);
  assert.equal(document.filename, "CITATION.cff");
  assert.match(document.text, /^cff-version:/m);

  const raw = await request("/lint?filename=CITATION.cff", {
    method: "POST",
    headers: { "content-type": "application/yaml; charset=utf-8" },
    body: cff,
  });
  const report = JSON.parse(raw.body);
  assert.equal(report.summary.errors, 0);
  assert.equal(report.summary.files, 1);
  checkTag(raw);
});

test("validation uses versioned reports and lint enforces its limits", async () => {
  for (const [format, check] of [
    ["json", assertMixedReport],
    ["jsonl", assertMixedJsonl],
    ["sarif", assertMixedSarif],
  ]) {
    const reply = await request("/validate", json({ files: mixedFiles, format }));
    assert.equal(reply.headers.get("cache-control"), "no-store");
    checkTag(reply);
    check(JSON.parse(reply.body));
  }

  const bad = await request(
    "/lint",
    { method: "POST", body: "<p>Example</p>", headers: { "content-type": "text/html" } },
    415,
  );
  assert.equal(bad.headers.get("content-type"), "application/problem+json");
  assert.equal(JSON.parse(bad.body).status, 415);
  const tooLarge = await request(
    "/lint",
    { method: "POST", body: " ".repeat(100_001), headers: { "content-type": "text/plain" } },
    413,
  );
  assert.equal(JSON.parse(tooLarge.body).status, 413);
});

test("citation replay returns the citation and its verified provenance", async () => {
  const replay = JSON.parse(
    readFileSync(new URL("../crates/cli/tests/fixtures/citation-capture.json", import.meta.url)),
  );
  const reply = await request("/cite", json({ identifier: "10.12345/Example", format: "csl-json", replay }));
  const report = JSON.parse(reply.body);
  assert.equal(report.schema_version, 1);
  assert.equal(report.work.record.name, "Lens Calibration");
  assert.deepEqual(report.provenance.responses, replay.manifest.responses);
});

test("live citation captures the Crossref test DOI and replays its exact report", { skip: !release }, async () => {
  const payload = { identifier: "10.5555/12345678", format: "csl-json" };
  const online = await request("/cite", json({ ...payload, capture: true }));
  assert.equal(online.headers.get("cache-control"), "no-store");
  const { capture, ...expected } = JSON.parse(online.body);
  assert.equal(expected.schema_version, 1);
  assert.deepEqual(expected.errors, []);
  assert.equal(capture.manifest.responses[0].provider, "crossref");
  assert.equal(capture.manifest.responses[0].status, 200);
  assert.equal(JSON.parse(expected.citation.text)[0].DOI, payload.identifier);
  const offline = await request("/cite", json({ ...payload, replay: capture }));
  assert.deepEqual(JSON.parse(offline.body), expected);
});

test("a CFF just under the 20 kB hosted cap returns its lint report three times; 55 kB gets 413", {
  skip: !release,
}, async () => {
  const people = (count) =>
    "cff-version: 1.2.0\nmessage: Cite this.\ntitle: River notebook\nauthors:\n" +
    Array.from(
      { length: count },
      (_, i) =>
        `  - given-names: Riley\n    family-names: River ${i}\n    affiliation: Centre for Longitudinal Measurements, Catchment Studies and Samples\n`,
    ).join("");
  const post = (body, expected) =>
    request(
      "/lint?filename=CITATION.cff",
      { method: "POST", headers: { "content-type": "application/yaml; charset=utf-8" }, body },
      expected,
    );
  const body = people(145);
  assert.ok(Buffer.byteLength(body) >= 19_000 && Buffer.byteLength(body) <= 20_000);
  for (let attempt = 0; attempt < 3; attempt++) {
    const report = JSON.parse((await post(body)).body);
    assert.equal(report.summary.errors, 0);
    assert.equal(report.summary.files, 1);
  }
  const large = people(400);
  assert.ok(Buffer.byteLength(large) >= 54_000 && Buffer.byteLength(large) <= 56_000);
  assert.match((await post(large, 413)).body, /20 kB/);
});
