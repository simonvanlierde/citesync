# Switch CiteSync engines together

The Rust paths keep the Python engines for inputs they cannot match. Use the same
commit for the native wheel proof, the Pages build and the Worker wire tests.
The 0.10.0 release metadata pilot stays separate and uses Python.

| Surface | Evidence before switching | Rollback |
| --- | --- | --- |
| Installed CLI | Build and install the release wheels on Linux, macOS, and Windows without a compiler. Compare check and write output, exit codes and edited bytes with Python. | Set `CITESYNC_ENGINE=python` or pin the last Python release. |
| Hooks | Run both hook IDs from empty caches against the same candidate wheels and exact Git revision. Check the stage, file filters, exit status and write bytes. | Set `CITESYNC_ENGINE=python` to use the Git-installed Python package or pin the last Python hook revision. |
| Playground | Check the opt-in Pages candidate and its Python-only rebuild in Chromium, Firefox, and WebKit. Compare the first result and asset bytes with the same Pyodide build. | Rebuild with `just playground-build`. Verify the same URLs and download bytes. |
| Worker v1 | Compare status, headers, body bytes and ETags against the real local Python Worker. Prove successful Wasm execution, declines and no compute egress. Keep hosted CPU profiling separate. | Turn off the shared deployment switch and redeploy the Python router without the compute binding. |

## Build the Playground candidate

`just playground-cutover-build` builds the complete `site/` artifact, including
the docs, Pyodide worker and locked wheels. Unlike the local Wasm preview,
it updates citation files automatically on edit. The Pages workflow deploys a
Python-only build unless the shared cutover switch is on. Neither local build
uploads anything.

The candidate tries Wasm for supported lint, generation, export and rule requests.
Pyodide still handles CFF lint, R, Maven, Quarto, SARIF, repository consistency
checks, write or init previews, and citation ZIP downloads. If Wasm declines one batch member, Pyodide
validates the whole batch. Unsupported generation and export requests use
Pyodide, as do Wasm load failures. Fetch and online citation lookup are unchanged.

Run the existing [offline preview suite](README.md#try-the-rewrite-in-the-playground)
for detailed comparisons. Use the same local `PYODIDE_DIR` mirror to check the
full artifact, then rebuild and check rollback:

```sh
just playground-cutover-build
PYODIDE_DIR=experiments/rust-lint/target/pyodide node experiments/rust-lint/playground-check.mjs site cutover
just playground-build
PYODIDE_DIR=experiments/rust-lint/target/pyodide node experiments/rust-lint/playground-check.mjs site python
```

Set `PLAYWRIGHT_BROWSER=firefox` or `PLAYWRIGHT_BROWSER=webkit` to repeat each
check before replacing the artifact. The check compares a fresh automatic
preview and downloaded citation with Python and denies the Wasm binary to
exercise Pyodide fallback. Its timings and asset sizes are loopback samples.

## CLI and hooks

The release workflow publishes a universal Python wheel and native wheels for
x86-64 Linux with glibc 2.39 or newer, ARM64 macOS 11 or newer, and x86-64 Windows.
`uv tool install citesync` selects the matching wheel. A native wheel tries Rust
for bare `check` and `write` on a supported untagged root CFF and CodeMeta pair.
The planner declines an unsupported snapshot before writing. Python handles
other commands and flags, unsupported documents and platforms without a matching
native wheel.

Git hook installs keep the Python package. If uv is on PATH, the two hook
entry points ask uv for the exact CiteSync version installed from the pinned
Git revision. The release must be available on the configured index. Without
uv, or with `CITESYNC_ENGINE=python`, the hook runs the Git-installed Python
command. The proof tests both paths with cold caches and checks the executable
digest from the job-local index. Publishing makes those wheels available to
consumers. A green proof alone does not.

Keep the Python writer for the inputs covered by
[decision 0004](../../docs/decisions/0004-python-and-ruamel.md) that Rust declines.
Verify comment ownership, quoting, untouched bytes, newline handling and unchanged
files on refusal before expanding the native writer.

## Activate or roll back

1. Merge the reviewed cutover and publish its new signed version. Verify that
   PyPI serves the tested wheels and that the tagged Git hooks run from empty
   caches. Do not overwrite or retag an existing release.
2. Set the repository variable `CITESYNC_RUST_CUTOVER` to `1`. Run the Pages
   and API workflows from `main`. The API job deploys a private Wasm compute
   Worker before binding the public Python router to it.
3. Check the public Playground and API after both workflows finish. Check
   lint, generation and batch validation as well as an input that stays on
   Python. Remote GET, SARIF and archive generation stay on Python. A declined
   or failed Wasm compute request does not change the wire response.
4. To roll back the hosted surfaces, set `CITESYNC_RUST_CUTOVER` to `0` and
   rerun both workflows from `main`. Set `CITESYNC_ENGINE=python` on local
   CLI and hook runs or pin the previous release. Run the same smoke checks.
