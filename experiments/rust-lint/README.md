# Offline CodeMeta 4.0 lint in Rust

An unpublished experiment. The native CLI and browser Wasm harness call the
same lint function. Python still owns the installed CLI, hooks, writer,
shipped playground, Worker and release.

## Build and check

From the repository root, with Rust, Python 3.13 or newer for the reference,
and the existing locked project environment:

```sh
uv sync --locked
cargo build --locked --release --manifest-path experiments/rust-lint/Cargo.toml
PYTHONPATH=. uv run --locked python experiments/rust-lint/compare.py \
  experiments/rust-lint/target/release/citesync-rust experiments/rust-lint/target/browser-cases.json
```

The check reuses the clean, typo, wrong-type and malformed inputs from
`tests/test_lint.py`, changing only the version of the fixture context. It
also tests context handling, nested findings, order, severity, and this
repository's release CodeMeta with its context set to 4.0 in a temporary copy.
The build packs the 4.0 vocabulary and earlier term names from the existing
codemeta-drift v0.11.0 pin in `src/citesync/MAPPING_SOURCE`. It reads rule IDs,
severity, help and URLs from Python's rule registry. Lint does not extract a
record, so it does not use or duplicate crosswalk rows.

For the browser, use the `wasm32-unknown-unknown` target, the wasm-bindgen
0.2.130 CLI, and Playwright's Chromium from this repo's locked Node environment.

```sh
cargo build --locked --release --target wasm32-unknown-unknown --lib \
  --manifest-path experiments/rust-lint/Cargo.toml
wasm-bindgen --target web --no-typescript --out-dir experiments/rust-lint/browser/pkg \
  experiments/rust-lint/target/wasm32-unknown-unknown/release/citesync_rust.wasm
node experiments/rust-lint/browser-check.mjs
```

The check loads only the static page and Wasm assets. It then disables
Chromium's network, fills the form with the same fixtures, compares findings
and outcomes, and fails if lint attempts a request. To try it by hand, serve
`experiments/rust-lint/browser` with
`uv run python -m http.server 8479 --bind 127.0.0.1 --directory experiments/rust-lint/browser`.

## Try the rewrite in the playground

The local preview uses the existing Validate tab with a TypeScript module worker
around the Rust core. It tries Wasm only for pasted or opened CodeMeta JSON.
The Rust core declines older contexts and inputs it cannot read or diagnose with
parity. Those inputs, non-CodeMeta files and Wasm startup failures use the
existing Pyodide worker. Conversion, generated-file validation and Fetch keep
their existing paths. The preview loads Pyodide only when it needs it.

With the Rust target and wasm-bindgen version above and TypeScript's `tsc`
(Tested with 7.0.2), build and serve the separate preview:

```sh
just playground-wasm-build
uv run python -m http.server 8479 --bind 127.0.0.1 --directory experiments/rust-lint/target/site
```

Open <http://127.0.0.1:8479>, choose **Validate**, and paste a CodeMeta 4.0
record. The adjacent 3.0 example still runs on Python. The normal
`just playground-build` does not need TypeScript or produce Wasm assets.

Run the preview's integration check from the repository root:

```sh
node experiments/rust-lint/playground-check.mjs experiments/rust-lint/target/site
```

The check compares JSONL downloads with the Python CLI, denies the Wasm
download in one case to exercise recovery, and checks that validation sends
no requests containing input. Set `PYODIDE_DIR` to the local runtime mirror
described below to run the fallback cases without CDN access.

## What matches

- The native CLI matches Python on 29 fixtures, plus invalid UTF-8 and a missing
  file. JSONL preserves input and finding order. JSON sorts by file, rule and
  term. Comparisons cover decoded JSON, including messages, locations, severity,
  help, URLs and summary counts, and exits 0 and 1.
- Chromium matches all 29 fixtures and the native refusals for CodeMeta 3.0,
  CFF and npm metadata. A schema.org `@vocab` can still select CodeMeta 4.0 as
  it does in Python. Remote contexts are never fetched.
- The CLI reads explicit JSON paths with `--format json` or `--format jsonl`.
  It does not walk directories or implement file lists, text output or code
  scanning reports. Exit 2 means invalid usage. Exit 3 means report output
  failed. JSON escaping and whitespace are not byte-for-byte identical.
