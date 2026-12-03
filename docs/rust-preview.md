# Rust integration preview

This branch builds a native CLI and a Wasm module from the same Rust planner.
The existing Python release and hosted API are separate from this preview.

```toml
source = "CITATION.cff"

[managed]
"codemeta.json" = "codemeta-3.0"
```

Only files listed in `[managed]` can be regenerated. Adopting a file discards
anything the renderer cannot derive from the authority. Manifests stay
read-only. Old `files`, `exports`, and `write-manifests` settings do not grant
ownership. Replace them with explicit paths, then run `write --dry-run` before
applying your first write.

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
