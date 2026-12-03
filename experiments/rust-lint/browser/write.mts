import init, { plan_sync_json } from "./pkg/citesync_rust.js";

type Plan = { report: { file: string; findings: unknown[] }; replacement: string | null };

const sourceFormat = document.querySelector<HTMLSelectElement>("#source-format");
const targetFormat = document.querySelector<HTMLSelectElement>("#target-format");
const source = document.querySelector<HTMLTextAreaElement>("#source");
const target = document.querySelector<HTMLTextAreaElement>("#target");
const term = document.querySelector<HTMLSelectElement>("#term");
const button = document.querySelector<HTMLButtonElement>("#plan");
const status = document.querySelector("#status");
const replacement = document.querySelector<HTMLTextAreaElement>("#replacement");
const report = document.querySelector("#report");

if (!sourceFormat || !targetFormat || !source || !target || !term || !button || !status || !replacement || !report) {
  throw new Error("Missing editor controls");
}

try {
  await init();
  status.textContent = "Ready";
  button.disabled = false;
  button.addEventListener("click", () => {
    replacement.value = "";
    report.textContent = "";
    try {
      const request = {
        source_path: sourceFormat.value,
        source_text: source.value,
        target_path: targetFormat.value,
        target_text: target.value,
        terms: [term.value],
        write: true,
      };
      const plan = JSON.parse(plan_sync_json(JSON.stringify(request))) as Plan;
      replacement.value = plan.replacement ?? "";
      report.textContent = JSON.stringify(plan.report, null, 2);
      status.textContent = plan.replacement === null ? "No replacement proposed." : "Replacement proposed.";
    } catch (error) {
      status.textContent = error instanceof Error ? error.message : String(error);
    }
  });
} catch {
  status.textContent = "The editor could not load. Check that the Wasm build is served with this page.";
}
