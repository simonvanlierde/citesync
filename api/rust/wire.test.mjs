import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const fromWrangler = createRequire(import.meta.resolve("wrangler/package.json"));
const { build } = fromWrangler("esbuild");
const { Miniflare } = fromWrangler("miniflare");
const project = fileURLToPath(new URL(".", import.meta.url));
const base = "https://local.test/citesync/api/v1";
const json = (body) => ({
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify(body),
});
const target = (path) => `url=${encodeURIComponent(`https://example.test${path}`)}`;

let worker;
before(async () => {
  const { outputFiles } = await build({
    absWorkingDir: project,
    entryPoints: ["wire-fixture.ts"],
    bundle: true,
    platform: "browser",
    format: "esm",
    write: false,
    external: ["*.wasm"],
  });
  worker = new Miniflare({
    cf: false,
    workers: [
      {
        config: {
          name: "citesync-wire-test",
          compatibilityDate: "2026-11-17",
          compatibilityFlags: ["global_fetch_strictly_public"],
          manifest: {
            mainModule: "wire-fixture.js",
            modulesRoot: project,
            modules: {
              "wire-fixture.js": { type: "esm", contents: outputFiles[0].text },
              "generated/citesync_wasm_bg.wasm": {
                type: "wasm",
                contents: new Uint8Array(readFileSync(new URL("./generated/citesync_wasm_bg.wasm", import.meta.url))),
              },
            },
          },
        },
        dev: {
          stripCfConnectingIp: false,
          outboundService: {
            type: "fetcher",
            handler() {
              throw new Error("live upstream is disabled in this test");
            },
          },
        },
      },
    ],
  });
});
after(async () => worker?.dispose());
const request = (path, init) => worker.dispatchFetch(base + path, init);

async function problem(response, status, detail) {
  assert.equal(response.status, status);
  assert.equal(response.headers.get("content-type"), "application/problem+json");
  assert.equal(response.headers.get("access-control-allow-origin"), "*");
  if (detail) assert.match((await response.json()).detail, detail);
}

test("raw-body lint delegates bytes, names and findings to the Rust engine", async () => {
  const res = await request("/lint", json({ "@context": "https://w3id.org/codemeta/3.0", madeUpProperty: "example" }));
  assert.equal(res.status, 200);
  assert.match(res.headers.get("etag"), /^"[0-9a-f]{32}"$/);
  assert.equal(res.headers.get("cache-control"), "no-store");
  const report = await res.json();
  assert.equal(report.schema_version, 1);
  assert.equal(report.findings[0].file, "codemeta.json");
  assert.equal(report.findings[0].term, "madeUpProperty");
  const bad = await request("/lint?filename=CITATION.cff", {
    method: "POST",
    headers: { "content-type": "application/yaml" },
    body: "cff-version: 1.1.0\n",
  });
  assert.equal((await bad.json()).summary.errors, 1);
  await problem(
    await request("/lint", { method: "POST", body: "<p>Example</p>", headers: { "content-type": "text/html" } }),
    415,
  );
  await problem(
    await request("/lint", { method: "POST", body: " ".repeat(100_001), headers: { "content-type": "text/plain" } }),
    413,
  );
  await problem(await request("/lint?unexpected=1", json({})), 400);
});

test("GET lint follows an approved redirect and honors weak ETags and HEAD without a body", async () => {
  const path = `/lint?${target("/redirect")}`;
  const reads = async () => Number((await (await request(`/source?${target("/fetches")}`)).json()).text);
  const initial = await reads();
  const res = await request(path);
  const etag = res.headers.get("etag");
  assert.equal(res.status, 200);
  assert.equal((await res.json()).findings[0].file, "https://example.test/redirect");
  const followup = await request(path, { headers: { "if-none-match": `W/${etag}` } });
  assert.equal(followup.status, 304);
  assert.equal(followup.headers.get("etag"), etag);
  assert.equal(followup.headers.get("cache-control"), "no-store");
  assert.equal(await followup.text(), "");
  const head = await request(path, { method: "HEAD" });
  assert.equal(head.status, 200);
  assert.equal(head.headers.get("etag"), etag);
  assert.equal(await head.text(), "");
  assert.equal(await reads(), initial + 3);
});