- The core limits input to 1 MB, as the Python playground does. The Python CLI
  has no such limit. The Rust JSON parser has a lower nesting limit, rejects
  some out-of-range numbers, and does not reproduce every Python error message
  or position, such as diagnostics for trailing commas. The tests do not claim
  full parser or path-normalization parity.

## Timings

Paired release-build measurements on Linux x86-64, Ryzen 7 H 255,
CPython 3.14.4, rustc 1.100.1, Chromium 156.0.8078.4 and Pyodide 314.0.7.
Times are milliseconds. Run order alternated after three warm-ups.
Native processes were fresh, pinned to one logical CPU and read warm files.
Both emitted JSONL to the null device. The batch was 10,000 explicit paths
with an even mix of clean, typo, wrong-type and malformed inputs.

| Workload | Python median / p95 | Rust median / p95 | Median gain |
| --- | ---: | ---: | ---: |
| Fresh process, one clean lint (30 pairs) | 64.11 / 113.96 | 1.59 / 4.04 | 40× |
| 10,000-file batch (15 pairs) | 768.27 / 923.55 | 366.21 / 465.49 | 2.1× |
| Browser navigation through first clean lint (15 pairs) | 1,901.5 / 2,542.6 | 19.3 / 38.4 | 99× |

Batch throughput was about 13,000 versus 27,300 files/s. In separate
`time` runs, peak RSS was 18.3 versus 1.9 MiB for one file and 24.3 versus
3.9 MiB for the batch. Browser samples
used fresh Chromium contexts and cache-disabled HTTP responses over loopback.
They measure engine startup and the first result, excluding browser process
startup. The Python baseline uses the existing playground worker on a minimal
page, with its pinned Pyodide files served locally. These are not CDN or Worker
timings. Rust transfers 324 kB of uncompressed Wasm and glue, compared with
about 14 MB for Pyodide and the Python wheels.

To reproduce the native run, execute
`uv run --locked python experiments/rust-lint/bench.py` after the differential
check. To compare in Chromium, run `just playground-build`. Mirror the five
Pyodide assets listed in `browser-check.mjs` from the worker's pinned runtime
URL into `experiments/rust-lint/target/pyodide/`, then run
`node experiments/rust-lint/browser-check.mjs --python`.

## Before switching a default

The release metadata guide already demonstrates the artifact check on v0.9.0.
The startup and browser gains justify developing the rewrite in parallel with
the shipped Python paths. Each replacement still needs its own parity check.

1. Extend Rust lint to the CodeMeta versions the shipped renderer emits and the
   Python CLI accepts. Build the corpus from real release examples plus parser
   edge cases, and test the TypeScript worker in Firefox and WebKit as well as
   Chromium before making it the default.
2. Keep the public URLs and API v1 response contract. Compare native, preview,
   and Worker reports on the same fixtures, including unsupported formats and
   parser failures. Measure first lint and larger records again in that setup.
3. Prove package installation and comment-preserving edits before planning a
   switch for `citesync check` or `citesync write`.

- `uv tool install citesync` currently installs a Python wheel with a
  `citesync` entry point. To preserve this install, a future wheel could ship a
  platform-tagged binary and keep the entry point as a dispatcher. CI would
  need to build, attest and smoke-test the exact candidate wheels on Linux,
  macOS and Windows without a Rust compiler on the user's machine. This experiment builds from the
  checkout, using Python to pack local build data, and does not package it.
- Both existing hooks use `language: python` and call `citesync check` or
  `citesync write` with `pass_filenames: false`. Neither calls standalone
  lint. Keep both hooks as they are until native repository checks and
  writes have their own parity evidence. A separate native lint hook would
  need its own install and cold-cache test.
- Decision [0004](../../docs/decisions/0004-python-and-ruamel.md) still governs
  CFF writes. Draft [PR #205](https://github.com/simonvanlierde/citesync/pull/205)
  shows comment-preserving edits on a planted CFF fixture and refuses anchors,
  aliases and ambiguous layouts. It is evidence for later writer work. This
  slice does not depend on its branch or change its refusals. Before switching
  writers, verify untouched bytes, BOM, newlines, comment ownership and
  idempotence natively and in Chromium, including unchanged bytes on refusal.
