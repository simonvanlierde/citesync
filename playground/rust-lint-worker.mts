import init, { try_lint_batch, try_lint_playground } from "./citesync_rust.js";
import type {
  ExportReport,
  GenerationReport,
  LintBatchReport,
  LintReply,
  LintReport,
  LintRequest,
  PlanReport,
  RulesResult,
} from "./rust-lint-protocol.mjs";

const worker = self as DedicatedWorkerGlobalScope;
let runtime: ReturnType<typeof init> | undefined;
let writer: ReturnType<typeof loadWriter> | undefined;

async function loadWriter() {
  const exports = await import("./writer/citesync_rust.js");
  await exports.default();
  return exports;
}

worker.onmessage = async ({ data }: MessageEvent<LintRequest>) => {
  const { id, kind, input } = data;
  let reply: LintReply = { id, kind };
  try {
    if (kind === "rules") {
      writer ??= loadWriter();
      const { rules_operation_json } = await writer;
      reply = { id, kind, result: JSON.parse(rules_operation_json(input.rule)) as RulesResult };
    } else if (kind === "plan") {
      writer ??= loadWriter();
      const { try_repository_plan_json } = await writer;
      const report = try_repository_plan_json(input.operation, JSON.stringify(input.payload));
      if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as PlanReport };
    } else if (kind === "export") {
      writer ??= loadWriter();
      const { try_repository_export_json } = await writer;
      const report = try_repository_export_json(JSON.stringify(input));
      if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as ExportReport };
    } else if (kind === "generate") {
      writer ??= loadWriter();
      const { try_generate_json } = await writer;
      const report = try_generate_json(JSON.stringify(input));
      if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as GenerationReport };
    } else {
      const codeMeta = (file: string) => /(?:^|\/)(?:dataset\.)?codemeta\.json$/.test(file);
      const needsWriter = kind === "single" ? !codeMeta(input.filename) : !Object.keys(input.files).every(codeMeta);
      if (needsWriter) writer ??= loadWriter();
      else runtime ??= init();
      const api = needsWriter ? await writer : undefined;
      if (!needsWriter) await runtime;
      // The Rust boundary declines inputs whose Python diagnostics it cannot preserve.
      if (kind === "single") {
        if (input.filename.isWellFormed() && input.text.isWellFormed()) {
          const report = (api?.try_lint_playground ?? try_lint_playground)(input.filename, input.text);
          if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as LintReport };
        }
      } else {
        const report = (api?.try_lint_batch ?? try_lint_batch)(JSON.stringify(input.files), input.format);
        if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as LintBatchReport };
      }
    }
  } catch {
    writer = undefined;
    runtime = undefined;
  }
  worker.postMessage(reply);
};
