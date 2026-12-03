import { detectFormats } from "./detect.mjs";
import { fieldLookup } from "./lookup.mjs";
import { byName, picker } from "./picker.mjs";
import { installWorkflows } from "./workflows.mjs";

fieldLookup();

const $ = (selector) => document.querySelector(selector);
const wasmLintPreview = document.documentElement.hasAttribute("data-wasm-lint");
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
let formDocument = {};
let formSnapshot;
let savedNames;
let modeTransition = 0;
let validating = false;
let lintRun = 0;
let recordRead = 0;
let lintLine; // the last run as a `citesync lint --format jsonl` line
let lintFetch; // { controller, timer } of the running Fetch
let validateFileHint;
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
const examples = {
  "pom.xml":
    '<project xmlns="http://maven.apache.org/POM/4.0.0">\n  <modelVersion>4.0.0</modelVersion>\n  <name>Lensgrind</name>\n  <version>1.4.0</version>\n  <developers><developer><name>Antonie van Leeuwenhoek</name></developer></developers>\n</project>\n',
  "pyproject.toml":
    '[project]\nname = "lensgrind"\nversion = "1.4.0"\ndescription = "Measure microscope optics."\nauthors = [{name = "Antonie van Leeuwenhoek"}]\nlicense = "Apache-2.0"\n',
  "Cargo.toml":
    '[package]\nname = "lensgrind"\nversion = "1.4.0"\ndescription = "Measure microscope optics."\nauthors = ["Antonie van Leeuwenhoek"]\nlicense = "Apache-2.0"\n',
  "composer.json": JSON.stringify(
    { name: "optics/lensgrind", authors: [{ name: "Antonie van Leeuwenhoek" }], license: "MIT" },
    null,
    2,
  ),
  "package.json": JSON.stringify(
    {
      name: "lensgrind",
      version: "1.4.0",
      description: "Measure microscope optics.",
      author: "Antonie van Leeuwenhoek",
      license: "Apache-2.0",
    },
    null,
    2,
  ),
  "codemeta.json": JSON.stringify(
    {
      "@context": "https://w3id.org/codemeta/3.0",
      "@type": "SoftwareSourceCode",
      name: "lensgrind",
      version: "1.4.0",
      description: "Measure microscope optics.",
      author: [{ "@type": "Person", givenName: "Antonie", familyName: "van Leeuwenhoek" }],
      license: "https://spdx.org/licenses/Apache-2.0",
    },
    null,
    2,
  ),
  ".zenodo.json": JSON.stringify(
    {
      title: "lensgrind",
      version: "1.4.0",
      description: "Measure microscope optics.",
      creators: [{ name: "van Leeuwenhoek, Antonie" }],
      license: "Apache-2.0",
      upload_type: "software",
    },
    null,
    2,
  ),
  "CITATION.cff":
    'cff-version: 1.2.0\nmessage: "Please cite this software using these metadata."\ntitle: lensgrind\nversion: 1.4.0\nabstract: Measure microscope optics.\nlicense: Apache-2.0\nauthors:\n  - given-names: Antonie\n    family-names: van Leeuwenhoek\n',
};
examples.METADATA =
  "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.4.0\nSummary: Measure microscope optics.\nAuthor: Marie Skłodowska-Curie\nLicense-Expression: Apache-2.0\n";
