import { initSync, try_generate_json, try_lint_playground } from "./citesync_rust.js";
import module from "./citesync_rust_bg.wasm";

initSync({ module });

function lint({ filename, text }) {
  if (
    filename !== "codemeta.json" ||
    typeof text !== "string" ||
    !text.isWellFormed() ||
    text.startsWith("\uFEFF") ||
    text.includes("\r")
  ) {
    return undefined;
  }
  const record = JSON.parse(text);
  if (record?.["@context"] !== "https://w3id.org/codemeta/4.0" || "@graph" in record) {
    return undefined;
  }
  return try_lint_playground(filename, text);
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
