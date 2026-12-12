# Architecture

The native CLI, Playground and HTTP Worker use the same Rust core. The core
parses metadata as data and normalizes it to CodeMeta terms. The pinned
codemeta-drift export supplies field locations. CiteSync translates values
such as names, versions and identifiers.

## How data moves

```text
Metadata files and manifests
  -> format readers and crosswalk
  -> records keyed by CodeMeta terms
     -> lint findings for individual files
     -> comparison against the project authority
     -> replacements for explicitly managed paths
     -> citation exports
```

The CLI reads a checkout and applies planned replacements. The Playground runs
the core in a browser Web Worker through Wasm. It plans changes against the
files the user selects and offers the replacements for download. The Cloudflare
Worker runs the Wasm engine for hosted lint and citation requests, with an HTTP
adapter for fetching public records, validating requests and setting response
headers. It does not write to repositories.

## Layers

The adapters do I/O and call the core. The CLI links `citesync-core` directly.
The Playground worker and the Cloudflare Worker call it through the Wasm
bindings in `crates/wasm`. Inside the core, an arrow points from a module to one
it uses. Some modules use each other, so the core has no strict layering yet.
The docs site shows the diagram's source;
[GitHub renders it](https://github.com/simonvanlierde/citesync/blob/main/docs/architecture.md#layers).

```mermaid
flowchart TD
  subgraph adapters
    CLI["crates/cli: main, cite, capture, hosted, fs"]
    WASM["crates/wasm: Wasm bindings"]
    PGW["playground/worker.mts: message dispatch"]
    APIW["api/rust: routing, limits, fetch"]
  end
  CLI --> CORE
  WASM --> CORE
  PGW --> WASM
  APIW --> WASM
  subgraph CORE[crates/core]
    project --> metadata
    metadata --> project
    metadata --> render
    render --> metadata
    metadata --> citation_export
    citation_export --> metadata
    metadata --> lint
    lint --> metadata
    lint --> core_metadata
    metadata --> core_metadata
    generation --> render
    generation --> citation_export
    generation --> generation_templates
    cite --> metadata
    cite --> render
    cite --> citation_export
    cite --> ids
    metadata --> ids
    metadata --> format
    render --> normalization
    citation_export --> normalization
    metadata --> crosswalk
    render --> crosswalk
    lint --> crosswalk
    crosswalk --> DATA["src/citesync/*.json (vendored)"]
  end
```

`cite` resolves a citation without network access: it names each provider
response it needs, and `citesync cite --replay` answers from a saved capture
while the Worker fetches. `lint` builds every lint report, SARIF included. The
capture checks are still written twice, in `crates/cli/src/capture.rs` and
`api/rust/cite.ts`: change both together. `format` lists the metadata filenames
the Worker, the OpenAPI document and the Playground also name, and its tests
compare those lists.

## Modules

| Task | Start with |
| --- | --- |
| Read or map a field | [Rust core](../crates/core/Cargo.toml). `metadata` reads records and `crosswalk` finds field locations. |
| Check or update a project | `project` selects an authority and plans edits. `render` creates replacements, and the [CLI](../crates/cli/Cargo.toml) checks paths before writing. |
| Lint input or render a citation | `lint` checks standalone files, `citation_export` renders citations, `cite` resolves provider responses into records, and `ids` parses identifiers. |
| Change a browser or API operation | [Wasm bindings](../crates/wasm/Cargo.toml), the [browser worker](../playground/worker.mts), and the [Cloudflare Worker](../api/rust/README.md). |

[`MAPPING_SOURCE`](../src/citesync/MAPPING_SOURCE) records the source version,
commit and SHA-256 digests of the vendored data. The Rust core workflow verifies
those digests. The directory holds data, not a Python package. Add missing field
locations to codemeta-drift before updating the pin. The DataCite XML writer uses
a separate vendored write profile.

## Where to read more

- [What runs where](parity.md)
- [Design decisions](decisions/index.md)
- [Build and test locally](../DEVELOPMENT.md#run-locally)
