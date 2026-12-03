type Source = { filename?: string; text?: string };
type RequestPayload = Source & {
  archive?: boolean;
  details?: Record<string, unknown>;
  draft?: boolean;
  edit?: boolean;
  files?: Record<string, Uint8Array>;
  format?: string;
  source?: string;
  cargo_workspace?: string;
  migrate_codemeta?: boolean;
  names?: Array<{ given: string; family: string }>;
  rule?: string;
  version?: string;
};
type WorkerRequest = { id?: number; type?: "warmup"; operation?: string; payload?: RequestPayload };
type Finding = {
  path?: string;
  file?: string;
  severity?: "error" | "warning" | "info";
  rule: string;
  term?: string | null;
  message: string;
  help?: string;
  url?: string;
  line?: number | null;
  column?: number | null;
};
type Line = { file: string; findings: Finding[] };
type Plan = { source: string; edits: { path: string; bytes: number[] }[] };

type Wasm = typeof import("./citesync_wasm.js");
type ReviewName = { index?: number; original: string; given: string; family: string };
type Generation = {
  files: Record<string, string>;
  review: ReviewName[];
};
type Details = { authors: { given: string; family: string }[] };
type Rule = { rule: string; severity: string; summary: string; url?: string };

const worker = self as DedicatedWorkerGlobalScope;
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
let engine: ReturnType<typeof load> | undefined;

async function load(): Promise<Wasm> {
  const wasm: Wasm = await import("./citesync_wasm.js");
  await wasm.default();
  return wasm;
}

function textBytes(text: string): Uint8Array {
  if (!text.isWellFormed()) throw new Error("The document contains invalid Unicode.");
  return encoder.encode(text);
}

function lint(wasm: Wasm, file: string, bytes: Uint8Array): Line {
  const report: Finding[] | Line = JSON.parse(wasm.lint(file, bytes));
  const findings = Array.isArray(report) ? report : report.findings;
  return {
    file,
    findings: findings.map(({ path, ...finding }) => ({
      ...finding,
      file: finding.file ?? path ?? file,
      severity: finding.severity ?? "error",
      help: finding.help ?? "",
      url: finding.url ?? "",
    })),
  };
}

function batch(wasm: Wasm, files: Record<string, Uint8Array>, format = "json") {
  const reports = Object.entries(files).map(([path, bytes]) => lint(wasm, path, bytes));
  if (format === "jsonl") return { jsonl: `${reports.map((report) => JSON.stringify(report)).join("\n")}\n` };
  const findings = reports.flatMap((report) => report.findings);
  if (format === "sarif") return sarif(findings);
  if (format !== "json") throw new Error("Choose JSON, JSON Lines or SARIF.");
  const count = (severity: string) => findings.filter((finding) => finding.severity === severity).length;
  return {
    schema_version: 1,
    summary: { files: reports.length, errors: count("error"), warnings: count("warning"), info: count("info") },
    findings,
  };
}

function sarif(findings: Finding[]) {
  const descriptors = new Map(
    findings.map(({ rule, help, url }) => [
      rule,
      { id: rule, ...(help && { help: { text: help } }), ...(url && { helpUri: url }) },
    ]),
  );
  return {
    $schema: "https://json.schemastore.org/sarif-2.1.0.json",
    version: "2.1.0",
    runs: [
      {
        tool: { driver: { name: "citesync", rules: [...descriptors.values()] } },
        results: findings.map((finding) => ({
          ruleId: finding.rule,
          level: finding.severity === "info" ? "note" : finding.severity,
          message: { text: finding.message },
          locations: [
            {
              physicalLocation: {
                artifactLocation: { uri: encodeURI(finding.file ?? "") },
                ...(finding.line && {
                  region: {
                    startLine: finding.line,
                    ...(finding.column && { startColumn: finding.column }),
                  },
                }),
              },
            },
          ],
        })),
      },
    ],
  };
}