test("source keeps the UTF-8 bytes visible in the original text and never sets an ETag", async () => {
  const res = await request(`/source?${target("/CITATION%2Ecff")}`);
  assert.equal(res.status, 200);
  assert.equal(res.headers.get("etag"), null);
  assert.equal(res.headers.get("cache-control"), "no-store");
  assert.deepEqual(await res.json(), {
    text: "# keep this comment\r\ncff-version: 1.2.0\r\ntitle: River notebook\r\n",
    filename: "CITATION.cff",
  });
  await problem(await request(`/source?${target("/bad.json")}`), 502, /not UTF-8/);
  await problem(await request(`/source?${target("/codemeta.json")}&filename=codemeta.json`), 400);
});

test("public fetch has one deadline, limits streaming and cancels unusable bodies", async () => {
  const readCount = async () => Number((await (await request(`/source?${target("/cancellations")}`)).json()).text);
  const before = await readCount();
  await problem(await request(`/source?${target("/overflow")}`), 502, /larger than/);
  await problem(await request(`/lint?${target("/loop")}`), 502, /redirects more than/);
  await problem(await request(`/lint?${target("/slow")}`), 504, /10 seconds/);
  await problem(await request(`/source?${target("/slow-body")}`), 504, /10 seconds/);
  assert.equal(await readCount(), before + 2);
});

test("unsupported methods, rate limits and preflight keep their wire headers", async () => {
  const bad = await request("/source", json({}));
  await problem(bad, 405);
  assert.equal(bad.headers.get("allow"), "GET, HEAD, OPTIONS");
  const preflight = await request("/lint", { method: "OPTIONS" });
  assert.equal(preflight.status, 204);
  assert.equal(preflight.headers.get("access-control-allow-origin"), "*");
  assert.equal(preflight.headers.get("access-control-max-age"), "86400");
  for (const ip of ["203.0.113.1", "2001:db8:0:1::1", "2001:db8:0:1::2"]) {
    const limited = await request("/lint", {
      ...json({}),
      headers: { "content-type": "application/json", "cf-connecting-ip": ip },
    });
    await problem(limited, 429);
    assert.equal(limited.headers.get("retry-after"), "60");
  }
  await problem(await request("/lint?url=http%3A%2F%2Fexample.test"), 400, /https/);
});

test("cite uses Crossref and falls back only to DataCite on 404 with verified portable replay", async () => {
  const crossref = await request("/cite", json({ identifier: "doi:10.1234/river", format: "ris" }));
  assert.equal(crossref.status, 200);
  const result = await crossref.json();
  assert.equal(result.work.kind, "article");
  assert.match(result.citation.text, /SP {2}- S12/);
  assert.match(result.citation.text, /EP {2}- S19/);
  const payload = { identifier: "10.1234/estuary", format: "csl-json" };
  const datacite = await request("/cite", json({ ...payload, capture: true }));
  assert.equal(datacite.status, 200);
  const captured = await datacite.json();
  assert.equal(captured.work.kind, "dataset");
  assert.deepEqual(
    captured.provenance.responses.map(({ status }) => status),
    [404, 200],
  );
  assert.match(captured.provenance.mapping_sha256, /^[0-9a-f]{64}$/);
  const replay = await request("/cite", json({ ...payload, replay: captured.capture }));
  assert.equal(replay.status, 200);
  const { capture, ...expected } = captured;
  assert.deepEqual(await replay.json(), expected);
  capture.files["response-2.bin"] = "ZXhhbXBsZQ==";
  await problem(await request("/cite", json({ ...payload, replay: capture })), 400, /checksum differs/);
  await problem(await request("/cite", json({ identifier: "10.1234/moved" })), 502, /moved/);
  await problem(await request("/cite", json({ identifier: "10.1234/overflow" })), 502, /4 MB/);
  await problem(await request("/cite", json({ identifier: "10.1234/slow" })), 504, /timed out/);
});

