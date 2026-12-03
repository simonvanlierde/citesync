const formats = [
  ["cff-1.2.0", "CITATION.cff"],
  ["codemeta", "codemeta.json"],
  ["zenodo", ".zenodo.json"],
  ["pep621", "pyproject.toml"],
  ["cargo", "Cargo.toml"],
  ["npm", "package.json"],
];

export function lookupTerms(rows, query) {
  const needle = query.trim().toLowerCase();
  return [
    ...new Set(
      rows
        .filter((row) => formats.some(([format]) => format === row.format))
        .filter((row) => `${row.term} ${row.path || ""}`.toLowerCase().includes(needle))
        .map((row) => row.term),
    ),
  ];
}

export function fieldLookup() {
  const disclosure = document.querySelector("#field-lookup");
  const search = document.querySelector("#field-search");
  const status = document.querySelector("#lookup-status");
  const results = document.querySelector("#lookup-results");
  const matches = document.querySelector("#lookup-matches");
  const match = document.querySelector("#lookup-match");
  const retry = document.querySelector("#lookup-retry");
  let mapping;
  let loading = false;

  function render() {
    const query = search.value.trim();
    const terms = query ? lookupTerms(mapping.rows, query) : [];
    status.textContent = !query
      ? ""
      : terms.length
        ? `${terms.length} matching ${terms.length === 1 ? "field" : "fields"}`
        : "No matching fields. Try a CodeMeta term or a field name.";
    const previous = match.value;
    matches.hidden = terms.length < 2;
    match.replaceChildren(...terms.map((term) => new Option(term, term)));
    const exact = terms.find((term) => term.toLowerCase() === query.toLowerCase());
    const selected = exact ?? (terms.includes(previous) ? previous : terms[0]);
    if (selected) match.value = selected;
    renderTerm(selected);
  }

  function renderTerm(term) {
    if (!term) {
      results.replaceChildren();
      return;
    }
    const heading = document.createElement("h3");
    heading.id = "lookup-term-heading";
    const field = document.createElement("code");
    field.textContent = term;
    heading.append(field);

    const table = document.createElement("table");
    table.setAttribute("aria-labelledby", heading.id);
    const header = table.createTHead().insertRow();
    for (const text of ["File", "Path"]) {
      const cell = document.createElement("th");
      cell.scope = "col";
      cell.textContent = text;
      header.append(cell);
    }
    const body = table.createTBody();
    for (const [format, filename] of formats) {
      const row = body.insertRow();
      const name = document.createElement("th");
      name.scope = "row";
      name.textContent = filename;
      row.append(name);
      const value = row.insertCell();
      const path = mapping.rows.find((entry) => entry.format === format && entry.term === term)?.path;
      if (path) {
        const content = document.createElement("code");
        content.textContent = path;
        value.append(content);
      } else {
        value.textContent = "Not represented in this mapping";
      }
    }
    results.replaceChildren(heading, table);
  }

  async function load() {
    if (mapping || loading) return;
    loading = true;
    if (document.activeElement === retry) search.focus();
    retry.hidden = true;
    status.textContent = "Loading field mappings…";
    try {
      const response = await fetch(new URL("./lookup.json", import.meta.url));
      if (!response.ok) throw new Error("Mapping unavailable");
      mapping = await response.json();
      const source = document.querySelector("#lookup-source");
      source.textContent = `codemeta-drift ${mapping.tag}`;
      source.href = `https://github.com/simonvanlierde/codemeta-drift/tree/${mapping.commit}`;
      render();
      document.querySelector("#lookup-source-note").hidden = false;
    } catch {
      mapping = undefined;
      status.textContent = "Field mappings could not load. Retry to load them again.";
      retry.hidden = false;
    } finally {
      loading = false;
    }
  }

  disclosure.addEventListener("toggle", () => {
    if (disclosure.open) load();
  });
  search.disabled = false;
  if (disclosure.open) load();
  retry.addEventListener("click", load);
  match.addEventListener("change", () => renderTerm(match.value));
  search.addEventListener("input", () => {
    if (mapping) render();
  });
}
