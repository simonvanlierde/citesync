# Rust integration preview

This branch builds a native CLI and a Wasm module from the same Rust planner.
The existing Python release and hosted API are separate from this preview.

```toml
source = "CITATION.cff"

[managed]
"codemeta.json" = "codemeta-3.0"
```

Only files listed in `[managed]` can be regenerated. Adopting a file discards
anything the renderer cannot derive from the authority. The preview supports
CodeMeta, CFF, Zenodo, BibTeX, and RIS as managed outputs. Manifests stay read-only. Old `files`, `exports`, and `write-manifests` settings do not grant
ownership. Replace them with explicit paths, then run `write --dry-run` before
applying your first write. Create the parent directories for managed files
before previewing or applying a write.

```sh
cargo build --locked --bin citesync
target/debug/citesync write --root path/to/project --dry-run
target/debug/citesync write --root path/to/project
```

Exit codes are 0 for success, 1 for findings, 2 for invalid command usage, and
3 if the operation could not complete. An authored mismatch is still a finding
after a successful managed write. A failed apply reports what landed and what
remains pending. It is not a multi-file transaction.

To test the same repository inputs in the browser, install the locked Node
dependencies and use the matching `wasm-bindgen` CLI.

```sh
cargo build --locked --target wasm32-unknown-unknown -p citesync-wasm
wasm-bindgen --target web --out-dir playground/rust-project \
  target/wasm32-unknown-unknown/debug/citesync_wasm.wasm
pnpm exec playwright test --config playwright.rust.config.mjs
```

## Authority and exit status

Without a configured source, `check` selects an authority only when the
supplied files contain a single eligible candidate. Use `--source` to select
one explicitly. The native CLI checks conventional metadata paths at the
project root. For a nested authority, name its project-relative path in
`citesync.toml` or with `--source`.

Cargo inheritance reads workspace metadata without making the workspace
manifest a target. A dynamic PEP 621 field stays absent. A CodeMeta 4.0
output needs the `codemeta-4.0` renderer or an explicit `--migrate-codemeta`
to replace it with 3.0.

| Status | Meaning |
| --- | --- |
| 0 | No findings |
| 1 | Findings remain after the command. Managed writes may have succeeded. |
| 2 | Invalid command-line arguments |
| 3 | Operation failed. A write reports which files landed and which did not. |

Each file replacement is separate. If a replacement fails after another
file landed, the CLI does not roll back the file it already wrote.

## Hosted API cutover

No v1 route is approved for retirement. The existing Worker remains the live
implementation until a separate cutover. The [API guide](../api/README.md)
documents the current wire contract.

| Route | Consumer evidence | Cutover requirement |
| --- | --- | --- |
| `GET /lint`, `POST /lint` | Released `lint-url` clients use GET. The API guide shows both methods. | Keep URL and raw-body lint without changing response semantics. |
| `GET /source`, `POST /cite` | The Playground Fetch and public citation forms call these routes. | Keep both routes and test the shipped forms against them. |
| `POST /validate`, `GET /rules`, `GET /openapi.json` | The API guide documents batch validation and the rule catalog. The OpenAPI document describes all published routes. | Keep these integrations and validate the advertised schemas against actual replies. |
| Other published v1 operations | The API guide documents these operations. It includes a direct example for `POST /generate`. No per-route traffic data was available in the checkout. | Keep the current routes until their consumers are known or retirement is approved separately. |

Compare the Worker against the public fixtures in a local Workers runtime.
Measure CPU for representative lint and citation requests on the actual plan
before deployment. Check route usage with aggregate counts only, without
collecting URLs or query strings.
