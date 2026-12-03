import { detectFormats } from "./detect.mjs";
import { propertyLines } from "./locations.mjs";
import { fieldLookup } from "./lookup.mjs";
import { byName, picker } from "./picker.mjs";
import { installWorkflows } from "./workflows.mjs";

fieldLookup();

const $ = (selector) => document.querySelector(selector);
const wasmEnabled = document.documentElement.hasAttribute("data-wasm-lint");
const wasmPreview = wasmEnabled && document.documentElement.hasAttribute("data-wasm-preview");
let previewConversion = false;
let mode = "file";
let selected = "CITATION.cff";
let result;
let revision = 0;
let sequence = 0;
let worker;
let pending;
let timeout;
let ready = false;
let busy = false;
let debounce;
let startupTimeout;
let queued = false;
let blocked = false;
let namesDraft;
let reviewNames;
let namesChecked; // the review names the person marked as right, so the box stays closed for them
let corrected; // { originals, names }: corrections that apply again while the same names come back
let resultRevision = -1;
let fileHint;
let originalFile;
let fileRead = 0;
let exampleText;
let sourceEdited = false;
let sourceAddress;
let sourceLineCount = 1;
const markedLines = new Map();
let formDocument = {};
let formSnapshot;
let savedNames;
let modeTransition = 0;
let lintRun = 0;
let lintLine; // the last run as a `citesync lint --format jsonl` line
let lintFetch; // { controller, timer } of the running Fetch
const transfers = new Map();
const filenames = [
  "CITATION.cff",
  "codemeta.json",
  ".zenodo.json",
  "pyproject.toml",
  "Cargo.toml",
  "package.json",
  "composer.json",
  "pom.xml",
  "PKG-INFO",
  "METADATA",
  "DESCRIPTION",
  "Project.toml",
  "JuliaProject.toml",
  "typst.toml",
  "_extension.yml",
  "_extension.yaml",
  "ro-crate-metadata.json",
  "croissant.json",
];
const outputLabels = {
  "CITATION.cff": "CITATION.cff — GitHub citation",
  "codemeta.json": "codemeta.json — Software metadata",
  ".zenodo.json": ".zenodo.json — Zenodo deposit",
  "citation.bib": "citation.bib — BibTeX",
  "citation.csl.json": "citation.csl.json — CSL-JSON",
  "citation.apa.txt": "citation.apa.txt — APA reference",
  "schema.jsonld": "schema.jsonld — Website structured data",
  "citation.datacite.xml": "citation.datacite.xml — DataCite metadata",
  "citation.ris": "citation.ris — RIS reference",
  "citation.enw": "citation.enw — EndNote reference",
};
const templateLabels = {
  "pyproject.toml": "Python",
  "Cargo.toml": "Rust",
  "package.json": "JavaScript",
  DESCRIPTION: "R",
  "Project.toml": "Julia",
  "typst.toml": "Typst",
  "_extension.yml": "Quarto",
};
const examples = JSON.parse($("#examples").content.textContent);

