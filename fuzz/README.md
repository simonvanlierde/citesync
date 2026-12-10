# Fuzz targets

cargo-fuzz targets for the code that reads untrusted bytes: uploaded metadata files, provider
responses and saved citation captures. The Worker and the Playground pass user input straight to
these functions, so a panic, a sanitizer error or an input that takes a second is a bug.

| Target | Entry point |
| --- | --- |
| `hosted_lint_report` | `hosted_lint_report` with each filename hint |
| `hosted_cite` | `hosted_cite` for Crossref, DataCite and GitHub responses |
| `hosted_cite_arxiv` | `hosted_cite_arxiv` and `arxiv_record_id` on Atom, with DataCite names |
| `identifiers` | `citation_identifier`, `doi`, `arxiv_id`, `arxiv_parts`, `openalex_id` |
| `openalex` | `openalex_work`, `openalex_target`, `openalex_evidence` |
| `export` | `export`: every reader (CFF, CodeMeta, Zenodo, Cargo, PEP 621, package.json, PKG-INFO) to every format |
| `details` | `details`, `draft` and `generate` |
| `plan_roundtrip` | `plan` with write, then `plan` again on the written files |
| `capture` | the CLI's capture reader behind `cite --replay` |

Each target's first comment says how it splits the input. `seeds/<target>/` holds small seeds
made from the test goldens and fixtures.

cargo-fuzz needs a nightly toolchain. Use the dated nightly that `.github/workflows/fuzz.yml`
pins, from this directory:

```sh
cargo +nightly-2026-11-25 fuzz run -O hosted_cite corpus/hosted_cite seeds/hosted_cite -- -timeout=1
```

Crashes land in `artifacts/<target>/`. Minimise one with `cargo fuzz tmin <target> <file>`, then
add the input as a regression test in `crates/core/tests/` before fixing it.

The weekly `Fuzz` workflow runs each target for five minutes and uploads any crash.
