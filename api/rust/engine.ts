import buildInfo from "./generated/build-info.json";
import { Citation, initSync, Lint, rules } from "./generated/citesync_wasm.js";
import module from "./generated/citesync_wasm_bg.wasm";

initSync({ module });

// Wasm memory never shrinks and one engine serves every request of an isolate, so a report of
// repeated labels and key paths is cut while it is built. The CLI and Playground have no limit.
const REPORT_BYTES = 200_000;

export const engine = {
  lint(files: [string, string | undefined, Uint8Array][], format: string, version: string) {
    const lint = new Lint();
    try {
      for (const [label, filename, bytes] of files) lint.add(label, filename, bytes);
      return lint.report(format, version, REPORT_BYTES);
    } finally {
      lint.free();
    }
  },
  rules,
  citation: (identifier: string, format: string, preferred: boolean, openalex?: string) =>
    new Citation(identifier, format, preferred, openalex),
};
export const options = buildInfo;