let hasRendered = false;
let arrivalLine;
let arrivalTimer;
const copyTimers = new WeakMap();
function flashCopied(button) {
  if (!button.dataset.label) button.dataset.label = button.textContent;
  clearTimeout(copyTimers.get(button));
  button.dataset.copied = "true";
  button.textContent = "Copied";
  copyTimers.set(
    button,
    setTimeout(() => {
      button.dataset.copied = "false";
      button.textContent = button.dataset.label;
    }, 1800),
  );
}
function flashOutput() {
  const output = $("#output");
  delete output.dataset.updated;
  void output.offsetWidth;
  output.dataset.updated = "true";
}
function announce(text, { error = false, inputError = false, notice = error } = {}) {
  if ($("#message").textContent !== text) $("#message").textContent = text;
  $("#message").dataset.error = String(error);
  $("#message").dataset.notice = String(notice);
  $("#message").setAttribute("role", error ? "alert" : "status");
  $("#input").setAttribute("aria-invalid", String(inputError && mode === "file"));
}
function progress(waiting) {
  const initialLoad = waiting && !result;
  $("#empty-result").hidden = Boolean(result) || waiting;
  $("#output-panel").hidden = !result && !initialLoad;
  $("#output-panel").dataset.loading = String(initialLoad);
  if (initialLoad) {
    $("#output-choice").hidden = true;
    $("#output").textContent = "Preparing citation preview…";
  }
  $("#status").dataset.notice = "false";
  $("#status").textContent = waiting && result ? "Updating preview…" : "";
  $("#output-panel").setAttribute("aria-busy", String(waiting));
}
function exportsEnabled(enabled) {
  $("#export-ready").hidden = !enabled;
  for (const id of ["zip", "copy", "download"]) $(`#${id}`).disabled = !enabled;
}
function invalidate(resetNames = true) {
  progress(false);
  revision++;
  queued = false;
  clearTimeout(debounce);
  exportsEnabled(false);
  if (resetNames) {
    namesDraft = undefined;
    $("#name-review").hidden = true;
  }
  if (result) {
    $("#output-panel").dataset.stale = "true";
  }
  if (!blocked) announce("");
  invalidateLint();
  sourceLineCount = $("#input").value.split("\n").length;
  updateGutter();
  debounce = setTimeout(refresh, 350);
}
function authorRow({ given = "", family = "", metadata = {}, organization = false } = {}) {
  const row = document.createElement("fieldset");
  row.className = "author-row";
  row.authorData = { metadata, organization };
  const index = ++sequence;
  const legend = document.createElement("legend");
  legend.textContent = "Author";
  row.append(legend);
  const fields = document.createElement("div");
  fields.className = "fields";
  for (const [key, label, value] of [
    ["given", "Given names", given],
    ["family", "Family names", family],
  ]) {
    const container = document.createElement("div");
    const name = document.createElement("label");
    name.htmlFor = `author-${index}-${key}`;
    name.textContent = organization && key === "family" ? "Organisation name" : label;
    const input = document.createElement("input");
    input.id = name.htmlFor;
    input.dataset.part = key;
    input.value = value;
    input.maxLength = 500;
    input.autocomplete = "off";
    if (key === "family") input.required = true;
    container.hidden = organization && key === "given";
    container.append(name, input);
    fields.append(container);
  }
  const remove = document.createElement("button");
  remove.type = "button";
  remove.className = "link danger-link";
  remove.textContent = "Remove author";
  remove.addEventListener("click", () => {
    if ($("#authors").children.length === 1) {
      announce("Keep at least one author.", { error: true });
      return;
    }
    row.remove();
    invalidate();
    $("#add-author").focus();
  });
  row.append(fields, remove);
  $("#authors").append(row);
}
function sourceText() {
  const value = $("#input").value;
  return originalFile?.value === value ? originalFile.text : value;
}
function payload({ check = false } = {}) {
  if (mode === "file") {
    const text = sourceText();
    if (!text.trim()) {
      if (!check) {
        $("#detected-format").textContent = "";
        announce("Paste or open metadata to see your citation files.");
      }
      return;
    }
    let filename = $("#source-format").value;
    if (filename === "auto") {
      const candidates = fileHint ? [fileHint] : detectFormats(text);
      if (check) {
        if (candidates.length > 1) return;
        return { filename: candidates[0] || "codemeta.json", text };
      }
      if (candidates.length !== 1) {
        $("#detected-format").textContent = candidates.length
          ? `Could be ${candidates.join(" or ")}. Choose a filename above.`
          : "Format not recognised yet. Keep typing or choose a filename above.";
        announce("");
        return;
      }
      [filename] = candidates;
      $("#detected-format").textContent = `Detected ${filename}`;
    } else {
      if (!check) $("#detected-format").textContent = `Using ${filename}`;
    }
    return { filename, text };
  }
  const details = formDetails();
  if (check) return { details, draft: true };
  for (const field of $("#form-panel").querySelectorAll("[aria-invalid]")) field.removeAttribute("aria-invalid");
  if (!details.title.trim() || details.authors.some((author) => !author.family.trim())) {
    if (!details.title.trim()) $("#title").setAttribute("aria-invalid", "true");
    for (const input of $("#authors").querySelectorAll('[data-part="family"]')) {
      if (!input.value.trim()) input.setAttribute("aria-invalid", "true");
    }
    announce("Enter a software title and each author’s family name to see your files.", { notice: true });
    return;
  }
  if (!$("#form-panel").checkValidity()) {
    if (!$("#repo").checkValidity()) $("#repo").setAttribute("aria-invalid", "true");
    announce("Enter a complete repository URL, such as https://example.org/project.", { notice: true });
    return;
  }
  return { details };
}
function syncRuntime() {
  $("#runtime").hidden = ready || blocked || (wasmEnabled && !worker);
}
function startWorker() {
  $("#runtime").textContent = "Loading the converter from cdn.jsdelivr.net… You can keep\u00a0editing.";
  const current = new Worker(new URL("./worker.mjs", import.meta.url), { type: "module" });
  worker = current;
  startupTimeout = setTimeout(failedPythonLoad, 90000);
  syncRuntime();
  current.onmessage = ({ data }) => {
    if (worker !== current) return;
    if (data.type === "setup") {
      $("#runtime").textContent = "Finishing converter setup… You can keep\u00a0editing.";
      return;
    }
    if (data.type === "ready") {
      clearTimeout(startupTimeout);
      ready = true;
      syncRuntime();
      $("#version-label").textContent = data.version;
      return;
    }
    if (data.type === "load-error") return failedPythonLoad();
    const transfer = transfers.get(data.id);
    if (transfer) {
      clearTimeout(transfer.timer);
      transfers.delete(data.id);
      if (data.type === "input-error") transfer.reject(Object.assign(new Error(data.error), { input: true }));
      else transfer.resolve(data.result);
      return;
    }
    finishGeneration(data);
  };
  current.onerror = (event) => {
    event.preventDefault();
    if (worker === current) failedPythonLoad();
  };
}
function finishGeneration(data) {
  if (!pending || data.id !== pending.id) return;
  clearTimeout(timeout);
  busy = false;
  const request = pending;
  pending = undefined;
  if (request.revision !== revision) {
    if (queued) generate();
    return;
  }
  progress(false);
  if (data.type === "input-error") {
    announce(data.error, { error: true, inputError: true });
    return;
  }
  result = data.result;
  resultRevision = request.revision;
  render();
  if (request.archive && result.zip)
    download(
      Uint8Array.from(atob(result.zip), (char) => char.charCodeAt(0)),
      "citesync-files.zip",
      "application/zip",
    );
}
function stopPythonWorker() {
  for (const transfer of transfers.values()) {
    clearTimeout(transfer.timer);
    transfer.reject(new Error("The converter could not load. Your input is still here. Try again."));
  }
  transfers.clear();
  clearTimeout(startupTimeout);
  worker?.terminate();
  worker = undefined;
  ready = false;
  syncRuntime();
}
function failedPythonLoad(message) {
  // A retired Python worker cannot cancel a Wasm request or block a newer draft.
  if (wasmEnabled && pending && (pending.inWasm || pending.revision !== revision)) {
    stopPythonWorker();
    if (!pending.inWasm) finishGeneration({ id: pending.id });
    return;
  }
  failedLoad(message);
}
function failedLoad(
  message = "The converter could not load. Your input is still here. Check your connection, then retry.",
) {
  progress(false);
  clearTimeout(timeout);
  blocked = true;
  stopPythonWorker();
  busy = false;
  pending = undefined;
  $("#runtime").hidden = true;
  announce(message, { error: true });
  $("#retry").hidden = false;
  syncExports();
}
function generate(archive = false) {
  progress(false);
  if (blocked && !wasmEnabled) return;
  const request = payload();
  if (!request) return;
  request.archive = archive;
  if (namesDraft) {
    if (namesDraft.some((name) => !name.family.trim())) {
      announce("Add each reviewed family name to update the preview.", { notice: true });
      return;
    }
    request.names = namesDraft;
  }
  // Keep the shipped ZIP bytes. The local preview also tests the Rust archive.
  const inWasm = wasmEnabled && (wasmPreview || !archive) && request.filename === "codemeta.json" && !request.names;
  if (blocked && !inWasm) return;
  progress(true);
  if (busy) {
    queued = true;
    return;
  }
  queued = false;
  busy = true;
  exportsEnabled(false);
  $("#retry").hidden = true;
  pending = { id: ++sequence, revision, archive, inWasm };
  timeout = setTimeout(failedLoad, 90000);
  void runGeneration(pending.id, request);
}
async function runGeneration(id, request) {
  if (pending.inWasm) {
    let report;
    try {
      const { generateInWasm } = await import("./rust-lint-client.mjs");
      report = await generateInWasm(request);
    } catch {
      // The Python worker still handles unsupported inputs and Wasm load failures.
    }
    if (pending?.id !== id) return;
    if (pending.revision === revision && report !== undefined && blocked) {
      blocked = false;
      announce("");
    }
    if (pending.revision !== revision || report !== undefined) {
      finishGeneration({ id, result: report });
      return;
    }
  }
  if (blocked) return failedLoad();
  pending.inWasm = false;
  if (!worker) startWorker();
  worker.postMessage({ id, payload: request });
}
function syncExports() {
  if (!result) return exportsEnabled(false);
  const errors = result.findings.some((finding) => finding.severity === "error");
  const current = resultRevision === revision && !busy;
  // The prebuilt archive is already complete and does not need the converter.
  exportsEnabled(current && !errors && (!blocked || Boolean(result.zip && !namesDraft)));
  if (!current) return;
  $("#status").dataset.notice = String(errors);
  $("#status").textContent = errors ? "Resolve the conversion problems before exporting." : "";
}
function isTemplate() {
  return selected in result.templates;
}
function selectOutput(filename, { animate = false } = {}) {
  selected = filename;
  $("#output-file").value = filename;
  $("#output").textContent = isTemplate() ? result.templates[filename] : result.files[filename];
  for (const button of $("#quick-formats").querySelectorAll(".quick-format")) {
    button.setAttribute("aria-pressed", String(button.dataset.format === filename));
  }
  if (animate) flashOutput();
  $("#filename-note").hidden = filename !== ".zenodo.json";
  $("#template-warning").hidden = !isTemplate();
  $("#zip").hidden = isTemplate();
  $("#template-notes").replaceChildren(
    ...result.template_notes
      .filter((note) => note.startsWith(`${filename}:`))
      .map((note) => {
        const item = document.createElement("li");
        item.textContent = note;
        return item;
      }),
  );
}
function render() {
  const animate = hasRendered;
  hasRendered = true;
  $("#empty-result").hidden = true;
  $("#output-panel").dataset.loading = "false";
  for (const id of ["output-choice", "output-panel", "exports"]) $(`#${id}`).hidden = false;
  $("#output-panel").dataset.stale = "false";
  const outputNames = [...Object.keys(result.files).sort(byName), ...Object.keys(result.templates).sort(byName)];
  if (
    [...$("#output-file").options]
      .filter((option) => !option.disabled)
      .map((option) => option.value)
      .join() !== outputNames.join()
  ) {
    $("#output-file").replaceChildren();
    for (const [label, files] of [
      ["Citation files", result.files],
      ["Package templates · incomplete", result.templates],
    ]) {
      const group = document.createElement("optgroup");
      group.label = label;
      for (const filename of Object.keys(files).sort(byName)) {
        group.append(
          new Option(
            label === "Citation files"
              ? outputLabels[filename] || filename
              : `${filename} — ${templateLabels[filename] || "package"} (incomplete)`,
            filename,
          ),
        );
      }
      $("#output-file").append(group);
    }
  }
  selectOutput(outputNames.includes(selected) ? selected : "CITATION.cff", { animate });
  $("#name-review").hidden = result.review.length === 0;
  reviewNames = result.review.map(({ original }) => original).join("\n");
  // a source edit drops the corrections, so those for the same names come back and convert again
  const restored = !namesDraft && corrected?.originals === reviewNames;
  if (restored) namesDraft = corrected.names;
  if (!namesDraft) {
    const checked = namesChecked === reviewNames;
    const uncertain = result.review.some(
      ({ original }) =>
        // one Latin-script word is a family name or an organisation; an unspaced CJK name is caught below
        original.trim().split(/\s+/).length > 2 ||
        /[,;.\d]|\p{Script=Han}|\p{Script=Hangul}|\p{Script=Hiragana}|\p{Script=Katakana}/u.test(original),
    );
    $("#name-review").open = uncertain && !checked;
    $("#review-title").textContent = checked
      ? `Author names · ${result.review.length} checked`
      : uncertain
        ? "Check the name split (optional)"
        : "Author names";
  }
  if (!namesDraft || restored) {
    $("#review-fields").replaceChildren();
    for (const [index, name] of result.review.entries()) {
      const group = document.createElement("fieldset");
      const legend = document.createElement("legend");
      legend.className = "name-original";
      legend.textContent = name.original;
      group.append(legend);
      const fields = document.createElement("div");
      fields.className = "fields";
      for (const [part, label] of [
        ["given", "Given names"],
        ["family", "Family names"],
      ]) {
        const container = document.createElement("div");
        const text = document.createElement("label");
        text.htmlFor = `review-${index}-${part}`;
        text.textContent = label;
        const input = document.createElement("input");
        input.id = text.htmlFor;
        input.value = (namesDraft?.[index] ?? name)[part];
        input.dataset.part = part;
        input.maxLength = 500;
        container.append(text, input);
        fields.append(container);
      }
      group.append(fields);
      $("#review-fields").append(group);
    }
  }
  const errors = result.findings.filter((finding) => finding.severity === "error");
  const notes = [
    ...result.notes,
    ...result.findings
      .filter((finding) => finding.severity !== "info")
      .map((finding) => `${finding.file ? `${finding.file}: ` : ""}${finding.message} ${finding.help}`),
  ];
  $("#notes").replaceChildren(
    ...notes.map((note) => {
      const item = document.createElement("li");
      item.textContent = note;
      return item;
    }),
  );
  $("#details-notes").hidden = notes.length === 0;
  $("#details-notes").open = errors.length > 0;
  syncExports();
  announce("");
  if (restored) invalidate(false);
}
function download(content, filename, type) {
  const blob = new Blob([content], { type });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
let pendingReplace;
let lastCleared;
function dismissConfirm() {
  pendingReplace = undefined;
  $("#discard-confirm").hidden = true;
}
function hideUndo() {
  lastCleared = undefined;
  $("#clear-undo").hidden = true;
}
function confirmReplace(action) {
  dismissConfirm();
  hideUndo();
  if (!sourceEdited || !$("#input").value) {
    action();
    return true;
  }
  pendingReplace = action;
  $("#source-more").open = false;
  $("#discard-confirm").hidden = false;
  $("#discard-cancel").focus();
  return false;
}
$("#discard-proceed").addEventListener("click", () => {
  const action = pendingReplace;
  dismissConfirm();
  action?.();
});
$("#discard-cancel").addEventListener("click", () => {
  dismissConfirm();
  $("#input").focus();
});
$("#discard-confirm").addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  event.preventDefault();
  dismissConfirm();
  $("#input").focus();
});
async function openFile(file) {
  if (!file) return;
  const read = ++fileRead;
  const inputRevision = revision;
  const current = () => read === fileRead && inputRevision === revision;
  $("#file-picker").value = "";
  if (file.size > 1000000) {
    announce("Choose a metadata file smaller than 1 MB.", { error: true });
    return;
  }
  try {
    const content = await file.arrayBuffer();
    if (!current()) return;
    const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(content);
    confirmReplace(() => loadSource(text, file.name));
  } catch {
    if (!current()) return;
    announce("The file could not be read as UTF-8 text. Check its encoding, then try again.", { error: true });
  }
}
function formDetails() {
  const details = Object.fromEntries(new FormData($("#form-panel")));
  details.document = formDocument;
  details.authors = [...$("#authors").children].map((row) => ({
    ...row.authorData,
    ...Object.fromEntries([...row.querySelectorAll("input")].map((input) => [input.dataset.part, input.value])),
  }));
  return details;
}
function fillForm(details) {
  for (const input of $("#form-panel").querySelectorAll("input[name]")) {
    input.value = details[input.name] || "";
  }
  formDocument = details.document;
  $("#authors").replaceChildren();
  for (const author of details.authors) authorRow(author);
  if (!details.authors.length) authorRow();
}
function transferRequest(payload, operation = "generate") {
  if (blocked)
    return Promise.reject(new Error("The converter is unavailable. Your draft is kept; retry to switch views."));
  if (!worker) startWorker();
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    const timer = setTimeout(() => {
      transfers.delete(id);
      const message = "The converter timed out. Your input is still here. Try again.";
      reject(Object.assign(new Error(message), { timeout: true }));
      failedPythonLoad(message);
    }, 90000);
    transfers.set(id, { resolve, reject, timer });
    worker.postMessage({ id, operation, payload });
  });
}
installWorkflows(async (operation, payload) => {
  if (operation === "validate" && wasmEnabled) {
    const report = await tryWasmLint(payload, true);
    if (report !== undefined) return report;
  }
  if (wasmEnabled && (operation === "export" || (wasmPreview && ["check", "write", "init"].includes(operation)))) {
    try {
      const { exportInWasm, planInWasm } = await import("./rust-lint-client.mjs");
      const result = operation === "export" ? await exportInWasm(payload) : await planInWasm({ operation, payload });
      if (result !== undefined) return result;
    } catch {
      // Other repositories still use the Python worker.
    }
  }
  if ((operation === "rules" || operation === "explain") && wasmEnabled) {
    let result;
    try {
      const { rulesInWasm } = await import("./rust-lint-client.mjs");
      result = await rulesInWasm(payload);
    } catch {
      // If Wasm failed to load, the existing worker still supplies the registry.
    }
    if (result?.error) throw new Error(result.error);
    if (result?.report) return result.report;
  }
  if (blocked) blocked = false;
  return transferRequest(payload, operation);
}, download);
function showMode(entry, resetNames = true) {
  mode = entry;
  for (const other of ["file", "form"]) {
    const active = other === entry;
    $(`#${other}-panel`).hidden = !active;
    $(`#${other}-tab`).setAttribute("aria-selected", String(active));
    $(`#${other}-tab`).tabIndex = active ? 0 : -1;
  }
  $("#file-actions").hidden = entry !== "file";
  $("#source-more").open = false;
  $("#empty-file-hint").hidden = entry !== "file";
  $("#empty-form-hint").hidden = entry !== "form";
  $("#empty-example").hidden = entry !== "file";
  syncPreviewControl();
  invalidate(resetNames);
}
async function setMode(entry) {
  const transition = ++modeTransition;
  if (mode === entry) {
    if (!blocked) announce("");
    return;
  }
  const sourceRevision = revision;
  const stillCurrent = () => transition === modeTransition && sourceRevision === revision;
  if (entry === "form") {
    savedNames = namesDraft;
    const request = $("#input").value.trim() ? payload() : undefined;
    if (request) {
      announce("Opening project details…");
      try {
        const response = await transferRequest({
          ...request,
          ...(namesDraft ? { names: namesDraft } : {}),
          edit: true,
        });
        if (!stillCurrent()) return;
        fillForm(response.details);
      } catch (error) {
        if (!stillCurrent()) return;
        formSnapshot = JSON.stringify(formDetails());
        showMode(entry);
        announce(`${error.message} Your file draft is kept in Use a file.`, { notice: true });
        return;
      }
    }
    formSnapshot = JSON.stringify(formDetails());
    showMode(entry);
    if (!request && $("#input").value.trim()) {
      announce("Choose the file format in Use a file to import it. Your file and previous details are kept.", {
        notice: true,
      });
    }
    return;
  }
  const details = formDetails();
  if (JSON.stringify(details) === formSnapshot) {
    namesDraft = savedNames;
    showMode(entry, false);
    return;
  }
  announce("Opening the file draft…");
  try {
    const response = await transferRequest({ details, draft: true });
    if (!stillCurrent()) return;
    loadSource(response.draft, "codemeta.json", { edited: true });
    $("#source-format").value = "codemeta.json";
    $("#source-format").dispatchEvent(new Event("change"));
  } catch (error) {
    if (stillCurrent()) announce(error.message, { notice: true });
  }
}
for (const entry of ["file", "form"]) {
  $(`#${entry}-tab`).addEventListener("click", () => setMode(entry));
}
for (const list of document.querySelectorAll('[role="tablist"]')) {
  list.addEventListener("keydown", (event) => {
    const tabs = [...list.querySelectorAll('[role="tab"]')];
    const index = tabs.indexOf(document.activeElement);
    if (index < 0 || !["ArrowRight", "ArrowLeft", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const next =
      event.key === "Home"
        ? 0
        : event.key === "End"
          ? tabs.length - 1
          : (index + (event.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length;
    for (const tab of tabs) tab.tabIndex = tab === tabs[next] ? 0 : -1;
    tabs[next].focus();
    if (list.id !== "entry-tabs") tabs[next].click();
  });
}
$("#input").addEventListener("input", () => {
  dismissConfirm();
  hideUndo();
  sourceEdited = true;
  $("#source-name").textContent = "Source file";
  originalFile = undefined;
  exampleText = undefined;
  fileHint = undefined;
  sourceAddress = undefined;
  clearPermalink();
  $("#clear-input").hidden = !$("#input").value.length;
  invalidate();
});
$("#clear-input").addEventListener("click", () => {
  confirmReplace(() => {
    const text = sourceText();
    if (text) {
      lastCleared = {
        text,
        filename: fileHint,
        format: $("#source-format").value,
        edited: sourceEdited,
        example: Boolean(exampleText),
        address: sourceAddress,
      };
    }
    sourceEdited = false;
    $("#source-name").textContent = "Source file";
    $("#example-cue").hidden = true;
    originalFile = undefined;
    exampleText = undefined;
    fileHint = undefined;
    sourceAddress = undefined;
    clearPermalink();
    $("#source-more").open = false;
    $("#input").value = "";
    $("#clear-input").hidden = true;
    result = undefined;
    for (const id of [
      "output-choice",
      "output-panel",
      "exports",
      "filename-note",
      "template-warning",
      "details-notes",
    ]) {
      $(`#${id}`).hidden = true;
    }
    if (lastCleared) $("#clear-undo").hidden = false;
    invalidate();
    $("#input").focus();
  });
});
$("#undo-clear").addEventListener("click", () => {
  if (!lastCleared) return;
  const saved = lastCleared;
  hideUndo();
  loadSource(saved.text, saved.filename, { example: saved.example, address: saved.address, edited: saved.edited });
  if (saved.format && saved.format !== "auto") {
    $("#source-format").value = saved.format;
    $("#source-format").dispatchEvent(new Event("change"));
  }
  $("#input").focus();
});
$("#source-format").addEventListener("change", () => {
  const filename = $("#source-format").value;
  if (exampleText !== undefined && $("#input").value === exampleText && filename !== "auto" && filename in examples) {
    originalFile = undefined;
    fileHint = filename;
    exampleText = examples[filename];
    $("#input").value = exampleText;
  }
  invalidate();
});
$("#form-panel").addEventListener("input", () => invalidate());
$("#form-panel").addEventListener("submit", (event) => {
  event.preventDefault();
  refresh();
});
$("#retry").addEventListener("click", () => {
  blocked = false;
  $("#retry").hidden = true;
  if (!wasmEnabled) {
    startWorker();
    worker.postMessage({ type: "warmup" });
  }
  refresh();
});
$("#add-author").addEventListener("click", () => {
  authorRow();
  invalidate();
  $("#authors").lastElementChild.querySelector("input").focus();
});
$("#review-fields").addEventListener("input", () => {
  namesDraft = [...$("#review-fields").children].map((row) =>
    Object.fromEntries([...row.querySelectorAll("input")].map((input) => [input.dataset.part, input.value])),
  );
  corrected = { originals: reviewNames, names: namesDraft };
  invalidate(false);
});
function namesRight() {
  namesChecked = reviewNames;
  $("#review-title").textContent = `Author names · ${reviewNames.split("\n").length} checked`;
}
$("#review-title").addEventListener("click", () => {
  if ($("#name-review").open) namesRight(); // closing the box counts as checking the names
});
$("#names-right").addEventListener("click", () => {
  namesRight();
  $("#name-review").open = false;
  $("#review-title").focus();
});
function loadSource(text, filename, { example = false, address, edited = false } = {}) {
  dismissConfirm();
  hideUndo();
  sourceEdited = edited;
  $("#source-more").open = false;
  const input = $("#input");
  input.value = text;
  input.setSelectionRange(0, 0);
  input.scrollTop = 0;
  $("#clear-input").hidden = !text.length;
  originalFile = { text, value: input.value };
  exampleText = example ? input.value : undefined;
  $("#source-name").textContent = example ? "Fictional example" : "Source file";
  $("#example-cue").hidden = !example;
  fileHint = filenames.includes(filename) ? filename : undefined;
  sourceAddress = address;
  $("#source-format").value = "auto";
  $("#source-format").dispatchEvent(new Event("change"));
  if (!address) clearPermalink();
  if (mode !== "file") showMode("file");
}
function loadExample({ focus = false } = {}) {
  return confirmReplace(() => {
    const chosen = $("#source-format").value;
    const filename = chosen === "auto" ? "codemeta.json" : chosen;
    const text = examples[chosen];
    loadSource(text, filename, { example: true });
    if (chosen !== "auto") {
      $("#source-format").value = chosen;
      $("#source-format").dispatchEvent(new Event("change"));
    }
    if (focus) $("#input").focus();
  });
}
for (const id of ["example", "empty-example"]) {
  $(`#${id}`).addEventListener("click", () => loadExample({ focus: true }));
}
const more = $("#source-more");
more.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || !more.open || event.defaultPrevented) return;
  event.preventDefault();
  more.open = false;
  more.querySelector("summary").focus();
});
document.addEventListener("click", (event) => {
  if (more.open && !more.contains(event.target)) more.open = false;
});
$("#open").addEventListener("click", () => $("#file-picker").click());
$("#file-picker").addEventListener("change", (event) => openFile(event.target.files[0]));
$("#file-panel").addEventListener("dragover", (event) => {
  event.preventDefault();
  $("#input").classList.add("drop-active");
});
$("#file-panel").addEventListener("dragleave", () => $("#input").classList.remove("drop-active"));
$("#file-panel").addEventListener("drop", (event) => {
  event.preventDefault();
  $("#input").classList.remove("drop-active");
  openFile(event.dataTransfer.files[0]);
});
$("#copy").addEventListener("click", async () => {
  const status = $("#status");
  try {
    await navigator.clipboard.writeText(isTemplate() ? result.templates[selected] : result.files[selected]);
    status.dataset.notice = "false";
    status.textContent = `Copied ${selected}.`;
    flashCopied($("#copy"));
  } catch {
    status.dataset.notice = "true";
    status.textContent = "Copy was blocked by the browser. Download this file instead.";
  }
});
$("#output-file").addEventListener("change", (event) => selectOutput(event.target.value, { animate: true }));
$("#quick-formats").addEventListener("click", (event) => {
  const button = event.target.closest(".quick-format");
  const format = button?.dataset.format;
  if (!format || !result?.files?.[format] || format === selected) return;
  selectOutput(format, { animate: true });
});
$("#download").addEventListener("click", () =>
  download(isTemplate() ? result.templates[selected] : result.files[selected], selected, "text/plain;charset=utf-8"),
);
$("#zip").addEventListener("click", () => {
  if (result?.zip && resultRevision === revision && !namesDraft) {
    download(
      Uint8Array.from(atob(result.zip), (char) => char.charCodeAt(0)),
      "citesync-files.zip",
      "application/zip",
    );
    return;
  }
  generate(true);
});
const copyCommand = $("#copy-command");
copyCommand.addEventListener("click", async () => {
  const status = $("#command-status");
  status.textContent = "";
  try {
    await navigator.clipboard.writeText($("#repo-check-command").textContent);
    status.textContent = "Command copied.";
    flashCopied(copyCommand);
  } catch {
    status.textContent = "Could not copy the command. Select and copy it manually.";
  }
});
copyCommand.hidden = false;
const severities = [
  ["error", "Error", "Errors"],
  ["warning", "Warning", "Warnings"],
  ["info", "Note", "Notes"],
];
const otherSeverity = ["other", "Other", "Other"];
function validateMessage(text) {
  $("#validate-message").textContent = text;
}
function count(number, [, one, many]) {
  return `${number} ${(number === 1 ? one : many).toLowerCase()}`;
}
function withCode(text) {
  // rule help marks code with backticks, as in the CLI's Markdown
  return text.split("`").map((part, index) => {
    if (index % 2 === 0) return part;
    const code = document.createElement("code");
    code.textContent = part;
    return code;
  });
}
function externalIcon() {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("class", "ext-icon");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "13");
  svg.setAttribute("height", "13");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.5");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "M6.5 3.5H3.5v9h9v-3M9.5 2.5h4v4M13.5 2.5 7 9");
  svg.append(path);
  return svg;
}
function pythonJSON(value) {
  // json.dumps defaults, so a download matches `citesync lint --format jsonl` byte for byte
  if (Array.isArray(value)) return `[${value.map(pythonJSON).join(", ")}]`;
  if (value && typeof value === "object")
    return `{${Object.entries(value)
      .map(([key, item]) => `${pythonJSON(key)}: ${pythonJSON(item)}`)
      .join(", ")}}`;
  return JSON.stringify(value).replace(
    /[\u007f-\uffff]/g,
    (char) => `\\u${char.charCodeAt(0).toString(16).padStart(4, "0")}`,
  );
}
function findingsExportsEnabled(enabled) {
  $("#copy-findings").disabled = !enabled;
  $("#download-findings").disabled = !enabled;
}
function resetFindingsEmpty() {
  $("#findings").replaceChildren();
  $("#findings").dataset.stale = "false";
  $("#findings-pane").dataset.severity = "";
  $("#findings-stale").hidden = true;
  $("#findings-actions").hidden = true;
  $("#findings-copy-status").textContent = "";
  $("#findings-summary").hidden = true;
  $("#findings-summary").textContent = "";
  $("#findings-lead").textContent = "";
  $("#findings-empty").hidden = false;
  lintLine = undefined;
}
function stopFetch() {
  if (!lintFetch) return;
  clearTimeout(lintFetch.timer);
  lintFetch.controller.abort();
  lintFetch = undefined;
  $("#fetch").disabled = false;
  $("#cancel-fetch").hidden = true;
}
function clearPermalink() {
  if (location.hash.startsWith("#validate=")) history.replaceState(null, "", location.pathname + location.search);
}
function updateGutter() {
  const input = $("#input");
  if (input.hidden || input.clientHeight === 0) return;
  const gutter = $("#line-gutter");
  const height = Number.parseFloat(getComputedStyle(input).lineHeight);
  const first = Math.floor(input.scrollTop / height);
  const last = Math.min(sourceLineCount, first + Math.ceil(input.clientHeight / height));
  const rows = document.createDocumentFragment();
  for (let index = first + 1; index <= last; index++) {
    const row = document.createElement("span");
    row.textContent = index;
    row.dataset.line = String(index);
    if (markedLines.has(index)) {
      row.dataset.severity = markedLines.get(index);
      row.title = `Show finding on line ${index}`;
    }
    if (arrivalLine === index) row.dataset.arrival = "true";
    rows.append(row);
  }
  gutter.replaceChildren(rows);
  gutter.style.setProperty("--line-offset", `${input.scrollTop - first * height}px`);
}
$("#line-gutter").addEventListener("click", (event) => {
  const span = event.target.closest("span[data-severity]");
  if (!span) return;
  const line = span.dataset.line;
  $("#findings-pane").open = true;
  const target = [...$("#findings").querySelectorAll(".finding-line")].find(
    (button) => button.textContent === `Line ${line}`,
  );
  target?.scrollIntoView({ block: "nearest" });
  target?.focus();
});
$("#input").addEventListener("scroll", updateGutter);
new ResizeObserver(updateGutter).observe($("#input"));
function jumpToLine(line) {
  const input = $("#input");
  const lines = input.value.split("\n");
  if (line > lines.length) return;
  let start = 0;
  for (let index = 0; index < line - 1; index++) start += lines[index].length + 1;
  input.focus();
  input.setSelectionRange(start, start + lines[line - 1].length);
  input.scrollLeft = 0;
  input.scrollTop = Math.max(0, (line - 3) * Number.parseFloat(getComputedStyle(input).lineHeight));
  arrivalLine = line;
  clearTimeout(arrivalTimer);
  updateGutter();
  $("#editor-status").textContent = `Moved to line ${line}.`;
  arrivalTimer = setTimeout(() => {
    arrivalLine = undefined;
  }, 950);
}
function showFindings(line, { filename, text }) {
  const locations =
    mode === "file" && filename === "codemeta.json"
      ? propertyLines(
          text.replace(/\r\n?/g, "\n"),
          line.findings.filter((finding) => !finding.line && finding.term).map((finding) => finding.term),
        )
      : new Map();
  lintLine = line;
  markedLines.clear();
  const known = severities.map(([severity]) => severity);
  const groups = [
    ...severities.map((severity) => [severity, line.findings.filter((finding) => finding.severity === severity[0])]),
    [otherSeverity, line.findings.filter((finding) => !known.includes(finding.severity))],
  ].filter(([, found]) => found.length);
  const first = groups[0]?.[1][0];
  $("#findings-lead").textContent = first ? [first.term, first.message].filter(Boolean).join(": ") : "";
  const counts = groups.map(([severity, found]) => count(found.length, severity)).join(", ");
  const nodes = [];
  if (!groups.length) {
    const clean = document.createElement("p");
    clean.className = "findings-scope";
    clean.textContent =
      filename === "codemeta.json"
        ? "citesync lint checked property names, value types and Role references. It doesn’t check required fields or validate the full JSON-LD. It skips term checks for CodeMeta 2.0."
        : filename
          ? "citesync lint found no parse or import problems. It doesn’t validate the full schema."
          : "citesync lint uses the checks for the file’s format. It doesn’t validate the full schema.";
    nodes.push(clean);
  }
  for (const [[level, , heading], found] of groups) {
    const title = document.createElement("h3");
    title.className = "severity-heading";
    title.dataset.severity = level;
    const badge = document.createElement("span");
    badge.className = "severity-badge";
    badge.setAttribute("aria-hidden", "true");
    title.append(badge, `${heading} (${found.length})`);
    const list = document.createElement("ul");
    list.className = "findings";
    for (const finding of found) {
      const item = document.createElement("li");
      item.dataset.severity = level;
      const head = document.createElement("p");
      head.className = "finding-head";
      if (finding.term) {
        const term = document.createElement("code");
        term.textContent = finding.term;
        head.append(term, " — ");
      }
      head.append(finding.message);
      const sourceLine = finding.line ?? locations.get(finding.term);
      if (Number.isInteger(sourceLine) && sourceLine > 0) {
        if (mode === "file" && !markedLines.has(sourceLine)) markedLines.set(sourceLine, level);
        const location = document.createElement(mode === "file" ? "button" : "span");
        location.className = "finding-line";
        location.textContent = `Line ${sourceLine}`;
        if (mode === "file") {
          location.type = "button";
          location.classList.add("link");
          location.addEventListener("click", () => jumpToLine(sourceLine));
        }
        head.prepend(location, " ");
      }
      const help = document.createElement("p");
      help.className = "finding-help";
      help.append(...withCode(finding.help));
      const meta = document.createElement("p");
      meta.className = "finding-meta";
      let rule = finding.rule;
      if (URL.canParse(finding.url) && new URL(finding.url).protocol === "https:") {
        rule = document.createElement("a");
        rule.href = finding.url;
        rule.target = "_blank";
        rule.rel = "noopener";
        rule.title = "Opens in a new tab";
        rule.append(finding.rule, externalIcon());
      }
      meta.append("Rule: ", rule);
      item.append(head, help, meta);
      list.append(item);
    }
    nodes.push(title, list);
  }
  $("#findings-empty").hidden = true;
  $("#findings-summary").hidden = false;
  $("#findings-stale").hidden = true;
  $("#findings").dataset.stale = "false";
  $("#findings").replaceChildren(...nodes);
  updateGutter();
  $("#findings-actions").hidden = false;
  findingsExportsEnabled(true);
  $("#findings-pane").dataset.severity = groups[0]?.[0]?.[0] || "";
  const source = mode === "file" ? filename : "project details";
  $("#findings-summary").textContent = counts ? `${counts} in ${source}.` : `No findings in ${source}.`;
}
async function tryWasmLint(request, batch = false) {
  // The cutover leaves CFF diagnostics with Python until the YAML parsers agree.
  if (!wasmPreview) {
    const filenames = batch ? Object.keys(request.files) : [request.filename];
    if (filenames.some((filename) => /(?:^|\/)CITATION\.cff$/.test(filename))) return undefined;
  }
  try {
    const { lintBatchInWasm, lintInWasm } = await import("./rust-lint-client.mjs");
    return await (batch ? lintBatchInWasm(request) : lintInWasm(request));
  } catch {
    return undefined;
  }
}

