import init, { try_lint_batch, try_lint_playground } from "./citesync_rust.js";
import type { LintBatchReport, LintReply, LintReport, LintRequest } from "./rust-lint-protocol.mjs";

const worker = self as DedicatedWorkerGlobalScope;
let runtime: ReturnType<typeof init> | undefined;

worker.onmessage = async ({ data }: MessageEvent<LintRequest>) => {
  const { id, kind, input } = data;
  let reply: LintReply = { id, kind };
  try {
    runtime ??= init();
    await runtime;
    // The Rust boundary declines inputs whose Python diagnostics it cannot preserve.
    if (kind === "single") {
      const report = try_lint_playground(input.filename, input.text);
      if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as LintReport };
    } else {
      const report = try_lint_batch(JSON.stringify(input.files), input.format);
      if (report !== undefined) reply = { id, kind, report: JSON.parse(report) as LintBatchReport };
    }
  } catch {
    runtime = undefined;
  }
  worker.postMessage(reply);
};
