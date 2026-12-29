import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { assertMixedJsonl, assertMixedReport, assertMixedSarif, mixedFiles } from "../wire-cases.mjs";
import { assertConforms } from "./conforms.mjs";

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
// Every response a test asks for is also checked against the OpenAPI description.
async function request(path, init) {
  const response = await worker.dispatchFetch(base + path, init);
  const method = init?.method ?? "GET";
  if (method !== "OPTIONS") await assertConforms(path.split("?")[0], method, response.clone());
  return response;
}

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

test("a CITATION.cff over 20 kB gets 413 (502 when fetched) pointing to the CLI and the Playground; other formats keep 100 kB", async () => {
  const big = `cff-version: 1.2.0\nabstract: "${"a".repeat(20_000)}"\n`;
  const cff = { method: "POST", headers: { "content-type": "application/yaml" }, body: big };
  await problem(await request("/lint?filename=CITATION.cff", cff), 413, /20 kB.*citesync lint.*Playground/);
  await problem(await request(`/lint?${target("/big/CITATION.cff")}`), 502, /20 kB.*citesync lint/);
  assert.equal((await request(`/source?${target("/big/CITATION.cff")}`)).status, 200);
  for (const name of ["CITATION.cff", "project/citation.cff"]) {
    await problem(await request("/validate", json({ files: { [name]: big } })), 413, /20 kB/);
  }
  // The cap counts every CFF in a batch together.
  const half = `cff-version: 1.2.0\nabstract: "${"a".repeat(10_000)}"\n`;
  const pair = { "a/CITATION.cff": half, "b/citation.cff": half };
  await problem(await request("/validate", json({ files: pair })), 413, /20 kB/);
  assert.equal((await request("/validate", json({ files: { "a/CITATION.cff": half } }))).status, 200);
  await problem(await request("/cite", json({ identifier: "https://github.com/river-lab/big" })), 502, /20 kB/);
  const atCap = `cff-version: 1.2.0\nabstract: "${"a".repeat(19_950)}"\n`;
  assert.equal(new TextEncoder().encode(atCap).length <= 20_000, true);
  assert.equal((await request("/lint?filename=CITATION.cff", { ...cff, body: atCap })).status, 200);
  const record = JSON.stringify({ "@context": "https://w3id.org/codemeta/3.0", description: "a".repeat(50_000) });
  assert.equal((await request("/lint", json(JSON.parse(record)))).status, 200);
  assert.equal((await request("/validate", json({ files: { "codemeta.json": record } }))).status, 200);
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
  for (const route of ["/rules", "/openapi.json"]) {
    const fresh = await request(route);
    const cached = await request(route, { headers: { "if-none-match": fresh.headers.get("etag") } });
    assert.equal(cached.status, 304);
    assert.equal(cached.headers.get("cache-control"), fresh.headers.get("cache-control"));
    assert.equal(cached.headers.get("cache-control"), "public, max-age=3600");
  }
  assert.equal(await followup.text(), "");
  const head = await request(path, { method: "HEAD" });
  assert.equal(head.status, 200);
  assert.equal(head.headers.get("etag"), etag);
  assert.equal(await head.text(), "");
  assert.equal(await reads(), initial + 3);
});

test("redirects to invalid destinations do not trigger another upstream fetch", async () => {
  const reads = async () => Number((await (await request(`/source?${target("/fetches")}`)).json()).text);
  const initial = await reads();
  await problem(await request(`/lint?${target("/redirect-http")}`), 502, /must start with https/);
  await problem(await request(`/source?${target("/redirect-port")}`), 502, /default HTTPS port/);
  assert.equal(await reads(), initial);
});