async function validateDraft() {
  if (blocked && !wasmEnabled) return;
  let request = payload({ check: true });
  if (!request) {
    if (!lintLine) resetFindingsEmpty();
    return;
  }
  const run = ++lintRun;
  $("#findings-empty").hidden = true;
  $("#findings-summary").hidden = false;
  $("#findings").setAttribute("aria-busy", "true");
  if (!lintLine) $("#findings-summary").textContent = ready ? "Checking…" : "Checking once ready…";
  try {
    if (request.details) {
      const { draft } = await transferRequest(request);
      if (run !== lintRun) return;
      request = { filename: "codemeta.json", text: draft };
    }
    let line = wasmEnabled ? await tryWasmLint(request) : undefined;
    if (run !== lintRun) return;
    line ??= await transferRequest(request, "lint");
    if (run === lintRun) showFindings(line, request);
  } catch (error) {
    if (run !== lintRun) return;
    resetFindingsEmpty();
    $("#findings-empty").hidden = true;
    $("#findings-summary").hidden = false;
    $("#findings-summary").textContent = error.message;
  } finally {
    if (run === lintRun) $("#findings").setAttribute("aria-busy", "false");
  }
}
function syncPreviewControl() {
  $("#preview-generate").hidden = !wasmPreview || previewConversion || mode !== "file";
}
$("#preview-generate").addEventListener("click", () => {
  previewConversion = true;
  syncPreviewControl();
  generate();
});
function refresh() {
  clearTimeout(debounce);
  validateDraft();
  if (!wasmPreview || previewConversion || mode !== "file") generate();
}
function retryAfter(header) {
  // Retry-After is a number of seconds or an HTTP date
  const seconds = /^\d+$/.test(header ?? "") ? Number(header) : Math.ceil((Date.parse(header) - Date.now()) / 1000);
  return seconds > 0 ? `in ${seconds} ${seconds === 1 ? "second" : "seconds"}` : "later";
}
async function fetchSource() {
  if (lintFetch) return;
  const address = $("#address").value.trim();
  const url = URL.canParse(address) ? new URL(address) : undefined;
  if (url?.protocol !== "https:" || url.username || url.password) {
    validateMessage("Enter the full address of a record, starting with https://.");
    $("#address").focus();
    return;
  }
  confirmReplace(() => performFetch(address));
}
async function performFetch(address) {
  if (lintFetch) return;
  const controller = new AbortController();
  lintFetch = { controller, timer: setTimeout(() => controller.abort(), 30000) };
  $("#fetch").disabled = true;
  $("#cancel-fetch").hidden = false;
  validateMessage("Fetching metadata…");
  const fallback = "Open the address in your browser and paste the metadata here instead.";
  try {
    const response = await fetch(`api/v1/source?url=${encodeURIComponent(address)}`, {
      headers: { Accept: "application/json, application/problem+json" },
      credentials: "omit",
      signal: controller.signal,
    });
    if (lintFetch?.controller !== controller) return;
    if (response.status === 429) {
      validateMessage(`Too many requests. Try again ${retryAfter(response.headers.get("Retry-After"))}.`);
      return;
    }
    const body = await response.json().catch(() => undefined);
    if (lintFetch?.controller !== controller) return;
    if (response.ok && typeof body?.text === "string") {
      stopFetch();
      const startedHere =
        $("#fetch-source").contains(document.activeElement) || document.activeElement === document.body;
      loadSource(body.text, body.filename, { address });
      history.replaceState(null, "", `#validate=url:${encodeURIComponent(address)}`);
      validateMessage("Metadata loaded into the editor.");
      $("#fetch-source").open = false;
      if (startedHere) $("#input").focus();
      return;
    }
    validateMessage(`${body?.detail || "Could not fetch the record."} ${fallback}`);
  } catch {
    if (lintFetch?.controller !== controller) return;
    const message = controller.signal.aborted ? "The request timed out." : "Could not fetch the record.";
    validateMessage(`${message} ${fallback}`);
  } finally {
    if (lintFetch?.controller === controller) stopFetch();
  }
}
$("#fetch").addEventListener("click", fetchSource);
$("#cancel-fetch").addEventListener("click", () => {
  stopFetch();
  validateMessage("Fetch cancelled.");
  $("#input").focus();
});
$("#address").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.isComposing && !$("#fetch").disabled) fetchSource();
});
$("#address").addEventListener("input", () => {
  dismissConfirm();
  if (lintFetch) {
    stopFetch();
    validateMessage("");
  }
  if ($("#address").value.trim() !== sourceAddress) clearPermalink();
});
$("#workspace").addEventListener("keydown", (event) => {
  if (event.target.closest("#additional-workflows")) return;
  if ((event.metaKey || event.ctrlKey) && event.key === "Enter" && !event.isComposing) {
    event.preventDefault();
    refresh();
  }
});
function invalidateLint() {
  markedLines.clear();
  $("#findings-lead").textContent = "";
  if (lintFetch) {
    stopFetch();
    validateMessage("");
  }
  lintRun++;
  $("#findings").setAttribute("aria-busy", "false");
  if (lintLine && (mode === "form" || $("#input").value.trim())) {
    $("#findings").dataset.stale = "true";
    $("#findings-stale").hidden = false;
    for (const link of $("#findings").querySelectorAll("button")) link.disabled = true;
    findingsExportsEnabled(false);
  } else {
    resetFindingsEmpty();
  }
}
$("#copy-findings").addEventListener("click", async () => {
  if (!lintLine) return;
  const text = lintLine.findings.length
    ? lintLine.findings
        .map((finding) => {
          const term = finding.term ? `${finding.term}: ` : "";
          const where = finding.line ? ` (line ${finding.line}, column ${finding.column})` : "";
          return `[${finding.severity}] ${term}${finding.message}${where} — ${finding.help} (${finding.rule})`;
        })
        .join("\n")
    : `No findings in ${lintLine.file}.`;
  try {
    await navigator.clipboard.writeText(text);
    $("#findings-copy-status").textContent = "Copied findings.";
    flashCopied($("#copy-findings"));
  } catch {
    $("#findings-copy-status").textContent = "Copy was blocked. Download the JSONL file instead.";
  }
});
$("#download-findings").addEventListener("click", () =>
  download(`${pythonJSON(lintLine)}\n`, "citesync-lint.jsonl", "application/jsonl"),
);
const permalink = /^#validate=url:(.*)$/.exec(location.hash);
if (permalink) {
  try {
    $("#address").value = decodeURIComponent(permalink[1]);
  } catch {
    // A malformed link still opens Fetch with an empty address.
  }
  $("#source-more").open = true;
  $("#fetch-source").open = true;
}

authorRow();
picker($("#source-format"));
picker($("#output-file"));

if (wasmEnabled) {
  syncRuntime();
  syncPreviewControl();
} else {
  startWorker();
  worker.postMessage({ type: "warmup" });
}
if (!permalink) {
  loadExample();
  const initialRevision = revision;
  clearTimeout(debounce);
  fetch(new URL("./example-preview.json", import.meta.url))
    .then((response) => (response.ok ? response.json() : Promise.reject()))
    .then((preview) => {
      if (revision !== initialRevision || mode !== "file" || preview.text !== examples.auto) return;
      result = preview.generate;
      resultRevision = revision;
      render();
      showFindings(preview.lint, { filename: "codemeta.json", text: examples.auto });
    })
    .catch(() => {
      if (revision === initialRevision && !result && !blocked) refresh();
    });
}
