# 0009. One Rust core for the CLI, Playground and Worker

- Status: accepted
- Date: 2026-12-10
- Supersedes: [0003](0003-manifests-opt-in.md), [0004](0004-python-and-ruamel.md)

## Context

Up to 0.10.0, citesync was a Python package. The browser playground ran it in Pyodide, and the HTTP API ran a Python Worker. Python was chosen in [0004](0004-python-and-ruamel.md) because `write` edited CITATION.cff in place, and only ruamel.yaml kept its comments.

The hosted API runs on the Cloudflare Workers Free plan, which allows 10 ms of CPU per request.

## Decision

One Rust core reads, compares and renders metadata. The native CLI links it directly. The Playground and the Cloudflare Worker run the same core compiled to WebAssembly. The Worker and Playground add I/O around it. [Architecture](../architecture.md#layers) lists the parts they still duplicate.

- `write` never edits the source or a hand-maintained file. It rebuilds each file listed under `[managed]` in `citesync.toml` whole, so no YAML writer that keeps comments is needed.
- A package manifest can't be a managed output. This replaces the `write-manifests` and `files` settings of [0003](0003-manifests-opt-in.md).
- The Python-only API endpoints (`/check`, `/config`, `/explain`, `/export`, `/generate`, `/init`, `/lookup` and `/write`) are not ported. Generate and export run locally.
- Formats and report shapes that only the Python release had are not kept. 0.10.0 stays installable for them.

## Consequences

- A fix in the core reaches the CLI, Playground and API in the same release.
- A managed file loses comments, key order and values the renderer can't derive. [How write works](../write.md) says so; keep such files out of `[managed]`.
- The release ships one executable per target, as a wheel and an archive. citesync itself needs no Python. The hooks still install the wheel into a Python environment that pre-commit or prek manages.
- Typst, RO-Crate and Croissant inputs are not read. Java, Julia, PHP, R and Quarto inputs came back with codemeta-drift rows and Rust readers. Each of the rest needs a codemeta-drift mapping ([0006](0006-field-conversions-from-codemeta-drift-and-codemeta-3.md)) and a Rust reader before it comes back.