test("cite checks the arXiv version, records the returned revision and replays its Atom bytes offline", async () => {
  const requestBody = { identifier: "arxiv:2612.01234", format: "bibtex" };
  const response = await request("/cite", json({ ...requestBody, capture: true }));
  assert.equal(response.status, 200);
  const captured = await response.json();
  assert.equal(captured.input.provider, "arxiv");
  assert.equal(captured.work.revision, "2612.01234v3");
  assert.equal(captured.work.record.datePublished, "2026-12-01");
  assert.match(captured.citation.text, /eprint = \{2612\.01234v3\}/);
  const replay = await request("/cite", json({ ...requestBody, replay: captured.capture }));
  assert.equal(replay.status, 200);
  assert.deepEqual((await replay.json()).citation, captured.citation);
  await problem(await request("/cite", json({ identifier: "arxiv:2612.01234v1" })), 400, /no matching record/);
});

test("cite pins GitHub metadata to a commit and renders CFF preference or a CodeMeta fallback", async () => {
  const preferred = await request(
    "/cite",
    json({ identifier: "https://github.com/river-lab/notebook", preferred: true, format: "ris" }),
  );
  assert.equal(preferred.status, 200);
  const result = await preferred.json();
  assert.equal(result.work.revision, "a".repeat(40));
  assert.equal(
    result.work.source,
    `https://raw.githubusercontent.com/river-lab/notebook/${"a".repeat(40)}/CITATION.cff`,
  );
  assert.equal(result.selected, "preferred");
  assert.equal(result.work.kind, "software");
  assert.equal(result.work.preferred.kind, "article");
  assert.match(result.citation.text, /The river notebook field study/);
  const fallback = await request(
    "/cite",
    json({ identifier: "https://github.com/river-lab/data", format: "csl-json" }),
  );
  assert.equal(fallback.status, 200);
  const data = await fallback.json();
  assert.equal(data.work.kind, "dataset");
  assert.deepEqual(
    data.provenance.responses.map(({ status }) => status),
    [200, 404, 200],
  );
  assert.match(data.work.source, /codemeta\.json$/);
});

test("mixed named batches, rules, and the candidate OpenAPI return their documented shapes", async () => {
  const files = { "CITATION.cff": "cff-version: 1.2.0\n", "codemeta.json": "{}" };
  const validation = await request("/validate", json({ files }));
  assert.equal(validation.status, 200);
  assert.deepEqual((await validation.json()).summary, { files: 2, errors: 1, warnings: 0, info: 0 });
  await problem(await request("/validate", json({ files: { "codemeta.json": "\ud800" } })), 400, /UTF-8/);
  for (const format of ["jsonl", "sarif"]) {
    const extra = await request("/validate", json({ files, format }));
    assert.equal(extra.status, 200);
    const report = await extra.json();
    if (format === "jsonl") assert.match(report.jsonl, /CITATION.cff/);
    else assert.equal(report.runs[0].columnKind, "unicodeCodePoints");
  }
  const rules = await request("/rules");
  assert.equal(rules.headers.get("cache-control"), "public, max-age=3600");
  assert.ok((await rules.json()).rules.some(({ rule }) => rule === "unreadable"));
  const doc = await request("/openapi.json");
  assert.equal(doc.status, 200);
  const spec = await doc.json();
  assert.deepEqual(Object.keys(spec.paths).sort(), [
    "/",
    "/cite",
    "/lint",
    "/openapi.json",
    "/rules",
    "/source",
    "/validate",
  ]);
  assert.ok(spec.paths["/lint"].get.responses["304"]);
  assert.ok(spec.paths["/lint"].post.responses["413"]);
  const notModified = await request("/openapi.json", { headers: { "if-none-match": doc.headers.get("etag") } });
  assert.equal(notModified.status, 304);
});
