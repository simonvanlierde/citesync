import assert from "node:assert/strict";

// Synthetic records exercised against public v1 and the local workerd candidate.
export const mixedFiles = {
  "codemeta.json": '{"@context":"https://w3id.org/codemeta/3.0","name":"River notebook","madeUpProperty":"example"}',
  "CITATION.cff": "cff-version: 1.1.0\n",
};

const ruleUrl = "https://simonvanlierde.com/citesync/docs/rules/#";
const findings = [
  {
    rule: "unreadable",
    severity: "error",
    file: "CITATION.cff",
    term: null,
    message: "cff-version '1.1.0', citesync reads 1.2.0",
    help: "Fix the file so its parser accepts it.",
    url: `${ruleUrl}unreadable`,
    line: null,
    column: null,
  },
  {
    rule: "unknown-term",
    severity: "error",
    file: "codemeta.json",
    term: "madeUpProperty",
    message: "not a CodeMeta 3.0 term",
    help: "Fix the spelling, or declare the context the term comes from in `@context`.",
    url: `${ruleUrl}unknown-term`,
    line: null,
    column: null,
  },
];

export function assertMixedReport(report) {
  assert.equal(report.schema_version, 1);
  assert.equal(report.tool.name, "citesync");
  assert.deepEqual(report.summary, { files: 2, errors: 2, warnings: 0, info: 0 });
  assert.deepEqual(report.findings, findings);
  assert.deepEqual(report.errors, []);
}

export function assertMixedJsonl({ jsonl }) {
  assert.ok(jsonl.endsWith("\n"));
  assert.deepEqual(
    jsonl
      .trimEnd()
      .split("\n")
      .map((line) => JSON.parse(line)),
    Object.keys(mixedFiles).map((file) => ({ file, findings: findings.filter((finding) => finding.file === file) })),
  );
}

export function assertMixedSarif({ runs, version }) {
  assert.equal(version, "2.1.0");
  assert.equal(runs.length, 1);
  const [run] = runs;
  assert.equal(run.columnKind, "unicodeCodePoints");
  assert.deepEqual(
    run.tool.driver.rules.map(({ id, helpUri, defaultConfiguration }) => [id, helpUri, defaultConfiguration.level]),
    [
      ["unknown-term", `${ruleUrl}unknown-term`, "error"],
      ["unreadable", `${ruleUrl}unreadable`, "error"],
    ],
  );
  assert.deepEqual(
    run.results,
    findings.map(({ file, rule, severity, term, message }) => ({
      ruleId: rule,
      level: severity,
      message: { text: term ? `${term}: ${message}` : message },
      locations: [{ physicalLocation: { artifactLocation: { uri: file } } }],
    })),
  );
}