function repository(wasm: Wasm, operation: string, payload: RequestPayload) {
  const snapshot = new wasm.Repository();
  const files = payload.files ?? {};
  try {
    for (const [path, bytes] of Object.entries(files)) snapshot.add(path, bytes);
    const plan: Plan = JSON.parse(
      snapshot.plan(operation === "write", payload.source, Boolean(payload.migrate_codemeta), payload.cargo_workspace),
    );
    if (operation === "export" || operation === "init") {
      const format = operation === "init" ? "cff" : payload.format;
      if (!format) throw new Error("Choose an export format.");
      if (operation === "init" && Object.hasOwn(files, "CITATION.cff")) {
        throw new Error("CITATION.cff already exists. Preview or download a new copy with Export a citation.");
      }
      const workspace = payload.cargo_workspace ? files[payload.cargo_workspace] : undefined;
      return { format, text: wasm.render_export(plan.source, files[plan.source], format, workspace) };
    }
    const output =
      operation === "write" ? plan.edits.map(({ path, bytes }) => [path, decoder.decode(Uint8Array.from(bytes))]) : [];
    return { ...plan, files: Object.fromEntries(output) };
  } finally {
    snapshot.free();
  }
}

function applyNames(wasm: Wasm, file: string, bytes: Uint8Array, names: NonNullable<RequestPayload["names"]>) {
  const initial: Generation = JSON.parse(wasm.generate(file, bytes, false));
  const details: Details = JSON.parse(wasm.details(file, bytes));
  if (names.length !== initial.review.length)
    throw new Error("The authors changed. Open Author names and review them again.");
  for (const [position, review] of initial.review.entries()) {
    const author = review.index === undefined ? undefined : details.authors[review.index];
    const correction = names[position];
    if (!author)
      throw new Error("This name cannot be edited in the preview. Enter the author’s name in Project details.");
    author.given = correction.given;
    author.family = correction.family;
  }
  return { bytes: wasm.draft(JSON.stringify(details)), details, review: initial.review };
}

function generate(wasm: Wasm, payload: RequestPayload) {
  let filename = payload.filename ?? "codemeta.json";
  let bytes = textBytes(payload.text ?? "");
  if (payload.details) {
    bytes = wasm.draft(JSON.stringify(payload.details));
    filename = "codemeta.json";
    if (payload.draft) return { draft: decoder.decode(bytes) };
  }
  if (payload.names?.length) {
    const corrected = applyNames(wasm, filename, bytes, payload.names);
    if (payload.edit) return { details: corrected.details };
    const generated: Generation = JSON.parse(wasm.generate("codemeta.json", corrected.bytes, Boolean(payload.archive)));
    return { ...generated, review: corrected.review };
  }
  if (payload.edit) return { details: JSON.parse(wasm.details(filename, bytes)) };
  return JSON.parse(wasm.generate(filename, bytes, Boolean(payload.archive)));
}

function rules(wasm: Wasm, version: string, name?: string) {
  const report: { rules: Rule[] } = JSON.parse(wasm.rules(version));
  if (name === undefined) return report;
  const rule = report.rules.find((rule) => rule.rule === name);
  if (!rule) throw new Error("Unknown rule. Choose a rule ID from the list.");
  return { schema_version: 1, rule };
}

function respond(wasm: Wasm, operation: string, payload: RequestPayload) {
  switch (operation) {
    case "generate":
      return generate(wasm, payload);
    case "lint":
      return lint(wasm, payload.filename ?? "codemeta.json", textBytes(payload.text ?? ""));
    case "validate":
      return batch(wasm, payload.files ?? {}, payload.format);
    case "check":
    case "write":
    case "init":
    case "export":
      return repository(wasm, operation, payload);
    case "rules":
    case "explain":
      return rules(wasm, payload.version ?? "", payload.rule);
    default:
      throw new Error("This operation is not available in the Playground.");
  }
}

worker.onmessage = async ({ data }: MessageEvent<WorkerRequest>) => {
  let wasm: Wasm;
  try {
    engine ??= load();
    wasm = await engine;
  } catch {
    engine = undefined;
    worker.postMessage({
      id: data.id,
      type: "load-error",
      message: "The converter could not load. Your draft is still here. Try again.",
    });
    return;
  }
  if (data.type === "warmup") {
    worker.postMessage({ type: "ready" });
    return;
  }
  try {
    const result = respond(wasm, data.operation ?? "generate", data.payload ?? {});
    worker.postMessage({ id: data.id, type: "result", result });
  } catch (error) {
    worker.postMessage({
      id: data.id,
      type: "input-error",
      error: error instanceof Error ? error.message : "The operation could not finish. Check your input and try again.",
    });
  }
};
