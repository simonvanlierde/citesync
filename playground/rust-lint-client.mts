import type { LintInput, LintReply, LintReport, LintRequest } from "./rust-lint-protocol.mjs";

let worker: Worker | undefined;
let sequence = 0;

export async function lintInWasm(input: LintInput): Promise<LintReport | undefined> {
  // The Wasm string transport replaces lone UTF-16 surrogates. Give Python the original text instead.
  if (!input.text.isWellFormed()) return undefined;
  worker ??= new Worker(new URL("./rust-lint-worker.mjs", import.meta.url), { type: "module" });
  const port = worker;
  const request: LintRequest = { id: ++sequence, input };
  return new Promise((resolve) => {
    const timer = setTimeout(fail, 5_000);

    function finish(report?: LintReport) {
      clearTimeout(timer);
      port.removeEventListener("message", receive);
      port.removeEventListener("messageerror", fail);
      port.removeEventListener("error", fail);
      resolve(report);
    }

    function fail() {
      if (worker === port) {
        worker = undefined;
        port.terminate();
      }
      finish();
    }

    function receive({ data }: MessageEvent<LintReply>) {
      if (data.id === request.id) finish(data.report);
    }

    port.addEventListener("message", receive);
    port.addEventListener("messageerror", fail);
    port.addEventListener("error", fail);
    port.postMessage(request);
  });
}
