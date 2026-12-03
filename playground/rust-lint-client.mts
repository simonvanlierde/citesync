import type {
  ExportInput,
  ExportReport,
  GenerationInput,
  GenerationReport,
  LintBatchInput,
  LintBatchReport,
  LintInput,
  LintOperation,
  LintReply,
  LintReport,
  LintRequest,
  PlanInput,
  PlanReport,
  RulesResult,
} from "./rust-lint-protocol.mjs";

let worker: Worker | undefined;
let sequence = 0;

export async function lintInWasm(input: LintInput): Promise<LintReport | undefined> {
  // The Wasm string transport replaces lone UTF-16 surrogates. Give Python the original text instead.
  if (!input.text.isWellFormed()) return undefined;
  const result = await send({ kind: "single", input });
  return result?.kind === "single" ? result.report : undefined;
}

export async function lintBatchInWasm(input: LintBatchInput): Promise<LintBatchReport | undefined> {
  const files = Object.entries(input.files);
  if (!["json", "jsonl"].includes(input.format) || !files.length || files.length > 64) return undefined;
  if (
    files.some(
      ([name, text]) =>
        !/(?:^|\/)(?:(?:dataset\.)?codemeta\.json|CITATION\.cff)$/.test(name) ||
        !name.isWellFormed() ||
        !text.isWellFormed(),
    )
  )
    return undefined;
  const result = await send({ kind: "batch", input });
  return result?.kind === "batch" ? result.report : undefined;
}

export async function generateInWasm(input: GenerationInput): Promise<GenerationReport | undefined> {
  if (!input.text.isWellFormed()) return undefined;
  const result = await send({ kind: "generate", input });
  return result?.kind === "generate" ? result.report : undefined;
}

export async function exportInWasm(input: ExportInput): Promise<ExportReport | undefined> {
  const result = await send({ kind: "export", input });
  return result?.kind === "export" ? result.report : undefined;
}

export async function rulesInWasm(input: { rule?: string }): Promise<RulesResult | undefined> {
  const result = await send({ kind: "rules", input });
  return result?.kind === "rules" ? result.result : undefined;
}

export async function planInWasm(input: PlanInput): Promise<PlanReport | undefined> {
  const result = await send({ kind: "plan", input });
  return result?.kind === "plan" ? result.report : undefined;
}

function send(operation: LintOperation): Promise<LintReply | undefined> {
  worker ??= new Worker(new URL("./rust-lint-worker.mjs", import.meta.url), { type: "module" });
  const port = worker;
  const request: LintRequest = { id: ++sequence, ...operation };
  return new Promise((resolve) => {
    const timer = setTimeout(fail, 5_000);

    function finish(reply?: LintReply) {
      clearTimeout(timer);
      port.removeEventListener("message", receive);
      port.removeEventListener("messageerror", fail);
      port.removeEventListener("error", fail);
      resolve(reply);
    }

    function fail() {
      if (worker === port) {
        worker = undefined;
        port.terminate();
      }
      finish();
    }

    function receive({ data }: MessageEvent<LintReply>) {
      if (data.id === request.id) finish(data);
    }

    port.addEventListener("message", receive);
    port.addEventListener("messageerror", fail);
    port.addEventListener("error", fail);
    port.postMessage(request);
  });
}
