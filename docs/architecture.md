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

## Modules

| Task | Start with |
| --- | --- |
| Read or map a field | [Rust core](../crates/core/Cargo.toml). `metadata` reads records and `crosswalk` finds field locations. |
| Check or update a project | `project` selects an authority and plans edits. `render` creates replacements, and the [CLI](../crates/cli/Cargo.toml) checks paths before writing. |
| Lint input or render a citation | `hosted_lint` checks standalone files, `citation_export` renders citations, and `hosted_cite` resolves responses into records. |
| Change a browser or API operation | [Wasm bindings](../crates/wasm/Cargo.toml), the [browser worker](../playground/worker.mts), and the [Cloudflare Worker](../api/rust/README.md). |

[`MAPPING_SOURCE`](../src/citesync/MAPPING_SOURCE) records the source version,
commit and SHA-256 digests of the vendored data. The Rust core workflow verifies
those digests. The directory holds data, not a Python package. Add missing field
locations to codemeta-drift before updating the pin. The DataCite XML writer uses
a separate vendored write profile.

## Where to read more

- [What runs where](parity.md)
- [Design decisions](decisions/index.md)
- [Browser build and tests](../playground/README.md#run-locally)