test("lint distinguishes supported formats and retired names without changing source hints", async () => {
  const pom = "<project><modelVersion>4.0.0</modelVersion></project>";
  const cff = "cff-version: 1.2.0\ntitle: River notebook\n";
  const raw = { method: "POST", headers: { "content-type": "application/xml" }, body: pom };
  await problem(await request("/lint?filename=pom.xml", raw), 400, /supported metadata filename/);
  await problem(await request(`/lint?${target("/pom.xml")}`), 400, /unsupported metadata format/);
  const source = await request(`/source?${target("/pom.xml")}`);
  assert.equal(source.status, 200);
  assert.deepEqual(await source.json(), { filename: "pom.xml", text: pom });

  const accepted = await request("/lint?filename=CITATION.cff", {
    ...raw,
    headers: { "content-type": "application/yaml" },
    body: cff,
  });
  assert.equal(accepted.status, 200);
  assert.equal((await accepted.json()).summary.errors, 0);
  const url = await request(`/lint?${target("/CITATION%2Ecff")}`);
  assert.equal(url.status, 200);
  assert.equal((await url.json()).summary.errors, 0);
  const lower = await request(`/lint?${target("/lower/citation.cff")}`);
  assert.equal(lower.status, 200);
  assert.equal((await lower.json()).summary.errors, 0);
  assert.equal((await (await request(`/source?${target("/lower/citation.cff")}`)).json()).filename, "CITATION.cff");
  const many = Object.fromEntries(Array.from({ length: 65 }, (_, i) => [`p${i}/codemeta.json`, "{}"]));
  await problem(await request("/validate", json({ files: many })), 400, /at most 64 files/);
  const batch = await request("/validate", json({ files: { "project/pom.xml": pom, "CITATION.cff": cff } }));
  assert.equal(batch.status, 200);
  const { findings } = await batch.json();
  assert.equal(findings.length, 1);
  assert.equal(findings[0].file, "project/pom.xml");
  assert.match(findings[0].message, /unsupported metadata format/);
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
  assert.equal(preflight.headers.get("access-control-allow-methods"), "GET, HEAD, POST, OPTIONS");
  const citePreflight = await request("/cite", { method: "OPTIONS" });
  assert.equal(citePreflight.headers.get("access-control-allow-methods"), "POST, OPTIONS");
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

test("the retired Python endpoints return 404", async () => {
  for (const route of ["/check", "/config", "/explain", "/export", "/generate", "/init", "/lookup", "/write"]) {
    await problem(await request(route, json({})), 404, /no such endpoint/);
  }
});

test("cite uses Crossref and falls back only to DataCite on 404 with verified portable replay", async () => {
  const crossref = await request("/cite", json({ identifier: "doi:10.1234/river", format: "ris" }));
  assert.equal(crossref.status, 200);
  const result = await crossref.json();
  assert.equal(result.work.kind, "article");
  assert.deepEqual(result.work.attribution, [
    {
      provider: "crossref",
      author_position: 2,
      orcid: "0000-0002-1825-0097",
      roles: [{ vocabulary: "credit", role: "software" }],
    },
  ]);
  assert.match(result.citation.text, /SP {2}- S12/);
  assert.match(result.citation.text, /EP {2}- S19/);
  const titleOnly = await request(
    "/cite",
    json({ identifier: "10.1234/no-authors", format: "csl-json", capture: true }),
  );
  assert.equal(titleOnly.status, 200);
  assert.deepEqual(JSON.parse((await titleOnly.json()).citation.text)[0], {
    id: "unsigned-field-notes",
    type: "article-journal",
    title: "Unsigned field notes",
    author: [],
    DOI: "10.1234/no-authors",
  });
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
  const wrongMapping = structuredClone(capture);
  wrongMapping.manifest.mapping_sha256 = "0".repeat(64);
  await problem(await request("/cite", json({ ...payload, replay: wrongMapping })), 400, /different schema or mapping/);
  const impossibleDate = structuredClone(capture);
  impossibleDate.manifest.responses[0].retrieved_at = "2026-02-31T12:00:00+00:00";
  await problem(await request("/cite", json({ ...payload, replay: impossibleDate })), 400, /invalid response/);
  capture.files["response-2.bin"] = "ZXhhbXBsZQ==";
  await problem(await request("/cite", json({ ...payload, replay: capture })), 400, /checksum differs/);
  // CLI replay gives the same message: crates/cli/tests/cite.rs.
  await problem(
    await request("/cite", json({ identifier: "10.1234/nowhere" })),
    400,
    /^DOI '10\.1234\/nowhere': no record at Crossref or DataCite$/,
  );
  await problem(await request("/cite", json({ identifier: "10.1234/moved" })), 502, /moved/);
  await problem(await request("/cite", json({ identifier: "10.1234/overflow" })), 502, /4 MB/);
  await problem(await request("/cite", json({ identifier: "10.1234/garbled" })), 502, /invalid JSON metadata/);
  await problem(
    await request("/cite", { ...json({}), body: JSON.stringify({ identifier: "x".repeat(6_000_000) }) }),
    413,
    /6,000,000 bytes/,
  );
  await problem(await request("/cite", json({ identifier: "10.1234/slow" })), 504, /timed out/);
});

test("citation replay accepts ten response rows but rejects eleven", async () => {
  const identifier = "10.1234/river";
  const response = await request("/cite", json({ identifier, capture: true }));
  assert.equal(response.status, 200);
  const { capture } = await response.json();
  const sha256 = createHash("sha256").digest("hex");
  const append = () => {
    const position = capture.manifest.responses.length + 1;
    const file = `response-${position}.bin`;
    capture.manifest.responses.push({
      provider: "crossref",
      url: `https://api.crossref.org/works/10.1234/fixture-${position}`,
      status: 404,
      retrieved_at: "2026-01-01T00:00:00Z",
      sha256,
      file,
    });
    capture.files[file] = "";
  };
  while (capture.manifest.responses.length < 10) append();
  const replay = await request("/cite", json({ identifier, replay: capture }));
  assert.equal(replay.status, 200);
  assert.equal((await replay.json()).provenance.responses.length, 10);
  append();
  await problem(await request("/cite", json({ identifier, replay: capture })), 400, /invalid response list/);
});

test("cite checks the arXiv version, records the returned revision and replays its Atom bytes offline", async () => {
  const requestBody = { identifier: "arxiv:2612.01234", format: "bibtex" };
  const response = await request("/cite", json({ ...requestBody, capture: true }));
  assert.equal(response.status, 200);
  const captured = await response.json();
  assert.equal(captured.input.provider, "arxiv");
  assert.equal(captured.work.revision, "2612.01234v3");
  assert.equal(captured.work.record.datePublished, "2026-12-01");
  assert.deepEqual(
    captured.work.record.author.map(({ name, given, family }) => [name, given, family]),
    [
      ["Ada van Example", "Ada", "van Example"],
      ["River Observatory", null, null],
    ],
  );
  assert.deepEqual(
    captured.provenance.responses.map(({ provider }) => provider),
    ["arxiv", "datacite"],
  );
  assert.match(captured.citation.text, /eprint = \{2612\.01234v3\}/);
  const replay = await request("/cite", json({ ...requestBody, replay: captured.capture }));
  assert.equal(replay.status, 200);
  const { capture, ...expected } = captured;
  assert.deepEqual(await replay.json(), expected);

  // Older captures and a failed optional DataCite lookup cannot prevent an arXiv citation.
  capture.manifest.responses.pop();
  delete capture.files["response-2.bin"];
  const fallback = await request("/cite", json({ ...requestBody, replay: capture }));
  assert.equal(fallback.status, 200);
  const offline = await fallback.json();
  assert.equal(offline.work.record.author[0].name, "Ada van Example");
  assert.equal(offline.work.record.author[0].family, null);
  assert.deepEqual(
    offline.provenance.responses.map(({ provider }) => provider),
    ["arxiv"],
  );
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

test("cite sends the GitHub token to api.github.com only and never returns it", async () => {
  const token = "github-test-token-river";
  const limited = { identifier: "https://github.com/river-lab/limited", capture: true };
  const cited = await request("/cite", json(limited));
  assert.equal(cited.status, 200);
  const body = await cited.text();
  assert.ok(!body.includes(token));
  assert.match(JSON.parse(body).work.source, /raw\.githubusercontent\.com\/river-lab\/limited\//);
  const anonymous = await request("/cite", {
    ...json(limited),
    headers: { "content-type": "application/json", "x-test-no-github-token": "1" },
  });
  await problem(anonymous, 502, /github unavailable \(HTTP 403\)/);
  const moved = await request("/cite", json({ identifier: "https://github.com/river-lab/moved" }));
  await problem(moved, 502, /github unavailable \(HTTP 302\)/);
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
  assert.ok(spec.components.schemas.CiteRequest.properties.openalex);
  assert.ok(spec.paths["/lint"].get.responses["304"]);
  assert.ok(spec.paths["/lint"].post.responses["413"]);
  const notModified = await request("/openapi.json", { headers: { "if-none-match": doc.headers.get("etag") } });
  assert.equal(notModified.status, 304);
});

test("cite resolves OpenAlex IDs and keeps matching optional evidence separate from authors", async () => {
  const payload = { identifier: " https://openalex.org/W1234 ", openalex: "W1234" };
  const response = await request("/cite", json({ ...payload, capture: true }));
  assert.equal(response.status, 200);
  const { capture, ...expected } = await response.json();
  assert.deepEqual(expected.input, { provider: "openalex", value: "W1234" });
  assert.equal(expected.work.kind, "article");
  assert.equal(expected.work.record.author[0].name, "Ada Example");
  assert.equal(expected.openalex.work_id, "W1234");
  assert.equal(expected.openalex.authorships[0].raw_author_name, "Unmatched author evidence");
  assert.deepEqual(expected.openalex.references, [
    { raw_reference_string: "A notebook about estuaries", raw_doi: "10.1234/estuary", work_id: "W678" },
  ]);
  assert.deepEqual(
    expected.provenance.responses.map(({ url }) => url),
    [
      "https://api.openalex.org/works/W1234",
      "https://api.crossref.org/works/10.1234%2FRIVER",
      "https://api.openalex.org/works/W1234/references",
    ],
  );
  const replay = await request("/cite", json({ ...payload, replay: capture }));
  assert.equal(replay.status, 200);
  assert.deepEqual(await replay.json(), expected);
  await problem(await request("/cite", json({ identifier: "W90" })), 400, /another work/);
  await problem(
    await request("/cite", json({ identifier: "10.1234/estuary", openalex: "W1234" })),
    400,
    /does not match/,
  );
  const arxiv = await request("/cite", json({ identifier: "arxiv:2612.01234", openalex: "W5678" }));
  assert.equal(arxiv.status, 200);
  assert.equal((await arxiv.json()).openalex.work_id, "W5678");
  const arxivFromId = await request("/cite", json({ identifier: "W5678" }));
  assert.equal(arxivFromId.status, 200);
  assert.equal((await arxivFromId.json()).work.revision, "2612.01234v3");
});

test("mixed validation uses the deployed v1 wire contract", async () => {
  for (const [format, check] of [
    ["json", assertMixedReport],
    ["jsonl", assertMixedJsonl],
    ["sarif", assertMixedSarif],
  ]) {
    const response = await request("/validate", json({ files: mixedFiles, format }));
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    check(await response.json());
  }
});

test("a hosted lint report stays small, counts every finding and says how many it left out", async () => {
  const keys = Array.from({ length: 3300 }, (_, i) => `"my${i}":0`).join(",");
  const record = `{"@context":"https://w3id.org/codemeta/3.0",${keys}}`;
  const small = async (response) => {
    assert.equal(response.status, 200);
    const text = await response.text();
    assert.ok(text.length < 500_000, `${text.length} characters`);
    return JSON.parse(text);
  };
  const long = `${target("/keys.json")}%3F${"a".repeat(1900)}`;
  const files = { [`${"x".repeat(50_000)}/codemeta.json`]: record };
  for (const response of [
    await request(`/lint?${long}`),
    await request("/lint", { ...json({}), body: record }),
    await request("/validate", json({ files })),
  ]) {
    const { summary, findings } = await small(response);
    assert.equal(summary.errors, 3300);
    assert.ok(findings.length > 0);
    assert.equal(findings.length + summary.omitted, 3300);
  }
  const jsonl = await small(await request("/validate", json({ files, format: "jsonl" })));
  const line = JSON.parse(jsonl.jsonl);
  assert.equal(line.findings.length + line.omitted, 3300);
  const { runs } = await small(await request("/validate", json({ files, format: "sarif" })));
  assert.equal(runs[0].results.length + runs[0].properties.omitted, 3300);
});

test("a response citesync cannot read is 502 from a provider and 400 from the cited repository", async () => {
  for (const digit of [0, 1, 2, 3]) {
    for (const [identifier, status] of [
      [`10.1234/malformed-${digit}`, 502],
      [`10.1234/datacite-malformed-${digit}`, 502],
      [`arxiv:2612.0000${digit}`, 502],
      [`W900${digit}`, 502],
      [`https://github.com/river-lab/commits-malformed-${digit}`, 502],
      [`https://github.com/river-lab/cff-malformed-${digit}`, 400],
      [`https://github.com/river-lab/codemeta-malformed-${digit}`, 400],
    ]) {
      const response = await request("/cite", json({ identifier }));
      assert.equal(response.status, status, `${identifier}: ${await response.clone().text()}`);
    }
  }
});

test("a hanging DataCite name lookup leaves time for the responses the citation needs", async () => {
  for (const extra of [{}, { openalex: "W5679" }]) {
    const response = await request("/cite", json({ identifier: "arxiv:2612.04321", ...extra }));
    assert.equal(response.status, 200, await response.clone().text());
    const { openalex, provenance } = await response.json();
    assert.equal(openalex?.work_id, extra.openalex);
    assert.ok(provenance.responses.every(({ provider }) => provider !== "datacite"));
  }
});

test("cite refuses responses that would fill the engine's memory with tiny values, fetched or replayed", async () => {
  await problem(await request("/cite", json({ identifier: "10.1234/dense" })), 502, /crossref .* more values/);
  const identifier = "10.1234/river";
  const { capture } = await (await request("/cite", json({ identifier, capture: true }))).json();
  const body = Buffer.from(`{"message":[${'{"":0},'.repeat(560_000)}0]}`);
  capture.manifest.responses[0].sha256 = createHash("sha256").update(body).digest("hex");
  capture.files["response-1.bin"] = body.toString("base64");
  await problem(await request("/cite", json({ identifier, replay: capture })), 413, /crossref .* more values/);
});

test("SARIF escapes URI delimiters without escaping path separators", async () => {
  const name = "draft#2/codemeta.json";
  const response = await request(
    "/validate",
    json({ files: { [name]: mixedFiles["codemeta.json"] }, format: "sarif" }),
  );
  assert.equal(response.status, 200);
  const { runs } = await response.json();
  assert.equal(runs[0].results[0].locations[0].physicalLocation.artifactLocation.uri, "draft%232/codemeta.json");
});

test("citation people do not expose a checksum-invalid Crossref ORCID", async () => {
  const response = await request("/cite", json({ identifier: "10.1234/river" }));
  assert.equal(response.status, 200);
  const { work } = await response.json();
  assert.equal(work.record.author[0].orcid, null);
  assert.equal(work.record.author[1].orcid, "0000-0002-1825-0097");
});

test("DataCite ORCID stays with its own creator when an earlier node is skipped", async () => {
  const response = await request("/cite", json({ identifier: "10.1234/estuary" }));
  assert.equal(response.status, 200);
  const { work } = await response.json();
  assert.deepEqual(
    work.record.author.map(({ name, orcid }) => [name, orcid]),
    [["Ada Example", "0000-0001-5109-3700"]],
  );
});

test("arXiv enrichment looks up the canonical Atom identifier, not the user spelling", async () => {
  const payload = { identifier: "HEP-TH/9901001v1", capture: true };
  const response = await request("/cite", json(payload));
  assert.equal(response.status, 200);
  const { work, provenance } = await response.json();
  assert.equal(work.revision, "hep-th/9901001v1");
  assert.equal(work.record.author[0].family, "van Example");
  assert.equal(provenance.responses[1].url, "https://api.datacite.org/dois/10.48550%2FarXiv.hep-th%2F9901001");
});

// Runs last, after every provider test: no request off api.github.com carried the token.
test("no provider other than api.github.com received the GitHub token", async () => {
  const leaks = await request(`/source?${target("/leaks")}`);
  assert.equal((await leaks.json()).text, "0");
});
