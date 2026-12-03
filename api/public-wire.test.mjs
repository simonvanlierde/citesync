import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import { assertMixedJsonl, assertMixedReport, assertMixedSarif, mixedFiles } from "./wire-cases.mjs";

const api = (process.env.CITESYNC_WIRE_API ?? "https://simonvanlierde.com/citesync/api/v1").replace(/\/$/, "");
const docsFixture =
  "https://raw.githubusercontent.com/simonvanlierde/citesync/6152c971f300ac79c834e737ea118d8173b85cdf/CITATION.cff";
const cff = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: River notebook\nauthors:\n  - family-names: Carberry\n";
const files = { "CITATION.cff": cff };
const published = {
  "/": ["get"],
  "/check": ["post"],
  "/cite": ["post"],
  "/config": ["post"],
  "/explain": ["post"],
  "/export": ["post"],
  "/generate": ["post"],
  "/init": ["post"],
  "/lint": ["get", "post"],
  "/lookup": ["post"],
  "/openapi.json": ["get"],
  "/rules": ["get"],
  "/source": ["get"],
  "/validate": ["post"],
  "/write": ["post"],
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

test("published OpenAPI includes every v1 operation and rules can be cached", async () => {
  const spec = await conditional("/openapi.json", "public, max-age=3600");
  for (const [path, methods] of Object.entries(published)) {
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

test("validation and generation use versioned reports and preserve documented limits", async () => {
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

  const generated = await request(
    "/generate",
    json({ details: { title: "River notebook", authors: [{ family: "Carberry" }] } }),
  );
  assert.ok(JSON.parse(generated.body).files["codemeta.json"]);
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

test("public export and repository operations still answer without a checkout", async () => {
  const exported = await request("/export", json({ files, format: "bibtex" }));
  assert.match(JSON.parse(exported.body).text, /River notebook/);
  const config = await request("/config", json({ files }));
  assert.equal(JSON.parse(config.body).root, ".");
  const checked = await request("/check", json({ files }));
  assert.equal(JSON.parse(checked.body).schema_version, 1);
  const write = await request("/write", json({ files }));
  assert.deepEqual(JSON.parse(write.body).files, {});
  const init = await request(
    "/init",
    json({
      files: {
        "pyproject.toml": '[project]\nname = "river-notebook"\nversion = "1.0.0"\nauthors = [{name = "Carberry"}]\n',
      },
    }),
  );
  assert.match(JSON.parse(init.body).files["CITATION.cff"], /title: river-notebook/);
});

test("lookup and explain keep the rule and mapping contracts", async () => {
  const explained = await request("/explain", json({ rule: "name-mismatch" }));
  assert.equal(JSON.parse(explained.body).rule.rule, "name-mismatch");
  const lookup = await request("/lookup", json({ query: "givenName" }));
  assert.equal(JSON.parse(lookup.body).fields["author.givenName"]["CITATION.cff"], "authors[].given-names");
});

test("the published validator still accepts named legacy formats", async () => {
  const legacy = {
    DESCRIPTION: "Package: river\nVersion: 1.0.0\nTitle: River Notebook\n",
    "pom.xml": "<project><modelVersion>4.0.0</modelVersion><name>River notebook</name></project>",
    "_extension.yml": "title: River notebook\nversion: 1.0.0\n",
    "Project.toml": 'name = "River"\nversion = "1.0.0"\nauthors = ["Ada Example"]\n',
  };
  const reply = await request("/validate", json({ files: legacy }));
  const report = JSON.parse(reply.body);
  assert.deepEqual(report.summary, { files: 4, errors: 0, warnings: 0, info: 0 });
  assert.deepEqual(report.findings, []);
});