examples["PKG-INFO"] = examples.METADATA;
examples.DESCRIPTION = `Package: lensgrind
Title: Measure Microscope Optics
Version: 1.4-2
Description: Measure microscope optics.
Authors@R: person("Marie", "Skłodowska-Curie", role = c("aut", "cre"))
License: GPL (>= 2)
Encoding: UTF-8
`;
examples["Project.toml"] = `name = "Lensgrind"
uuid = "00000000-0000-0000-0000-000000000001"
version = "1.4.2"
authors = [{given-names = "Marie", family-names = "Skłodowska-Curie"}]
`;
examples["JuliaProject.toml"] = examples["Project.toml"];
examples["typst.toml"] = `[package]
name = "lensgrind"
version = "1.4.0"
entrypoint = "lib.typ"
description = "Measure microscope optics."
authors = ["Antonie van Leeuwenhoek"]
license = "Apache-2.0"
`;
examples["_extension.yml"] = "title: lensgrind\nversion: 1.4.0\nauthor: Antonie van Leeuwenhoek\n";
examples["_extension.yaml"] = examples["_extension.yml"];
const sampleDataset = { name: "lensgrind", description: "Microscope optics measurements.", version: "1.4.0" };
const sampleCreator = { "@type": "Person", givenName: "Antonie", familyName: "van Leeuwenhoek" };
examples["ro-crate-metadata.json"] = JSON.stringify(
  {
    "@context": "https://w3id.org/ro/crate/1.3/context",
    "@graph": [
      { "@id": "ro-crate-metadata.json", "@type": "CreativeWork", about: { "@id": "./" } },
      { "@id": "./", "@type": "Dataset", ...sampleDataset, author: { "@id": "#author" } },
      { "@id": "#author", ...sampleCreator },
    ],
  },
  null,
  2,
);
examples["croissant.json"] = JSON.stringify(
  { "@context": { sc: "https://schema.org/" }, "@type": "sc:Dataset", ...sampleDataset, creator: sampleCreator },
  null,
  2,
);

