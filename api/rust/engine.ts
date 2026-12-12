import buildInfo from "./generated/build-info.json";
import { Citation, initSync, Lint, rules } from "./generated/citesync_wasm.js";
import module from "./generated/citesync_wasm_bg.wasm";

initSync({ module });

export const engine = {
  lint(files: [string, string | undefined, Uint8Array][], format: string, version: string) {
    const lint = new Lint();
    try {
      for (const [label, filename, bytes] of files) lint.add(label, filename, bytes);
      return lint.report(format, version);
    } finally {
      lint.free();
    }
  },
  rules,
  citation: (identifier: string, format: string, preferred: boolean, openalex?: string) =>
    new Citation(identifier, format, preferred, openalex),
};
export const options = buildInfo;
