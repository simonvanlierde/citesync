const $ = (selector) => document.querySelector(selector);
const value = (id) => $(`#${id}`).value.trim();
const json = (data) => `${JSON.stringify(data, null, 2)}\n`;
const MAX_FILE_BYTES = 1_000_000;
const MAX_BATCH_BYTES = 16_000_000;
const MAX_FILES = 64;
const MAX_CAPTURE_BYTES = 54_000_000;
const workflowNames = { validate: "Batch validation", repository: "Repository", cite: "Citation", rules: "Rules" };
const citationNames = {
  bibtex: "citation.bib",
  "csl-json": "citation.csl.json",
  apa: "citation.apa.txt",
  jsonld: "schema.jsonld",
  datacite: "citation.datacite.xml",
  ris: "citation.ris",
  endnote: "citation.enw",
  cff: "CITATION.cff",
  codemeta: "codemeta.json",
  zenodo: ".zenodo.json",
};

async function citeOnline(payload) {
  const url = new URL("./api/v1/cite", document.baseURI);
  const signal = AbortSignal.timeout(30000);
  let response;
  let data;
  try {
    response = await fetch(url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(payload),
      credentials: "omit",
      signal,
    });
    if (response.headers.get("content-type")?.includes("json")) data = await response.json();
  } catch (error) {
    const reason =
      signal.aborted || error.name === "TimeoutError"
        ? "The citation lookup timed out."
        : "Could not read the citation from the CiteSync API.";
    throw new Error(`${reason} Check your connection and try again, or replay a saved capture.`, { cause: error });
  }
  if (!data) {
    throw new Error("The CiteSync API is unavailable. Try again later.");
  }
  if (!response.ok) throw new Error(data.detail || `The CiteSync API returned ${response.status}.`);
  return data;
}

async function readFiles(files, { paths, pasted, allowEmpty = false, binary = false } = {}) {
  const inputs = [...files];
  const names = inputs.map((file, index) => paths?.[index] ?? file.name);
  if (pasted) names.push(pasted[0]);
  if (names.length > MAX_FILES) throw new Error(`Choose at most ${MAX_FILES} files.`);
  if (!allowEmpty && !names.length) throw new Error("Choose at least one file.");
  if (new Set(names).size !== names.length) throw new Error("Give each file a different name or path.");
  const pastedText = pasted?.[1] ?? "";
  const pastedBytes =
    pastedText.length > MAX_FILE_BYTES ? pastedText.length : new TextEncoder().encode(pastedText).byteLength;
  const large = inputs.findIndex((file) => file.size > MAX_FILE_BYTES);
  if (large !== -1 || pastedBytes > MAX_FILE_BYTES) {
    const name = large === -1 ? pasted[0] : names[large];
    throw new Error(`${name} is larger than 1 MB. Choose a smaller file.`);
  }
  if (inputs.reduce((total, file) => total + file.size, pastedBytes) > MAX_BATCH_BYTES) {
    throw new Error("Choose files totalling no more than 16 MB.");
  }
  const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  const entries = [];
  for (const [index, file] of inputs.entries()) {
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      entries.push([names[index], binary ? bytes : decoder.decode(bytes)]);
    } catch {
      throw new Error(`Could not read ${file.name} as UTF-8.`);
    }
  }
  if (pasted) entries.push(pasted);
  return Object.fromEntries(entries);
}

function outputFiles(kind, data, format) {
  const files = [];
  if (kind === "validate") {
    if (format === "jsonl") return [["validation.jsonl", data.jsonl]];
    return [[`validation.${format}`, () => json(data)]];
  }
  if (data.citation) files.push([citationNames[data.citation.format], data.citation.text]);
  if (data.text !== undefined) files.push([citationNames[data.format] ?? "citesync.toml", data.text]);
  if (data.diff) files.push(["citesync.patch", data.diff]);
  files.push(...Object.entries(data.files ?? {}));
  if (data.sarif) files.push(["report.sarif", () => json(data.sarif)]);
  if (data.capture) files.push(["citation-capture.json", () => json(data.capture)]);
  files.push([`${kind}-report.json`, () => json(data)]);
  return files;
}

function resultView(kind, download) {
  const result = $(`[data-workflow-result="${kind}"]`);
  result.className = "workflow-result";
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  const alert = document.createElement("p");
  alert.setAttribute("role", "alert");
  alert.setAttribute("aria-atomic", "true");
  const output = document.createElement("div");
  result.append(status, alert, output);
  let busy = false;

  function render(files) {
    const label = document.createElement("label");
    label.htmlFor = `${kind}-output-file`;
    label.textContent = "Output file";
    const choice = document.createElement("select");
    choice.id = label.htmlFor;
    for (const [name] of files) choice.add(new Option(name));
    const preview = document.createElement("pre");
    preview.tabIndex = 0;
    preview.setAttribute("role", "region");
    preview.setAttribute("aria-label", `${workflowNames[kind]} output preview`);
    function update() {
      const content = files[choice.selectedIndex][1];
      preview.textContent = typeof content === "function" ? content() : content;
    }
    choice.addEventListener("change", update);
    update();
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Download output";
    button.addEventListener("click", () => {
      const [name] = files[choice.selectedIndex];
      download(preview.textContent, name.split("/").at(-1), "text/plain;charset=utf-8");
    });
    const controls = document.createElement("div");
    controls.className = "controls";
    controls.append(label, choice, button);
    output.replaceChildren(controls, preview);
  }

  return async (event, run, format = "json") => {
    event.preventDefault();
    if (busy) return;
    busy = true;
    alert.textContent = "";
    status.textContent = "Working…";
    output.setAttribute("aria-busy", "true");
    try {
      const data = await run();
      render(outputFiles(kind, data, format));
      status.textContent = data.summary
        ? `${data.summary.errors} errors, ${data.summary.warnings} warnings. Open the report for details.`
        : "Output ready.";
    } catch (error) {
      status.textContent = "";
      // Let assistive technology see the empty alert before displaying the same error again.
      await new Promise((resolve) => setTimeout(resolve, 50));
      alert.textContent = error?.message?.trim() || "The operation could not finish. Check your input and try again.";
    } finally {
      busy = false;
      output.removeAttribute("aria-busy");
    }
  };
}

