import init, { try_lint_playground } from "./citesync_rust.js";
import type { LintReply, LintReport, LintRequest } from "./rust-lint-protocol.mjs";

const worker = self as DedicatedWorkerGlobalScope;
let runtime: ReturnType<typeof init> | undefined;

worker.onmessage = async ({ data: { id, input } }: MessageEvent<LintRequest>) => {
  const reply: LintReply = { id };
  try {
    runtime ??= init();
    await runtime;
    // The Rust boundary declines inputs whose Python diagnostics it cannot preserve.
    const report = try_lint_playground(input.filename, input.text);
    if (report !== undefined) reply.report = JSON.parse(report) as LintReport;
  } catch {
    runtime = undefined;
  }
  worker.postMessage(reply);
};
