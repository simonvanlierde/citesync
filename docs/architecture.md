# Architecture

Last reviewed: 2026-12-02

## How data moves

```text
Metadata files and manifests
  |
  v
Format readers (mapping and codecs)
  |
  v
Records keyed by CodeMeta terms
  |-- check and lint --> CLI findings (text, JSON, SARIF)
  |-- write -----------> updated metadata files
  `-- export ----------> citations (BibTeX, CSL-JSON, APA, RIS, ...)
       ^
       |
      cite (Crossref, OpenAlex, DataCite)
```

`check`, `write`, `export` and `lint` share format readers. The readers parse files as
data and return records keyed by CodeMeta terms. The pinned codemeta-drift mapping
tells them where to find fields. Codecs translate values between formats.

`check` compares each record with the configured source. `write` uses that source to
update selected fields, and `export` renders citations from it. `lint` checks each
metadata file on its own, without a source or configuration. `cite` builds a record
from public metadata and uses the same export renderers. The playground calls the
same Python engine in Pyodide as the HTTP API in the released version. Both use
`surface` for operations on explicit inputs, and `repository` stages files in an
isolated temporary directory. The CLI uses the actual checkout. See [what runs
where](parity.md) and the [Rust integration preview](rust-preview.md).

## Modules

| Task | Start with |
| --- | --- |
| Add a command, argument or output format | `cli` parses arguments and reports findings. `config` finds the repository root and loads settings. |
| Read or map a field | `formats` reads metadata. `mapping` locates fields and `codecs` handles value conversions. `maven`, `core_metadata` and `research_metadata` parse specific file types. |
| Add a check or change a finding | `check` discovers files and compares records. `rules` holds rule IDs, severity and help. `positions` locates keys in files. |
| Check files outside a project | `lint` finds metadata files and reports what the readers can check in each file alone. |
| Change how files are written | `write` implements `write` and `init`. `jsonsplice` updates JSON without replacing the rest of the text. |
| Change citations | `export` renders citations. `cite`, `cite_sources`, `cite_http` and `cite_evidence` resolve public metadata. |
| Change a shared operation | `surface` dispatches explicit inputs. `repository` shares patch and export logic with the CLI. `playground` generates citation bundles and `playground_exports` creates package templates. |

`src/citesync/MAPPING_SOURCE` records the source version, commit and hashes of the vendored
files. For an unreleased commit the version is the `git describe` label. `tests/test_mapping.py`
checks the pin. Add missing field locations to codemeta-drift, then update the pin here.
The DataCite XML writer uses a separate vendored write profile, not the DataCite REST read paths.
Keep value conversions in citesync.
See [decision 0002](decisions/0002-vendored-mapping.md) and
[decision 0006](decisions/0006-field-conversions-from-codemeta-drift-and-codemeta-3.md).

## Where to read more

- [Design decisions](decisions/index.md)
- [Supported files](formats.md) and [rules](rules.md)
- [Browser build and tests](../playground/README.md#run-locally)