export function installWorkflows(local, download) {
  const validate = resultView("validate", download);
  $("#validate-form").addEventListener("submit", (event) => {
    const format = value("validate-report-format");
    validate(
      event,
      async () => {
        const text = $("#validate-text").value;
        const pasted = text ? [value("validate-name") || "codemeta.json", text] : null;
        const files = await readFiles($("#validate-files").files, { pasted });
        return local("validate", { files, format });
      },
      format,
    );
  });

  const repository = resultView("repository", download);
  const repositoryFiles = $("#repository-files");
  const pathList = $("#repository-paths");
  const selected = new Map();
  let nextPath = 0;
  repositoryFiles.addEventListener("change", () => {
    for (const file of repositoryFiles.files) {
      const row = document.createElement("div");
      row.className = "repository-path";
      const rowNumber = ++nextPath;
      const label = document.createElement("label");
      label.htmlFor = `repository-path-${rowNumber}`;
      label.textContent = `Path for ${file.name}`;
      const path = document.createElement("input");
      path.id = label.htmlFor;
      path.value = file.name;
      path.required = true;
      path.spellcheck = false;
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      function labelRemove() {
        remove.setAttribute("aria-label", `Remove ${path.value || file.name} (file ${rowNumber})`);
      }
      path.addEventListener("input", labelRemove);
      labelRemove();
      remove.addEventListener("click", () => {
        selected.delete(path);
        row.remove();
        repositoryFiles.focus();
      });
      selected.set(path, file);
      row.append(label, path, remove);
      pathList.append(row);
    }
    repositoryFiles.value = "";
  });
  $("#repository-operation").addEventListener("change", () => {
    const operation = value("repository-operation");
    $("#repository-export").hidden = operation !== "export";
    $("#repository-report").hidden = !["check", "write"].includes(operation);
  });
  $("#repository-form").addEventListener("submit", (event) => {
    repository(event, async () => {
      const operation = value("repository-operation");
      const files = await readFiles(selected.values(), {
        paths: [...selected.keys()].map((path) => path.value),
        allowEmpty: operation === "config",
        binary: operation === "check" || operation === "write",
      });
      const source = value("repository-source");
      const dataset_codemeta = value("repository-dataset-codemeta");
      const dataset_license = value("repository-dataset-license");
      return local(operation, {
        files,
        tags: value("repository-tags")
          .split(/\r?\n/)
          .map((tag) => tag.trim())
          .filter(Boolean),
        ...(source && { source }),
        ...(dataset_codemeta && { dataset_codemeta }),
        ...(dataset_license && { dataset_license }),
        ...(operation === "export" && { format: value("repository-format") }),
        ...(["check", "write"].includes(operation) && { report_format: value("repository-report-format") }),
      });
    });
  });

  const cite = resultView("cite", download);
  const replayPicker = $("#cite-replay");
  const clearReplay = $("#cite-clear-replay");
  function syncReplay() {
    const replay = replayPicker.files.length > 0;
    clearReplay.hidden = !replay;
    $("#cite-capture").disabled = replay;
    if (replay) $("#cite-capture").checked = false;
  }
  replayPicker.addEventListener("change", syncReplay);
  clearReplay.addEventListener("click", () => {
    replayPicker.value = "";
    syncReplay();
    replayPicker.focus();
  });
  $("#cite-form").addEventListener("submit", (event) => {
    cite(event, async () => {
      const openalex = value("cite-openalex");
      const payload = {
        identifier: value("cite-identifier"),
        format: value("cite-format"),
        preferred: $("#cite-preferred").checked,
        ...(openalex && { openalex }),
      };
      const [capture] = replayPicker.files;
      if (capture) {
        if (capture.size > MAX_CAPTURE_BYTES) throw new Error("Choose a capture smaller than 54 MB.");
        let replay;
        try {
          const data = JSON.parse(await capture.text());
          replay = data?.capture ?? data;
        } catch {
          throw new Error("Choose a citation capture saved as JSON.");
        }
        return local("cite", { ...payload, replay });
      }
      return citeOnline({ ...payload, capture: $("#cite-capture").checked });
    });
  });

  const rules = resultView("rules", download);
  $("#list-rules").addEventListener("click", (event) => rules(event, () => local("rules", {})));
  $("#rules-form").addEventListener("submit", (event) => {
    rules(event, () => local("explain", { rule: value("rule-name") }));
  });
}
