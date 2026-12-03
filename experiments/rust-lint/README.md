# Rust and TypeScript rewrite

A staged rewrite. The native CLI and browser Wasm harness share the lint and writing code. Python still owns the installed CLI, hooks, writer,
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
The build packs the 3.x and 4.0 vocabularies from the existing
codemeta-drift v0.11.0 pin in `src/citesync/MAPPING_SOURCE`. It reads rule IDs,
severity, help and URLs from Python's rule registry. Lint does not extract a
record, so it does not use or duplicate crosswalk rows.

For the browser, use the `wasm32-unknown-unknown` target, the wasm-bindgen
0.2.130 CLI, and Playwright's Chromium from this repo's locked Node environment.

```sh
cargo build --locked --release --no-default-features --target wasm32-unknown-unknown --lib \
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

The local preview runs a TypeScript module worker in the metadata workbench.
It tries Rust/Wasm for pasted or opened CodeMeta 2.0, 3.0, 3.1 and 4.0 and
CFF 1.2.0. It also checks npm, Composer, Zenodo, RO-Crate, Croissant,
supported wheel `METADATA` and sdist `PKG-INFO`, and both Julia project
filenames. Julia files with syntax the two TOML readers handle differently,
including inline tables, use Pyodide. Batches can return JSON or
JSONL. One unsupported or unreadable file sends the whole batch to Pyodide.
SARIF, ambiguous CodeMeta contexts and Wasm startup failures also use Pyodide. In the preview, choose
**Generate citation files** to convert a file. Wasm generates the citation
files, seven incomplete package templates and the optional citation ZIP
for plain CodeMeta 4.0 software records with structured personal authors.
Canonical ORCID URLs carry through to the citation files and templates
whose formats have an ORCID field. The preview uses Pyodide for other records, form input and reviewed name
corrections. Records with repository URLs also use Pyodide until the pinned
mapping covers their R package template. Fetch keeps its existing path.

The same generator runs from the experimental native CLI. Pass the JSON
request file that the Python command accepts, or use `-` for standard input.

```sh
experiments/rust-lint/target/release/citesync-rust generate request.json
```

The request supplies `filename` (`codemeta.json`), `text` (the CodeMeta JSON
as a string), and optional `archive` (a boolean). Unsupported input exits 3
with a JSON error. The Python `citesync generate` still supports the full
set of input formats and options.

The repository workflow can export BibTeX, CSL-JSON, APA, DataCite XML, RIS,
EndNote and schema.org JSON-LD in Wasm when you add only `codemeta.json` and
name it as the source. CodeMeta lint does not load the renderer or YAML
parser. Other export requests use Pyodide.

With one root `CITATION.cff` and one root `codemeta.json`, the preview can
check or propose updates for title, version and description in Wasm.
It can also check plain structured author lists with ASCII names and
optional canonical ORCID URLs. Author writes and other author shapes still
use Python. With a single software `codemeta.json` explicitly selected as the source,
it can also create a CFF preview for plain titles and structured authors.
Repositories with additional metadata, config, tags or shapes this reader
does not support use Pyodide. The rule list and rule explanations run
in Wasm, including unknown-rule feedback.

With the Rust target and wasm-bindgen version above and TypeScript's `tsc`
(Tested with 7.0.2), build and serve the separate preview:

```sh
just playground-wasm-build
uv run python -m http.server 8479 --bind 127.0.0.1 --directory experiments/rust-lint/target/site
```

Open <http://127.0.0.1:8479> and edit the example or paste a CodeMeta record.
The normal `just playground-build` generates browser JavaScript from the
TypeScript detector, picker and workflows using Node 26. It does not need
`tsc` or produce Wasm assets.

Run the preview's integration check from the repository root:

```sh
node experiments/rust-lint/playground-check.mjs experiments/rust-lint/target/site
```

Set `PLAYWRIGHT_BROWSER=firefox` or `PLAYWRIGHT_BROWSER=webkit` to run the
same checks in another browser. For WebKit on hosts without its libraries,
start a matching Playwright server on loopback and set
`PW_TEST_CONNECT_WS_ENDPOINT` for both browser scripts.

The check compares JSONL, generated files, templates and ZIP entry bytes with
Python. It tests recovery when the Wasm download fails and checks that no
network request carries input. Set `PYODIDE_DIR` to the local runtime mirror
described below to run the fallback cases without CDN access. Set
`BATCH_ONLY=1` to test the Wasm batch path without starting Pyodide.

## Check and write files

The native CLI can compare and update supported fields between CFF, CodeMeta
and Zenodo citations. Omit `--term` to discover a project's source and targets,
compare those fields, and apply the supported config rules. The JSON report
lists the native scope. It does not claim that a clean result checked every
field the Python CLI would check.

```sh
cs=experiments/rust-lint/target/release/citesync-rust
"$cs" check --root /path/to/repository
"$cs" write --diff --root /path/to/repository
"$cs" write --root /path/to/repository
```

The check and diff exit 1 if they find changes. Writing stages all plans
before replacing targets. It exits 1 if any errors remain. Supported project
checks include required fields, ignores, configured CodeMeta versions, and a
separate dataset licence and resource type. `check` warns when a local Git tag
is newer than the source version. `write` never changes the source to match a
tag. A malformed target JSON file is reported without blocking edits to other
targets. A configured
missing dataset can be created from a CodeMeta source without copying software
identifiers to the dataset. The writer fills
selected root JSON scalars when `fill-missing` permits it.

Use `--source`, `--target`, and `--term` to narrow a run. Comparison terms
include `name`, `version`, `description`, `datePublished`, `license`, `author`,
`codeRepository` and `keywords`. The native path compares PEP 440 versions with
an exact-text fallback. PEP 621, Cargo, npm and Typst writes of versions, single licences
and repository URLs need `write-manifests`. Typst prereleases and build
versions are reported without changing the manifest. The writer preserves
existing string quotes and comments in TOML. Composer checks are read-only
and need an explicit `manifests` entry. With `write-manifests = ["author"]`,
npm can take the first citation author when its existing entry is a plain
name or a name-only object. An entry with contact details stays unchanged.
Cargo, Typst, and PEP 621 can replace one unambiguous name in place. They
leave the list alone if it needs reordering or a changed entry has contact
details. The preview writer preserves a TOML BOM if present. The shipped
Python reader still refuses it.
Keyword comparisons use the
configured case and separator rules. The writer edits JSON keyword arrays and
CFF block sequences but refuses edits that would remove comments. It refuses to overwrite
dynamic or inherited manifest values. CodeMeta and CFF author edits can
rename authors with matching ORCIDs, insert authors, and reorder lists without
detaching CFF comments. They refuse ambiguous identities, removals, anchors,
aliases and unsupported scalar layouts.

When the source has no comparable value, repository checks compare other
holders in the Python format and path order. This covers the supported
scalar fields, keywords, and CFF and CodeMeta person lists, including dataset
CodeMeta. Dataset licences still compare only with the source or the configured
dataset licence. PEP 621, Cargo, npm, Composer and Typst author names also
participate. Native reads use the nearest Cargo workspace for inherited fields.
Checks and exports use those values without editing the workspace. Writes that
depend on cross-file inheritance still use Python. The Julia reader accepts `Project.toml` and `JuliaProject.toml`
as read-only inputs. Native checks also read a configured R `DESCRIPTION`
source and Maven `pom.xml` without changing either file. The R reader accepts
literal `Authors@R` only. It checks authors, versions, and licences, and can
rename an existing citation author with the same ORCID. It does not derive
a repository URL from `URL`. Maven checks local POM fields and their licence
URLs without resolving a parent or evaluating property expressions. Both
Quarto extension filenames support mapped name, version and author checks.
With `write-manifests = ["version"]`, the native preview can update an existing
single-line SemVer without rewriting the YAML. Requests for Quarto author changes
or versions the native writer cannot splice exit 3 before any file changes,
including on `write --diff`. Run the Python writer for those requests. R, Maven
and Quarto stay on Python in the browser and Worker.
If the source format has no ORCID field, paired names in other
files still have their ORCIDs checked. `write` never uses peer values to
choose an edit.

Native repository checks point supported CodeMeta comparison, required-field
and lint findings at the JSON key, including escaped keys and mapped aliases.
For findings inside an author array, they point to the array's key.
When the default input is just a supported root CFF and CodeMeta pair, the report also
lists terms that neither file holds. The experimental scope marker stays in
native reports.

The native checker can use extracted wheel `METADATA` and sdist `PKG-INFO`
as read-only inputs for the [release metadata pilot](../../docs/release-metadata.md).
With both citation files present, the v0.9.0 artifacts pass, detect a stale
CFF version, and pass again when it is restored. The production guide still
uses the installed Python CLI.

With software citation files and supported manifests, `check` reports missing
or stale configured exports and `write` regenerates them. Each field comes from the
first file that holds it, starting with the configured source. Dataset files do
not supply fields for software exports. Preview with `write --diff`. Unsupported
metadata inputs leave exports untouched, as do links to export destinations.

The native binary also has `rules`, `explain`, `lookup`, `config --json`, and CFF
`init` from explicit CodeMeta. `cite` can look up DOI, arXiv, public GitHub and
OpenAlex identifiers. Add `--replay` to read a capture directory, a portable
JSON capture, or a JSON report containing a capture without network access.
The native output supports CSL-JSON and supported BibTeX and RIS records.
For a GitHub repository, use `--preferred` to select the mapped CFF reference
instead of the repository citation. Use Python for non-ASCII DOIs, repository
records with decomposed Unicode, capture or evidence options,
and CFF and CodeMeta output. Python also handles BibTeX and RIS citations
with venue, volume, issue, pages or arXiv fields that the pinned output
mapping does not cover. CodeMeta exports support
BibTeX, RIS and CSL-JSON for software and datasets, and APA, EndNote, DataCite XML
and schema.org JSON-LD for software.
The bibliographic `export` command uses the same repository inputs as `check`.
To export just a dataset, pass `--source dataset.codemeta.json` and choose a
format that can represent datasets.
DataCite uses the pinned XML write profile, not the REST field paths.
Replaying a citation does not contact the provider. The binary is still built
from this checkout rather than installed through the shipped Python wheel or
hooks. Run `just rust-rewrite-check` for the native tests and Python comparisons.

Add `--format csl-json --json` to replay an ASCII DOI for a DataCite dataset
with the Crossref 404 and the DataCite 200 as the only captured responses.
The report includes the verified manifest rows in capture order. It supports
titles, simple author names, versions, publishers, dates without timestamps,
and URLs. Use Python for other reports, including live lookups, captures with
extra responses, and datasets with mapped ORCIDs, contributors, licences,
descriptions, keywords, or version relations.

Build the separate writer Wasm and check offline CFF editing, citation export
and dataset creation:

```sh
just wasm-writer-build
node experiments/rust-lint/write-browser-check.mjs experiments/rust-lint/target/writer-wasm
```

## What matches

- The native linter matches Python on 95 CodeMeta and 30 CFF fixtures.
  CFF lint and edits reject out-of-range Unicode escapes. Some malformed CFF
  inputs still give different parser diagnostics. JSONL preserves input and
  finding order. JSON sorts by file, rule and term. Comparisons cover decoded JSON, including messages, locations, severity,
  help, URLs and summary counts, and exits 0 and 1.
- The browser Validate path matches Python's JSONL for all four CodeMeta versions.
  The offline suite compares mixed JSON and JSONL batches against Python,
  including ordering and whole-batch fallback. A schema.org `@vocab` can
  still select CodeMeta 4.0. Remote contexts are never fetched.
- The native CLI lints CodeMeta, CFF, wheel `METADATA`, sdist `PKG-INFO`,
  npm, Zenodo, Composer, RO-Crate, Croissant, Julia projects, R DESCRIPTION,
  Maven POM documents, and both Quarto extension filenames.
  It discovers metadata in directories.
  Pass `--files-from FILE` for one path per line or
  `--files-from -` for stdin. Output defaults to text, with JSON, streaming
  JSONL, GitHub annotations and SARIF also available.
  Exit 2 means invalid usage and exit 3 means a list or report I/O failure.
  Native JSON report whitespace and escaping can differ from Python.
- The core limits input to 1 MB, as the Python playground does. The Python CLI
  has no such limit. The Rust JSON parser has a lower nesting limit, rejects
  some out-of-range numbers, and does not reproduce every Python error message
  or position, such as diagnostics for trailing commas. The tests do not claim
  full parser or path-normalization parity.

## Original 4.0 lint timings

The initial prototype used paired release-build measurements on Linux x86-64, Ryzen 7 H 255,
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
URL into `experiments/rust-lint/target/pyodide/`. Build the lint-only Wasm
as shown above. Run `node experiments/rust-lint/browser-check.mjs --python`.
The check reports the first clean result and uncompressed response body
bytes for one-author and 100-author records.

## Native generation timing

On Linux x86-64, a small CodeMeta 4.0 software record with one structured
author and the ZIP enabled took 2.37 ms in Rust versus 99.84 ms in Python.
These are medians for 35 fresh-process runs per command after five warm-ups
with `hyperfine -N`. Both wrote the full JSON response. This sample measures
native CLI startup plus conversion. It does not measure large collections,
the browser or the HTTP API.

The uncompressed writer Wasm grew from 1.98 MB to 2.27 MB. The separate
lint-only Wasm stayed at 368 kB, so lint does not download the generator.

## Local Worker v1 canary

The Python v1 router still validates requests, applies rate limits and
serializes responses. The canary replaces only the computation for supported
`POST /lint`, `POST /generate` and `POST /validate` cases with the same
Wasm used by the playground. The API's pinned Wrangler dependencies start a
workerd process on a temporary loopback port. It does not change or deploy the shipped Worker.

```sh
pnpm --dir api install --frozen-lockfile
just worker-canary-check
```

The check compares status, headers, body bytes and ETags with the
unmodified Python router. It verifies which requests reached Wasm and which
fell back. For the rollback check, it repeats every case with no compute
backend attached. It also makes every Wasm hit return an empty 204 and checks
that Python still returns the same response, including JSONL order.

The validate canary uses the browser batch core for supported
CodeMeta contexts, named JSON and distribution metadata files, and supported
Julia project files. Python
renders JSON and JSONL. JSON sorts the findings. JSONL
preserves both file submission order and finding order. Malformed records,
unsupported filenames or contexts, and a bad backend response send the
whole batch to Python. CFF still uses Python because the Wasm parser can
accept records that Python reports as unreadable. SARIF bypasses Wasm.

Single-record lint with malformed JSON, unsupported contexts or carriage
returns uses Python. So do GET requests and ZIP generation. The Rust ZIP
contains the same ordered entries, but its compressed bytes and ETag can
differ from Python's.

The canary fails if the compute Worker attempts an outbound request.
The router runs under CPython for the full check. To compare a subset with
the actual Python Worker entrypoint too, start a fresh local Worker using
the [API setup](../../api/README.md#run-locally). Pass its loopback URL to
the canary. Use the port Wrangler reports.

```sh
CITESYNC_CANARY_PYTHON_URL=http://127.0.0.1:8787 just worker-canary-check
```

These comparisons do not measure hosted Worker CPU.

## Before switching a default

See the [cutover and rollback plan](cutover.md) for gates by surface.

The release metadata guide already demonstrates the artifact check on v0.9.0.
The startup and browser gains justify developing the rewrite in parallel with
the shipped Python paths. Each replacement still needs its own parity check.

1. Extend lint to the other metadata formats. Keep the
   differential corpus for real releases and parser edges, and keep the
   Chromium, Firefox and WebKit preview checks green.
2. Keep the public URLs and API v1 response contract. Compare native, preview,
   and Worker reports on the same fixtures, including unsupported formats and
   parser failures. Measure first lint and larger records again in that setup.
3. Keep explicit fallbacks for repository checks and edits on unsupported
   inputs, including writes through Cargo workspace inheritance, unsupported
   Quarto edits and complex author edits. Verify the remaining citation formats and options against
   the Python command before replacing it.
   Prove package installation and both hooks before switching the installed command.

- The draft creates platform-tagged wheel candidates for Linux, macOS and
  Windows. The proof installs `citesync` by name from a job-local index and
  tests both Git hooks from the exact draft revision with cold caches. See
  the [cutover plan](cutover.md) for what the private proof still cannot
  establish about a public install or the command's text output.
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
