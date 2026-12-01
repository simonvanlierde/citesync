# Architecture

This page is for a contributor about to change the code. It shows how data moves through citesync, what each module in `src/citesync/` owns, and where the reasons behind the design are written down.

## How data moves

```mermaid
flowchart TD
    cli["cli: parse arguments, pick a command"] --> config["config: find and validate the config"]
    config --> discover["check.discover: find the metadata files"]
    discover --> formats["formats: read each file into one record of CodeMeta terms"]
    mapping["mapping + mapping-*.json: where each term sits in each format"] --> formats
    codecs["codecs: how a value is spelled"] --> formats
    adapters["maven, core_metadata, research_metadata: parse POM, PKG-INFO, DESCRIPTION"] --> formats
    formats --> source["source of truth: the configured source file"]
    source --> check["check: rules and term-by-term comparison"]
    source --> write["write, init: edit files in place"]
    source --> export["export: BibTeX, CSL-JSON, APA, ..."]
    formats -.-> lint["lint: per-file CodeMeta rules, no source"]
    check --> positions["positions: line and column of a key"]
    positions --> findings["findings"]
    lint --> findings
    write --> findings
    findings --> out["text, json, jsonl, github, sarif"]
    export --> files["export files"]
    write --> files
    web["cite: DOI, arXiv, OpenAlex, GitHub"] --> export
    web --> write
    pyodide["playground: playground.generate in a Pyodide worker"] -.-> check
    pyodide -.-> write
    pyodide -.-> export
```

`check`, `write` and `export` all read files through `formats`, so they read each file the same way. Only `check` adds line and column positions. `lint` skips the source and config and reads one `codemeta.json` at a time. `jsonl` is for `lint` only. `cite` reads no source: it builds a record from public metadata and reuses the `export` renderers and `write`'s file creation. The playground calls `citesync.playground.generate` instead of the command line, in a temporary repository per request.

Why the mapping is copied from codemeta-drift, and why value conversions stay in citesync, is in [decision 0002](decisions/0002-vendored-mapping.md) and [decision 0006](decisions/0006-field-conversions-from-codemeta-drift-and-codemeta-3.md).

## Modules

| Module | Owns |
| --- | --- |
| `cli` | The commands, their arguments, exit codes, and every output format. |
| `config` | Finding the config, validating it, and finding the repo root. |
| `check` | File discovery, the source, the term-by-term comparison, and `Finding`. |
| `rules` | Each rule's id, severity and help text. [rules.md](rules.md) is generated from it. |
| `formats` | Reading each supported file into one record keyed by CodeMeta terms, and the CodeMeta lint rules. |
| `mapping` | Loading the vendored mapping and parsing its path grammar. |
| `codecs` | How a value is spelled in each format: licenses, ORCIDs, DOIs, SWHIDs. |
| `maven` | Reading a static `pom.xml` into the fields the mapping names. |
| `core_metadata` | Reading distribution headers such as `PKG-INFO`. |
| `research_metadata` | Reading R `DESCRIPTION` and Julia `Project.toml`. |
| `write` | `write` and `init`: format-preserving edits, and filling selected omissions. |
| `jsonsplice` | Replacing JSON values in the original text, so other bytes stay. |
| `export` | BibTeX, CSL-JSON, APA 7, JSON-LD, DataCite XML, RIS and EndNote, and the `export-stale` check. |
| `lint` | `citesync lint`: the per-file CodeMeta rules over many files. |
| `cite` | `citesync cite`: a citation from public metadata. |
| `cite_sources` | Parsing an identifier and resolving it through a provider. |
| `cite_http` | Fetching from known services, and replaying recorded responses in tests. |
| `cite_evidence` | Attribution and reference evidence for one OpenAlex work. |
| `positions` | Where a finding's key sits in its file, for editors, annotations and SARIF. |
| `errors` | `CheckError`, `UnreadableError`, `CannotWrite` and `did_you_mean`. |
| `playground`, `playground_exports` | The browser entry point and its package metadata templates. |
| `__main__`, `__init__` | `python -m citesync`, and the package docstring. |

The data files in the same folder are `mapping-local.json` (CodeMeta 3.0 and 3.1) and `mapping-4.0.json` (4.0), `mapping-vectors.json` (their test vectors), `mapping.schema.json`, and `MAPPING_SOURCE`, which pins the codemeta-drift tag and commit and the sha256 of each copied file (`tests/test_mapping.py` checks them).

## Where to read more

- [Decision 0001](decisions/0001-pluggable-source.md): why any supported file can be the source.
- [Decision 0003](decisions/0003-manifests-opt-in.md): why `write` changes only the manifest fields you select.
- [Decision 0008](decisions/0008-lint-codemeta-offline.md): why `lint` needs no source or config.
- [Design decisions](decisions/index.md): the full list.
- [formats.md](formats.md): the supported files and where each term sits.
- [rules.md](rules.md): every rule a finding can come from.
- [output.md](output.md): the output formats and the JSON envelope.
- [config.md](config.md): the config fields.
- Per-command guides: [init](init.md), [check](check.md), [write](write.md), [export](export.md), [cite](cite.md).
- [assurance.md](assurance.md): how the project tests itself.
- [playground/README.md](https://github.com/simonvanlierde/citesync/blob/main/playground/README.md): how the browser build works.
