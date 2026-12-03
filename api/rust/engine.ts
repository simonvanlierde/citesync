import buildInfo from "./generated/build-info.json";
import {
  arxiv_lookup_id,
  citation,
  citation_identifier,
  initSync,
  lint_report,
  openalex_evidence,
  openalex_id,
  openalex_target,
  rules,
} from "./generated/citesync_wasm.js";
import module from "./generated/citesync_wasm_bg.wasm";

initSync({ module });

export const engine = {
  lintReport: lint_report,
  rules,
  cite: citation,
  arxivLookupId: arxiv_lookup_id,
  identify: citation_identifier,
  openalexId: openalex_id,
  openalexEvidence: openalex_evidence,
  openalexTarget: openalex_target,
};
export const options = buildInfo;