function announce(text, { error = false, inputError = false, notice = error } = {}) {
  if ($("#message").textContent !== text) $("#message").textContent = text;
  $("#message").dataset.error = String(error);
  $("#message").dataset.notice = String(notice);
  $("#message").setAttribute("role", error ? "alert" : "status");
  $("#input").setAttribute("aria-invalid", String(inputError && mode === "file"));
}
function progress(waiting) {
  $("#status").dataset.notice = "false";
  $("#status").textContent = waiting ? "Updating preview…" : "";
  $("#output-panel").setAttribute("aria-busy", String(waiting));
}
function exportsEnabled(enabled) {
  for (const id of ["zip", "copy", "download", "validate-generated"]) $(`#${id}`).disabled = !enabled;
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
  debounce = setTimeout(generate, 100);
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
function payload() {
  if (mode === "file") {
    const value = $("#input").value;
    const text = originalFile?.value === value ? originalFile.text : value;
    if (!text.trim()) {
      $("#detected-format").textContent = "";
      announce("Paste or open metadata to see your citation files.");
      return;
    }
    let filename = $("#source-format").value;
    if (filename === "auto") {
      const candidates = fileHint ? [fileHint] : detectFormats(text);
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
      $("#detected-format").textContent = `Using ${filename}`;
    }
    return { filename, text };
  }
  const details = formDetails();
  if (!details.title.trim() || details.authors.some((author) => !author.family.trim())) {
    announce("Enter a software title and each author’s family name to see your files.", { notice: true });
    return;
  }
  if (!$("#form-panel").checkValidity()) {
    announce("Enter a complete repository URL, such as https://example.org/project.", { notice: true });
    return;
  }
  return { details };
}
function syncRuntime() {
  $("#runtime").hidden = ready || blocked || validating || (wasmLintPreview && !worker);
}
function startWorker() {
  $("#runtime").textContent = "Loading the converter… You can keep editing.";
  startupTimeout = setTimeout(failedLoad, 90000);
  worker = new Worker(new URL("./worker.mjs", import.meta.url), { type: "module" });
  syncRuntime();
  worker.onmessage = ({ data }) => {
    if (data.type === "setup") {
      $("#runtime").textContent = "Finishing converter setup… You can keep editing.";
      return;
    }
    if (data.type === "ready") {
      clearTimeout(startupTimeout);
      ready = true;
      syncRuntime();
      $("#version-label").textContent = data.version;
      return;
    }
    if (data.type === "load-error") return failedLoad();
    const transfer = transfers.get(data.id);
    if (transfer) {
      clearTimeout(transfer.timer);
      transfers.delete(data.id);
      if (data.type === "input-error") transfer.reject(Object.assign(new Error(data.error), { input: true }));
      else transfer.resolve(data.result);
      return;
    }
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
  };
  worker.onerror = (event) => {
    event.preventDefault();
    failedLoad();
  };
}
function failedLoad(
  message = "The converter could not load. Your input is still here. Check your connection, then retry.",
) {
  progress(false);
  for (const transfer of transfers.values()) {
    clearTimeout(transfer.timer);
    transfer.reject(new Error("The converter could not load. Your input is still here. Try again."));
  }
  transfers.clear();
  clearTimeout(timeout);
  clearTimeout(startupTimeout);
  blocked = true;
  worker?.terminate();
  worker = undefined;
  ready = false;
  busy = false;
  pending = undefined;
  $("#runtime").hidden = true;
  announce(message, { error: true });
  $("#retry").hidden = false;
  exportsEnabled(false);
}
function generate(archive = false) {
  progress(false);
  if (blocked) return;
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
  progress(true);
  if (busy) {
    queued = true;
    return;
  }
  queued = false;
  busy = true;
  exportsEnabled(false);
  $("#retry").hidden = true;
  if (!ready) announce("Preparing the converter. Your preview will appear automatically…");
  pending = { id: ++sequence, revision, archive };
  timeout = setTimeout(failedLoad, 90000);
  if (!worker) startWorker();
  worker.postMessage({ id: pending.id, payload: request });
}
function syncExports() {
  if (!result) return;
  const errors = result.findings.some((finding) => finding.severity === "error");
  const current = resultRevision === revision && !busy;
  exportsEnabled(current && !errors && !blocked);
  if (!current) return;
  $("#status").dataset.notice = String(errors);
  $("#status").textContent = errors ? "Resolve the conversion problems before exporting." : "";
}
function isTemplate() {
  return selected in result.templates;
}
function selectOutput(filename) {
  selected = filename;
  $("#output-file").value = filename;
  $("#output").textContent = isTemplate() ? result.templates[filename] : result.files[filename];
  $("#filename-note").hidden = filename !== ".zenodo.json";
  $("#template-warning").hidden = !isTemplate();
  $("#zip").hidden = isTemplate();
  $("#validate-generated").hidden =
    !filenames.includes(filename) || !(isTemplate() ? result.templates?.[filename] : result.files?.[filename]);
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
  $("#empty-result").hidden = true;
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
  selectOutput(outputNames.includes(selected) ? selected : "CITATION.cff");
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
    exampleText = undefined;
    $("#input").value = text;
    $("#clear-input").hidden = !text.length;
    originalFile = { text, value: $("#input").value };
    $("#source-format").value = "auto";
    fileHint = filenames.includes(file.name) ? file.name : undefined;
    invalidate();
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
      failedLoad(message);
    }, 90000);
    transfers.set(id, { resolve, reject, timer });
    worker.postMessage({ id, operation, payload });
  });
}
installWorkflows(async (operation, payload) => {
  if (operation === "validate" && wasmLintPreview) {
    const report = await tryWasmLint(payload, true);
    if (report !== undefined) return report;
  }
  if (blocked) {
    blocked = false;
    $("#retry").hidden = true;
  }
  return transferRequest(payload, operation);
}, download);
function showTab(entry) {
  validating = entry === "validate";
  $("#generate-tab").setAttribute("aria-selected", String(!validating));
  $("#generate-tab").tabIndex = validating ? -1 : 0;
  $("#validate-tab").setAttribute("aria-selected", String(validating));
  $("#validate-tab").tabIndex = validating ? 0 : -1;
  $("#entry-heading").hidden = validating;
  $("#validate-panel").hidden = !validating;
  for (const other of ["file", "form"]) {
    const active = !validating && other === entry;
    $(`#${other}-panel`).hidden = !active;
    $(`#${other}-tab`).setAttribute("aria-selected", String(other === mode));
    $(`#${other}-tab`).tabIndex = other === mode ? 0 : -1;
  }
  $("#empty-file-hint").hidden = entry !== "file";
  $("#empty-example").hidden = entry !== "file";
  $("#empty-form-hint").hidden = entry !== "form";
  $("#output-pane").hidden = validating;
  $("#findings-pane").hidden = !validating;
  syncRuntime();
}
function showMode(entry, resetNames = true) {
  mode = entry;
  showTab(entry);
  invalidate(resetNames);
}
async function setMode(entry) {
  const transition = ++modeTransition;
  if (entry === "validate") {
    showTab(entry);
    return;
  }
  if (mode === entry) {
    // back from Validate, the converter's message still applies
    if (validating) showTab(entry);
    else announce("");
    return;
  }
  // #message and #retry only show beside a converter panel
  if (validating) showTab(mode);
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
        clearTimeout(debounce);
        announce(`${error.message} Your file draft is kept in Use a file.`, { notice: true });
        return;
      }
    }
    formSnapshot = JSON.stringify(formDetails());
    showMode(entry);
    if (!request && $("#input").value.trim()) {
      clearTimeout(debounce);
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
    originalFile = undefined;
    $("#input").value = response.draft;
    $("#source-format").value = "codemeta.json";
    fileHint = undefined;
    exampleText = undefined;
    showMode(entry);
  } catch (error) {
    if (stillCurrent()) announce(error.message, { notice: true });
  }
}
$("#generate-tab").addEventListener("click", () => setMode(mode));
for (const entry of ["file", "form", "validate"]) {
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
    if (!["entry-tabs", "mode-tabs"].includes(list.id)) tabs[next].click();
  });
}
$("#input").addEventListener("input", () => {
  originalFile = undefined;
  exampleText = undefined;
  fileHint = undefined;
  $("#clear-input").hidden = !$("#input").value.length;
  invalidate();
});
$("#clear-input").addEventListener("click", () => {
  originalFile = undefined;
  exampleText = undefined;
  fileHint = undefined;
  $("#input").value = "";
  $("#clear-input").hidden = true;
  invalidate();
  $("#input").focus();
});
$("#source-format").addEventListener("change", () => {
  const filename = $("#source-format").value;
  if (exampleText !== undefined && $("#input").value === exampleText && filename in examples) {
    originalFile = undefined;
    exampleText = examples[filename];
    $("#input").value = exampleText;
  }
  fileHint = undefined;
  invalidate();
});
$("#form-panel").addEventListener("input", () => invalidate());
$("#form-panel").addEventListener("submit", (event) => {
  event.preventDefault();
  generate();
});
$("#retry").addEventListener("click", () => {
  blocked = false;
  $("#retry").hidden = true;
  startWorker();
  worker.postMessage({ type: "warmup" });
  generate();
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
$("#example").addEventListener("click", () => {
  const chosen = $("#source-format").value;
  const detected = detectFormats($("#input").value);
  const filename = chosen === "auto" ? (detected.length === 1 ? detected[0] : "pyproject.toml") : chosen;
  fileHint = undefined;
  originalFile = undefined;
  exampleText = examples[filename];
  $("#input").value = exampleText;
  $("#clear-input").hidden = false;
  invalidate();
});
$("#empty-example").addEventListener("click", () => $("#example").click());
$("#validate-generated").addEventListener("click", () => {
  const generated = isTemplate() ? result?.templates?.[selected] : result?.files?.[selected];
  if (!generated || !filenames.includes(selected)) return;
  $("#record").value = generated;
  $("#validate-format").value = selected;
  validateFileHint = undefined;
  $("#clear-record").hidden = false;
  setMode("validate");
  validatePasted();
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
  try {
    await navigator.clipboard.writeText(isTemplate() ? result.templates[selected] : result.files[selected]);
    announce(`Copied ${selected}.`);
  } catch {
    announce("Copy was blocked by the browser. Download this file instead.");
  }
});
$("#output-file").addEventListener("change", (event) => selectOutput(event.target.value));
$("#download").addEventListener("click", () =>
  download(isTemplate() ? result.templates[selected] : result.files[selected], selected, "text/plain;charset=utf-8"),
);
$("#zip").addEventListener("click", () => generate(true));
for (const name of ["cli", "hook", "ci"]) {
  $(`#use-${name}`).addEventListener("click", () => {
    $("#snippet-status").textContent = "";
    for (const other of ["cli", "hook", "ci"]) {
      $(`#snippet-${other}`).hidden = other !== name;
      $(`#use-${other}`).setAttribute("aria-selected", String(other === name));
      $(`#use-${other}`).tabIndex = other === name ? 0 : -1;
    }
  });
}
for (const button of document.querySelectorAll(".code-copy")) {
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.parentElement.querySelector("pre").textContent);
      $("#snippet-status").textContent = "Copied.";
    } catch {
      $("#snippet-status").textContent = "Copy was blocked. Select the code and copy it manually.";
    }
  });
}
const lintExample = JSON.stringify(
  {
    "@context": "https://w3id.org/codemeta/3.0",
    "@type": "SoftwareSourceCode",
    name: "Rain Gauge Reader",
    description: "Read tipping-bucket rain gauge logs.",
    version: "2.1.0",
    codeRepository: "https://example.org/rain-gauge-reader",
    license: "https://spdx.org/licenses/Apache-2.0",
    author: [
      {
        "@type": "Person",
        "@id": "https://orcid.org/0000-0002-1825-0097",
        givenName: "Josiah",
        familyName: "Carberry",
        affiliation: { "@type": "Organization", name: "Example University" },
      },
    ],
    publisher: "Example Observatory",
    programingLanguage: "Python",
    "ex:gaugeModel": "TB-4",
  },
  null,
  2,
);
const severities = [
  ["error", "Error", "Errors"],
  ["warning", "Warning", "Warnings"],
  ["info", "Note", "Notes"],
];
const otherSeverity = ["other", "Other", "Other"];
const findingFields = ["rule", "severity", "message", "help", "url"];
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
  $("#findings-stale").hidden = true;
  $("#findings-actions").hidden = true;
  $("#findings-copy-status").textContent = "";
  $("#findings-summary").hidden = true;
  $("#findings-summary").textContent = "";
  $("#findings-empty").hidden = false;
  lintLine = undefined;
}
function clearFindings() {
  $("#findings").replaceChildren();
  $("#findings").dataset.stale = "false";
  $("#findings-stale").hidden = true;
  $("#findings-actions").hidden = true;
  $("#findings-copy-status").textContent = "";
  lintLine = undefined;
}
function stopFetch() {
  if (!lintFetch) return;
  clearTimeout(lintFetch.timer);
  lintFetch.controller.abort();
  lintFetch = undefined;
  $("#fetch").disabled = false;
  $("#cancel-fetch").hidden = true;
  syncRuntime();
}
function clearPermalink() {
  if (location.hash.startsWith("#validate=")) history.replaceState(null, "", location.pathname + location.search);
}
function startLint(status) {
  stopFetch();
  clearFindings();
  validateMessage("");
  $("#findings-empty").hidden = true;
  $("#findings-summary").hidden = false;
  $("#findings").setAttribute("aria-busy", "true");
  $("#findings-summary").textContent = status;
  return { id: ++lintRun, starter: document.activeElement };
}
function settle(run, target) {
  $("#findings").setAttribute("aria-busy", "false");
  // only take focus back from the control that started the run, never from someone typing elsewhere
  if ([run.starter, document.body].includes(document.activeElement)) target.focus();
}
function failLint(run, message, target, { fetchError = false } = {}) {
  $("#findings-empty").hidden = true;
  $("#findings-summary").hidden = false;
  $("#findings-summary").textContent = "Not checked.";
  validateMessage(message);
  if (fetchError) {
    const card = document.createElement("div");
    card.className = "fetch-error";
    const heading = document.createElement("h3");
    heading.textContent = "Could not fetch record";
    const body = document.createElement("p");
    body.textContent = message;
    card.append(heading, body);
    $("#findings").replaceChildren(card);
  }
  settle(run, target);
}
function showFindings(run, line, source, filename) {
  lintLine = line;
  const known = severities.map(([severity]) => severity);
  const groups = [
    ...severities.map((severity) => [severity, line.findings.filter((finding) => finding.severity === severity[0])]),
    [otherSeverity, line.findings.filter((finding) => !known.includes(finding.severity))],
  ].filter(([, found]) => found.length);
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
      const where = finding.line ? ` at line ${finding.line}, column ${finding.column}` : "";
      head.append(`${finding.message}${where}`);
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
  $("#findings-actions").hidden = false;
  findingsExportsEnabled(true);
  // the live summary reads the counts; the heading only takes focus from the control that started the run
  $("#findings-summary").textContent = counts ? `${counts} in ${source}.` : `No findings in ${source}.`;
  settle(run, $("#findings-title"));
}
async function tryWasmLint(request, batch = false) {
  try {
    const { lintBatchInWasm, lintInWasm } = await import("./rust-lint-client.mjs");
    return await (batch ? lintBatchInWasm(request) : lintInWasm(request));
  } catch {
    return undefined;
  }
}
async function validatePasted() {
  const text = $("#record").value;
  if (!text.trim()) {
    validateMessage("Paste a CodeMeta record first, or choose Try an example.");
    $("#record").focus();
    return;
  }
  let filename = $("#validate-format").value;
  if (filename === "auto") {
    const candidates = validateFileHint ? [validateFileHint] : detectFormats(text);
    if (candidates.length > 1) {
      validateMessage(`Could be ${candidates.join(" or ")}. Choose a format above.`);
      validateFormatPicker.focus();
      return;
    }
    filename = candidates[0] || "codemeta.json";
  }
  clearPermalink();
  const run = startLint(ready ? "Checking…" : "Loading the checker…");
  try {
    const request = { filename, text };
    let line = wasmLintPreview && filename === "codemeta.json" ? await tryWasmLint(request) : undefined;
    if (run.id !== lintRun) return;
    if (!line) {
      if (blocked) {
        blocked = false;
        $("#retry").hidden = true;
        startWorker();
      }
      line = await transferRequest(request, "lint");
    }
    if (run.id === lintRun) {
      showFindings(run, line, filename === "codemeta.json" ? "the pasted record" : filename, filename);
    }
  } catch (error) {
    if (run.id !== lintRun) return;
    failLint(
      run,
      error.input
        ? error.message
        : error.timeout
          ? "The check took too long. Your record is still here. Choose Validate to try again."
          : "The checker could not load. Your record is still here. Check your connection, then choose Validate again.",
      $("#record"),
    );
  }
}
function lintResponse(body) {
  return (
    Array.isArray(body?.findings) &&
    !body.errors?.length &&
    body.findings.every((finding) => findingFields.every((field) => typeof finding?.[field] === "string"))
  );
}
function retryAfter(header) {
  // Retry-After is a number of seconds or an HTTP date
  const seconds = /^\d+$/.test(header ?? "") ? Number(header) : Math.ceil((Date.parse(header) - Date.now()) / 1000);
  return seconds > 0 ? `in ${seconds} ${seconds === 1 ? "second" : "seconds"}` : "later";
}
async function validateAddress() {
  const address = $("#address").value.trim();
  const url = URL.canParse(address) ? new URL(address) : undefined;
  if (url?.protocol !== "https:" || url.username || url.password) {
    validateMessage("Enter the full address of a record, starting with https://.");
    $("#address").focus();
    return;
  }
  const run = startLint("Checking…");
  const controller = new AbortController();
  lintFetch = { controller, timer: setTimeout(() => controller.abort(), 30000) };
  $("#fetch").disabled = true;
  $("#cancel-fetch").hidden = false;
  syncRuntime();
  const paste = "Open the address in your browser, copy the JSON and paste it here, then choose Validate.";
  let message = `The record could not be fetched. ${paste}`;
  try {
    // relative, so it reaches the citesync service under the page's own path
    const chosen = $("#validate-format").value;
    const filename = chosen === "auto" ? undefined : chosen;
    const suffix = filename ? `&filename=${encodeURIComponent(filename)}` : "";
    const response = await fetch(`api/v1/lint?url=${encodeURIComponent(address)}${suffix}`, {
      headers: { Accept: "application/json, application/problem+json" },
      credentials: "omit",
      signal: controller.signal,
    });
    if (response.status === 429) {
      message = `Too many checks; try again ${retryAfter(response.headers.get("Retry-After"))}.`;
    } else {
      const body = await response.json().catch(() => undefined);
      if (response.ok && lintResponse(body)) {
        if (run.id !== lintRun) return;
        stopFetch();
        if ($("#address").value.trim() === address) {
          history.replaceState(null, "", `#validate=url:${encodeURIComponent(address)}`);
        }
        showFindings(run, { file: address, findings: body.findings }, address, filename);
        return;
      }
      const problem = body?.detail || body?.title || body?.errors?.[0]?.message;
      if (problem) message = `${problem} ${message}`;
      else if (response.ok) message = `The service sent findings this page can’t read. ${paste}`;
    }
  } catch {
    if (run.id === lintRun && controller.signal.aborted) message = `The service took longer than 30 seconds. ${paste}`;
    // otherwise no service here, as in development, or the network failed
  }
  if (run.id !== lintRun) return;
  stopFetch();
  failLint(run, message, $("#address"), { fetchError: true });
}
async function openRecordFile(file) {
  if (!file) return;
  const read = ++recordRead;
  const run = lintRun;
  const current = () => read === recordRead && run === lintRun;
  $("#validate-file-picker").value = "";
  if (file.size > 1000000) {
    validateMessage("Choose a metadata file smaller than 1 MB.");
    return;
  }
  try {
    const content = await file.arrayBuffer();
    if (!current()) return;
    const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(content);
    $("#record").value = text;
    $("#validate-format").value = "auto";
    validateFileHint = filenames.includes(file.name) ? file.name : undefined;
    $("#clear-record").hidden = !text.length;
    validatePasted();
  } catch {
    if (!current()) return;
    validateMessage("The file could not be read as UTF-8 text. Check its encoding, then try again.");
  }
}
$("#validate").addEventListener("click", validatePasted);
$("#fetch").addEventListener("click", validateAddress);
$("#cancel-fetch").addEventListener("click", () => {
  invalidateLint(false);
  validateMessage("Fetch cancelled.");
  $("#address").focus();
});
$("#address").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.isComposing && !$("#fetch").disabled) validateAddress();
});
$("#address").addEventListener("input", () => {
  if (location.hash !== `#validate=url:${encodeURIComponent($("#address").value.trim())}`) clearPermalink();
});
$("#record").addEventListener("keydown", (event) => {
  if ((event.metaKey || event.ctrlKey) && event.key === "Enter" && !event.isComposing) {
    event.preventDefault();
    validatePasted();
  }
});
function invalidateLint(keepFindings) {
  stopFetch();
  lintRun++;
  validateMessage("");
  $("#findings").setAttribute("aria-busy", "false");
  if (lintLine && keepFindings) {
    $("#findings").dataset.stale = "true";
    $("#findings-stale").hidden = false;
    findingsExportsEnabled(false);
  } else {
    resetFindingsEmpty();
  }
}
$("#record").addEventListener("input", () => {
  validateFileHint = undefined;
  const hasText = $("#record").value.length > 0;
  $("#clear-record").hidden = !hasText;
  invalidateLint(hasText);
});
$("#validate-format").addEventListener("change", () => {
  validateFileHint = undefined;
  invalidateLint(true);
});
$("#clear-record").addEventListener("click", () => {
  validateFileHint = undefined;
  invalidateLint(false);
  $("#record").value = "";
  $("#clear-record").hidden = true;
  $("#record").focus();
});
$("#validate-open").addEventListener("click", () => $("#validate-file-picker").click());
$("#validate-file-picker").addEventListener("change", (event) => openRecordFile(event.target.files[0]));
$("#validate-panel").addEventListener("dragover", (event) => {
  event.preventDefault();
  $("#record").classList.add("drop-active");
});
$("#validate-panel").addEventListener("dragleave", () => $("#record").classList.remove("drop-active"));
$("#validate-panel").addEventListener("drop", (event) => {
  event.preventDefault();
  $("#record").classList.remove("drop-active");
  openRecordFile(event.dataTransfer.files[0]);
});
$("#validate-example").addEventListener("click", () => {
  $("#record").value = lintExample;
  $("#validate-format").value = "auto";
  validateFileHint = undefined;
  $("#clear-record").hidden = false;
  validatePasted();
});
$("#empty-validate-example").addEventListener("click", () => $("#validate-example").click());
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
    // a malformed link still opens the tab, with an empty address
  }
  setMode("validate");
}

authorRow();
picker($("#source-format"));
picker($("#output-file"));
const validateFormatPicker = picker($("#validate-format"));
validateFormatPicker.setAttribute("aria-describedby", "validate-message");

if (wasmLintPreview) {
  $("#runtime").hidden = true;
} else {
  startWorker();
  worker.postMessage({ type: "warmup" });
}
