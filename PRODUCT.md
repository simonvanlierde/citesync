# Product

## Platform

web

## Users

Research software engineers, PhD researchers, and open-source maintainers who publish code or datasets and need accurate citation metadata across repository files. They work in Git repositories (CLI, pre-commit, CI) or visit the browser playground when they want a citation file without installing Python.

## Product Purpose

**Mission:** Keep software citation metadata accurate and in sync across every metadata file in a repository, from one source of truth.

**Vision:** Research software repositories treat citation metadata like tests and linters—checked on every commit, derived from shared community crosswalks, and easy to generate even for first-time authors.

**Success looks like:**

- Maintainers edit one file (`CITATION.cff` by default) and keep `codemeta.json`, `.zenodo.json`, package manifests, and citation exports aligned without manual copy-paste.
- Research software templates ship `citesync check` in CI or pre-commit by default, and outside repositories adopt it as part of their release routine.
- A researcher with no Python environment can open the browser playground, paste a manifest or enter basic details, inspect the generated citation files, and copy or download them in under a minute.

## Positioning

Three layers, in priority order:

1. **Metadata sync and verification first.** citesync compares, lints, and rewrites citation files (`CITATION.cff`, `codemeta.json`, `.zenodo.json`, package manifests, and citation exports) from one source file, preserving comments and unmapped fields.
2. **Part of an open-science metadata tool family.** Every field mapping comes from CodeMeta's crosswalks via [codemeta-drift](https://github.com/simonvanlierde/codemeta-drift), not hand-maintained rules. Dataset metadata interoperates with [sourceledger](https://github.com/simonvanlierde/sourceledger) (RO-Crate and Croissant).
3. **Zero-install entry point.** The browser playground runs the same Python engine through Pyodide so anyone can generate, inspect, and export citation files locally in the browser before adopting the CLI or pre-commit hook.

## Operating Context

- **CLI and Git hooks:** `citesync init`, `check`, `write`, `lint`, `export`, `cite`, and `explain`, run via `uvx` / `uv tool install`, `prek` / `pre-commit`, or GitHub Actions (with text, JSON, GitHub annotations, and SARIF output).
- **Browser playground and docs:** One static site at `simonvanlierde.com/citesync/` pairing the interactive playground with searchable Zensical documentation under `/docs/`.
- **Publishing ecosystems:** Zenodo archives, Software Heritage, Research Software Directory (RSD), PyPI, Cargo, npm, CRAN/R, Julia, Composer, Maven, Pandoc, and Quarto.

## Capabilities and Constraints

- **Pinned crosswalks only:** Field locations come from the vendored `codemeta-drift` export (`mapping-*.json`). Missing mappings are added upstream first, then adopted through a reviewed update.
- **Metadata as data:** Package manifests are read statically, never executed. Projects that compute metadata at build time compare against built distribution metadata (`METADATA` / `PKG-INFO`).
- **Browser playground privacy:** Files stay in browser memory with no uploads, analytics, or draft persistence. Runtime assets load from pinned `cdn.jsdelivr.net` (offline support is not promised).
- **Playground draft and export rules:** Detect inputs conservatively with an explicit override; preserve unchanged source drafts; keep partial drafts editable; transfer metadata between file and form modes via the Python engine; keep extra CodeMeta metadata through form edits; reject stale async results; disable stale exports; keep incomplete package templates in a separate labelled group; keep name correction optional and separate from export eligibility; lead with copying one file and offer a citation ZIP on demand (never template bundles).
- **Public CLI, internal modules:** The CLI, exit codes, and pre-commit hook are the user interface. Internal Python modules may change between releases until v1.0.

## Brand Commitments

- **Canonical name:** Always lowercase `citesync` in prose, headings, UI, and documentation (never `CiteSync`).
- **Shared visual family:** Branding and geometric mark design must extend cleanly to sibling open-science tools (`codemeta-drift`, `sourceledger`) rather than locking into a one-off motif.
- **Tone:** Plain, direct, and grounded—an open-science index and tool, not marketing copy. Keep privacy, scope, and experimental status honest.
- **Colophon:** Playground and docs share one colophon with the project name, linked author, first-publication year (2026), Zenodo DOI, Apache-2.0 licence, and project links.

## Evidence on Hand

- Live CLI and PyPI package (`citesync` v0.8.0, Zenodo DOI `10.5281/zenodo.23779706`).
- Tested against five public repositories documented in `docs/tested-repositories.md`.
- Browser playground and Zensical documentation site built from `playground/` and `docs/`.
- Architectural decision records in `docs/decisions/0001` through `0007`.
- **Absences not to fabricate:** No third-party testimonials, no adoption counts beyond tested repositories, and no claimed v1.0 stability guarantee while `README.md` still marks the project experimental.

## Product Principles

1. **One source, lossless sync.** Edit one file; rewrite the rest without clobbering comments, formatting, or fields citesync does not own.
2. **Standards over custom rules.** Follow CodeMeta crosswalks, SPDX licence identifiers, ORCID URLs, and CRediT roles rather than inventing another metadata dialect.
3. **Honest omissions.** When a target format cannot represent a field or role, say so plainly instead of silently dropping it.
4. **Same engine everywhere.** CLI, pre-commit hook, and browser playground run the same converter and rules.
5. **No lock-in or telemetry.** Plain files in the user's repository; zero uploads or tracking in the browser.

## Accessibility & Inclusion

- Label all inputs, support keyboard tabs and combobox navigation, announce meaningful loading/error/completion states without announcing every keystroke, retain drafts on failure, and disable stale exports.
- Maintain light and dark themes, narrow phone layouts, forced-colors support, and 44px minimum interactive targets.
- Verify real-device screen-reader announcements and mobile Safari behavior before claiming full conformance.
