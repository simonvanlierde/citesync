import init, { create_dataset_json, plan_sync_json, render_metadata_json } from "./pkg/citesync_rust.js";

type Plan = { report: { file: string; findings: unknown[] }; replacement: string | null };
type Citation = { text: string; notes: string[] };
type Dataset = { text: string; skipped: { term: string; reason: string }[] };

function control<T extends Element>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) throw new Error(`Missing workspace control ${selector}`);
  return element;
}

function showNotes(list: HTMLUListElement, notes: string[]) {
  list.replaceChildren(
    ...notes.map((note) => {
      const item = document.createElement("li");
      item.textContent = note;
      return item;
    }),
  );
  list.hidden = notes.length === 0;
}

const sourceFormat = control<HTMLSelectElement>("#source-format");
const targetFormat = control<HTMLSelectElement>("#target-format");
const source = control<HTMLTextAreaElement>("#source");
const target = control<HTMLTextAreaElement>("#target");
const term = control<HTMLSelectElement>("#term");
const button = control<HTMLButtonElement>("#plan");
const status = control("#status");
const replacement = control<HTMLTextAreaElement>("#replacement");
const report = control("#report");
const exportButton = control<HTMLButtonElement>("#export");
const citationFormat = control<HTMLSelectElement>("#citation-format");
const citationOutput = control<HTMLTextAreaElement>("#citation-output");
const citationNotes = control<HTMLUListElement>("#citation-notes");
const exportStatus = control("#export-status");
const createButton = control<HTMLButtonElement>("#create-dataset");
const datasetVersion = control<HTMLSelectElement>("#dataset-version");
const datasetLicence = control<HTMLInputElement>("#dataset-licence");
const datasetOutput = control<HTMLTextAreaElement>("#dataset-output");
const datasetNotes = control<HTMLUListElement>("#dataset-notes");
const datasetStatus = control("#dataset-status");
const useDataset = control<HTMLButtonElement>("#use-dataset");

function updateSourceActions() {
  exportButton.disabled = !["codemeta.json", "dataset.codemeta.json"].includes(sourceFormat.value);
  createButton.disabled = sourceFormat.value !== "codemeta.json";
}

function showError(status: Element, error: unknown) {
  status.textContent = error instanceof Error ? error.message : String(error);
}

try {
  await init();
  status.textContent = "Ready";
  button.disabled = false;
  updateSourceActions();
  sourceFormat.addEventListener("change", updateSourceActions);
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
      showError(status, error);
    }
  });
  exportButton.addEventListener("click", () => {
    citationOutput.value = "";
    showNotes(citationNotes, []);
    try {
      const citation = JSON.parse(
        render_metadata_json(sourceFormat.value, source.value, citationFormat.value),
      ) as Citation;
      citationOutput.value = citation.text;
      showNotes(citationNotes, citation.notes);
      exportStatus.textContent = "Citation generated.";
    } catch (error) {
      showError(exportStatus, error);
    }
  });
  createButton.addEventListener("click", () => {
    datasetOutput.value = "";
    showNotes(datasetNotes, []);
    useDataset.disabled = true;
    try {
      const request = {
        source: source.value,
        version: datasetVersion.value || undefined,
        licence: datasetLicence.value.trim() || undefined,
      };
      const dataset = JSON.parse(create_dataset_json(JSON.stringify(request))) as Dataset;
      datasetOutput.value = dataset.text;
      showNotes(
        datasetNotes,
        dataset.skipped.map(({ term, reason }) => `${term}: ${reason}`),
      );
      datasetStatus.textContent = "Dataset record generated.";
      useDataset.disabled = false;
    } catch (error) {
      showError(datasetStatus, error);
    }
  });
  useDataset.addEventListener("click", () => {
    source.value = datasetOutput.value;
    sourceFormat.value = "dataset.codemeta.json";
    updateSourceActions();
    citationOutput.value = "";
    showNotes(citationNotes, []);
    exportStatus.textContent = "Using the generated dataset as the source.";
    citationFormat.focus();
  });
} catch {
  status.textContent = "The workspace could not load. Check that the Wasm build is served with this page.";
}
