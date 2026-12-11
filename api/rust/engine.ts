import buildInfo from "./generated/build-info.json";
import {
  arxiv_lookup_id,
  citation,
  citation_identifier,
  initSync,
  Lint,
  openalex_evidence,
  openalex_id,
  openalex_target,
  rules,
} from "./generated/citesync_wasm.js";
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
  cite: citation,
  arxivLookupId: arxiv_lookup_id,
  identify: citation_identifier,
  openalexId: openalex_id,
  openalexEvidence: openalex_evidence,
  openalexTarget: openalex_target,
};
export const options = buildInfo;
