const $ = (selector) => document.querySelector(selector);
const value = (id) => $(`#${id}`).value.trim();
const json = (data) => `${JSON.stringify(data, null, 2)}\n`;
const citationNames = {
  bibtex: "citation.bib",
  "csl-json": "citation.csl.json",
  apa: "citation.apa.txt",
  jsonld: "schema.jsonld",
  datacite: "datacite.xml",
  ris: "citation.ris",
  endnote: "citation.enw",
  cff: "CITATION.cff",
  codemeta: "codemeta.json",
  zenodo: ".zenodo.json",
};

async function callAPI(operation, { query, payload } = {}) {
  const url = new URL(`./api/v1/${operation}`, document.baseURI);
  if (query) url.search = new URLSearchParams(query);
  const response = await fetch(url, {
    ...(payload && {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(payload),
    }),
    credentials: "omit",
    signal: AbortSignal.timeout(30000),
  });
  if (!response.headers.get("content-type")?.includes("json")) {
    throw new Error("The CiteSync API is unavailable. Try again later.");
  }
  const data = await response.json();
  if (!response.ok) throw new Error(data.detail ?? `The CiteSync API returned ${response.status}.`);
  return data;
}

async function readFiles(files, { paths, pasted, allowEmpty = false } = {}) {
  const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  const entries = [];
  for (const [index, file] of [...files].entries()) {
    const path = paths?.[index] ?? file.name;
    try {
      entries.push([path, decoder.decode(await file.arrayBuffer())]);
    } catch {
      throw new Error(`Could not read ${file.name} as UTF-8.`);
    }
  }
  if (pasted) entries.push(pasted);
  if (new Set(entries.map(([name]) => name)).size !== entries.length) {
    throw new Error("Give each file a different name or path.");
  }
  if (!allowEmpty && !entries.length) throw new Error("Choose at least one file.");
  return Object.fromEntries(entries);
}

function outputFiles(kind, data, format) {
  const files = [];
  if (kind === "validate") {
    if (format === "jsonl") return [["validation.jsonl", data.jsonl]];
    return [[`validation.${format}`, json(data)]];
  }
  if (data.citation) files.push([citationNames[data.citation.format], data.citation.text]);
  if (data.text !== undefined) files.push([citationNames[data.format] ?? "citesync.toml", data.text]);
  if (data.diff) files.push(["citesync.patch", data.diff]);
  files.push(...Object.entries(data.files ?? {}));
  if (data.sarif) files.push(["report.sarif", json(data.sarif)]);
  if (data.capture) files.push(["citation-capture.json", json(data.capture)]);
  files.push([`${kind}-report.json`, json(data)]);
  return files;
}

function resultView(kind, download) {
  const result = $(`[data-workflow-result="${kind}"]`);
  result.className = "workflow-result";
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  const output = document.createElement("div");
  result.append(status, output);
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
    preview.setAttribute("aria-label", "Output preview");
    function update() {
      preview.textContent = files[choice.selectedIndex][1];
    }
    choice.addEventListener("change", update);
    update();
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Download output";
    button.addEventListener("click", () => {
      const [name, text] = files[choice.selectedIndex];
      download(text, name.split("/").at(-1), "text/plain;charset=utf-8");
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
    status.textContent = "Working…";
    output.replaceChildren();
    output.setAttribute("aria-busy", "true");
    try {
      const data = await run();
      render(outputFiles(kind, data, format));
      status.textContent = data.summary
        ? `${data.summary.errors} errors, ${data.summary.warnings} warnings. Open the report for details.`
        : "Output ready.";
    } catch (error) {
      status.textContent = error.message;
    } finally {
      busy = false;
      output.removeAttribute("aria-busy");
    }
  };
}

export function installWorkflows(local, download) {
  const validate = resultView("validate", download);
  $("#validate-form").addEventListener("submit", (event) => {
    const format = value("validate-format");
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
  $("#url-form").addEventListener("submit", (event) => {
    validate(event, () => {
      const url = new URL(value("validate-url"));
      if (url.protocol !== "https:" || url.username || url.password) {
        throw new Error("Use a public HTTPS URL with no username or password.");
      }
      const filename = value("url-filename");
      return callAPI("lint", { query: { url: url.href, ...(filename && { filename }) } });
    });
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
      const label = document.createElement("label");
      label.htmlFor = `repository-path-${++nextPath}`;
      label.textContent = `Path for ${file.name}`;
      const path = document.createElement("input");
      path.id = label.htmlFor;
      path.value = file.name;
      path.required = true;
      path.spellcheck = false;
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      remove.setAttribute("aria-label", `Remove ${file.name}`);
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
  $("#cite-replay").addEventListener("change", () => {
    const replay = $("#cite-replay").files.length > 0;
    $("#cite-capture").disabled = replay;
    if (replay) $("#cite-capture").checked = false;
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
      const [capture] = $("#cite-replay").files;
      if (capture) {
        let replay;
        try {
          const data = JSON.parse(await capture.text());
          replay = data?.capture ?? data;
        } catch {
          throw new Error("Choose a citation capture saved as JSON.");
        }
        return local("cite", { ...payload, replay });
      }
      return callAPI("cite", { payload: { ...payload, capture: $("#cite-capture").checked } });
    });
  });

  const rules = resultView("rules", download);
  $("#rules-form").addEventListener("submit", (event) => {
    rules(event, () =>
      event.submitter?.hasAttribute("data-explain")
        ? local("explain", { rule: value("rule-name") })
        : local("rules", {}),
    );
  });
}
