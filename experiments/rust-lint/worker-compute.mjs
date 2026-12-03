import {
  initSync,
  supports_adapter_lint,
  try_generate_json,
  try_lint_batch,
  try_lint_playground,
} from "./citesync_rust.js";
import module from "./citesync_rust_bg.wasm";

initSync({ module });

function scalarContext(text) {
  const record = JSON.parse(text);
  const context = record?.["@context"];
  // Compound contexts can produce different prefix diagnostics. Python also
  // recognizes non-ASCII decimal digits in its context-version pattern.
  if (typeof context === "string" && /^\p{ASCII}*$/u.test(context) && !("@graph" in record)) {
    return context;
  }
}

function lint({ filename, text }) {
  if (
    typeof filename !== "string" ||
    typeof text !== "string" ||
    !text.isWellFormed() ||
    text.startsWith("\uFEFF") ||
    text.includes("\r")
  ) {
    return undefined;
  }
  if (!supports_adapter_lint(filename) && (filename !== "codemeta.json" || scalarContext(text) === undefined)) {
    return undefined;
  }
  return try_lint_playground(filename, text);
}

function batchFile(entry) {
  if (!Array.isArray(entry) || entry.length !== 2) return false;
  const [file, text] = entry;
  // The CFF parser can accept YAML that Python reports as unreadable.
  if (
    typeof file !== "string" ||
    !file.isWellFormed() ||
    typeof text !== "string" ||
    !text.isWellFormed()
  ) {
    return false;
  }
  return supports_adapter_lint(file) || scalarContext(text) !== undefined;
}

function validate({ files, format }) {
  if ((format !== "json" && format !== "jsonl") || !Array.isArray(files) || !files.every(batchFile)) {
    return undefined;
  }
  // Use per-file findings in submission order so Python can render either format.
  const report = try_lint_batch(JSON.stringify(Object.fromEntries(files)), "jsonl");
  if (report === undefined) return undefined;
  const results = JSON.parse(report)
    .jsonl.trimEnd()
    .split("\n")
    .map((line) => JSON.parse(line));
  return JSON.stringify(results);
}

export default {
  async fetch(request) {
    if (request.method !== "POST" || new URL(request.url).pathname !== "/compute") {
      return new Response(null, { status: 404 });
    }
    try {
      const body = await request.json();
      let report;
      if (body.operation === "lint") {
        report = lint(body);
      } else if (body.operation === "validate") {
        report = validate(body);
      } else if (body.operation === "generate" && body.payload?.archive !== true) {
        // ZIP compressors can produce different bytes even for identical entries.
        report = try_generate_json(JSON.stringify(body.payload));
      }
      if (report !== undefined) {
        return new Response(report, { headers: { "content-type": "application/json" } });
      }
    } catch {
      // The reference router owns parsing diagnostics and errors.
    }
    return new Response(null, { status: 204 });
  },
};
