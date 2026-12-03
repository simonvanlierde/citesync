import buildInfo from "./generated/build-info.json";
import { citation, initSync, lint_report, rules } from "./generated/citesync_wasm.js";
import module from "./generated/citesync_wasm_bg.wasm";

initSync({ module });

export const engine = { lintReport: lint_report, rules, cite: citation };
export const options = buildInfo;
