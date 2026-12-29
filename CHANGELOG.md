# Changelog

This changelog follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Releases before 1.0 may include breaking changes.

## [Unreleased]

## [0.11.0] - 2026-12-09

To upgrade from 0.10.0:

- **Breaking:** citesync is now one native executable. `uv tool install citesync` and `pip install citesync` install it from a wheel for Linux (glibc 2.28 or newer), macOS 11 or newer and Windows, on x86-64 and ARM64. Elsewhere, an unpinned install resolves 0.10.0: pin `citesync==0.11.0` or [build from source](docs/getting-started.md#build-from-source).
- The hooks still install citesync themselves, now from the native wheel on PyPI. `pre-commit autoupdate` or `rev: v0.11.0` is enough where a wheel exists. Elsewhere, run a source build from a local hook ([pre-commit hook](docs/pre-commit.md#what-the-hook-installs)).
- **Breaking:** citesync reads its settings only from `citesync.toml`. Move them from `.citesync.toml` or `[tool.citesync]` in `pyproject.toml`: citesync stops with an error while either is there. `citesync write` changes only the files listed in its `[managed]` table. The `files`, `exports` and `write-manifests` settings no longer grant ownership. List the outputs, then run `citesync write --dry-run` before the first write ([managed outputs](docs/config.md#managed-outputs)).
- **Breaking:** `citesync.toml` takes only `source` and `[managed]`. Any other key stops the run with exit 3, such as `required-fields`, `fill-missing`, `ignore`, `codemeta-version`, `keywords-case-sensitive`, `keywords-ignore-separators` or `manifests`. Remove them ([configuration](docs/config.md)).
- **Breaking:** `[managed]` outputs are CITATION.cff, codemeta.json, `.zenodo.json`, BibTeX and RIS. Make APA, CSL-JSON, DataCite, EndNote and JSON-LD files with `citesync export --format` ([managed outputs](docs/config.md#managed-outputs)).
- **Breaking:** `citesync lint` no longer reads composer.json, pom.xml, typst.toml, `_extension.yml`, DESCRIPTION, Project.toml, JuliaProject.toml, RO-Crate or Croissant files. It reports each as `unreadable` ([supported files](docs/formats.md)).
- **Breaking:** `citesync lint` takes file names only: no directories, no `.` default and no `--files-from`. Pass the files, such as `citesync lint CITATION.cff codemeta.json` ([lint many files](docs/check.md#lint-many-files)).
- **Breaking:** `citesync lint` exits 1 on any finding, warnings included. A file it can't read stops the run with exit 3 ([exit codes](docs/check.md#findings-and-exit-codes)).
- **Breaking:** `write --diff` is now `write --dry-run`. The `--color`, `-q`/`--quiet` and `-v`/`--verbose` options, `check --format` and `rules --format` are gone. Use `--json` for machine-readable reports.
- **Breaking:** `check --json` and `write --json` print a new report, with `source`, `authored`, `managed` and `edits`, and the package no longer ships `output.schema.json` ([JSON output](docs/output.md)).
- **Breaking:** The `init`, `config`, `explain` and `lookup` commands and the dataset checks are not in this release. Keep 0.10.0 where you need them ([rollback](README.md#roll-back-to-0100)).

### Added

- `citesync lint --format jsonl` and `--format sarif` print the JSON Lines and SARIF 2.1.0 reports that the HTTP API's `POST /validate` returns, for code scanning in CI ([lint many files](docs/check.md#lint-many-files)).

### Changed

- **Breaking:** The [hosted API](docs/api.md) no longer serves the Python-only endpoints. Generate and export citation files locally in the [CLI or Playground](docs/parity.md).
- The CLI, Wasm Playground and HTTP Worker use the Rust metadata engine. Native archives and wheels contain the same executable.
- The Playground still downloads citation captures. The CLI replays saved [citation captures](docs/cite.md#replay-a-citation-offline) without a connection. Online citation and URL lint use the hosted API.
- Pages rollback accepts artifacts from successful main deployments and the pinned backup from before the Rust switch. An open tab may need a reload when a deployment replaces its old hashed assets.
- **Breaking:** A `.zenodo.json` from `export`, `generate` or a managed write gives every contributor the type `Other`, which Zenodo requires. The `zenodo-contributor-type` setting is gone.
- `citesync lint` warns with [`metadata-omitted`](docs/rules.md#metadata-omitted) about a CFF or Zenodo `orcid`, or an orcid.org CodeMeta `@id`, that is not an ORCID iD. `check` reads the person without it. A CodeMeta `@id` that is a local node identifier, such as `#marie` or `_:b0` as CRediT Matrix writes it, is read as a node identifier, not an ORCID.
- `check` reports a missing or out-of-date `[managed]` file as [`export-stale`](docs/rules.md#export-stale). A file that lists no people, such as a package.json without an author, is not compared on authors. TOML errors fit on one line, such as `citesync.toml: line 1, column 10: string values must be quoted`.
- Names split as in 0.10.0: "Simon van Lierde" gives the family name "van Lierde", a suffix such as "Jr." stays with the family name, "Family, Given, Jr." reads as one person, and a CFF `name-particle` or `name-suffix` stays in the family name. A family-first name with only a given name ("Hua Luogeng", given name "Luogeng") gets the family name "Hua". Citations keep group names such as "Example Lab" whole. A CodeMeta person with a `name` and only one of `givenName` and `familyName` gets the other part from the name. Where the parts don't match the name, CFF and Zenodo outputs write the whole name as the family name.
- As in 0.10.0, `check` skips a private package.json and a pyproject.toml without `[build-system]` or `[project]` unless you name it as the source. The error for more than one possible source names the `source` config key. In the Playground, correcting an author name leaves the other source metadata alone.
- For a CITATION.cff with a `preferred-citation`, every format you paste into a paper cites the preferred work: APA and EndNote now do so too, as BibTeX, RIS and CSL-JSON already did, for example as a journal article with its journal, volume, issue and pages. They cited the software. The metadata records (JSON-LD, DataCite, CITATION.cff, CodeMeta and `.zenodo.json`) describe the software itself ([citation exports](docs/export.md)). APA and EndNote also cite a dataset, as `[Data set]` and `Dataset`, where they used to stop with "does not support citation kind 'dataset'".
- The [hosted API](docs/api.md#status-codes) answers 413, with a pointer to `citesync lint` and the Playground, which have no such limit, when a CITATION.cff sent to `/lint` is larger than 20 kB, or when the CITATION.cff files in one `/validate` request are larger than 20 kB together. A CITATION.cff over 20 kB that `GET /lint?url=` fetches, or a GitHub repository's CITATION.cff over 20 kB that `/cite` fetches, gives 502, as for any fetched record it can't use; in a `/cite` replay capture it gives 413. Linting a larger CFF can exceed the 10 ms CPU limit of the Workers Free plan. Other formats keep the 100 kB limit.
- The [HTTP API guide](docs/api.md) and the [pre-commit hook guide](docs/pre-commit.md) are on the docs site. The site no longer has a `repository/` page, which repeated the README, or the `rust-preview/` maintainer notes. Write recovery steps moved to [How write works](docs/write.md#safety).
- `citesync generate` and the Playground make the package templates for a record with a repository URL, or with a title after the name such as "lensgrind: optics for hand-ground lenses". An R DESCRIPTION template puts the repository in `URL`. It is left out, with a note, only for a title after the name, because DESCRIPTION has no mapped field for that.
- The vendored mapping is codemeta-drift 0.12.0 (mapping schema 1.12). A CITATION.cff author that is an organisation is written as an entity with `name`, as CFF 1.2.0 defines it. A pyproject.toml template writes the repository under the `repository` label. In a DataCite XML licence, the SPDX attributes come from the write profile.
- An R DESCRIPTION template writes an author with no given name, such as an organisation, as `person("Example Lab", role = "aut")`, as R's `person()` expects, not with an empty given name.
- A field finding from `check` or `write` gives the source's value and the file's, such as `version differs from CITATION.cff: expected '1.2.0', found '1.1.0'`.
- A `.zenodo.json` from `export`, `generate` or a managed write gives the SWHID entry in `related_identifiers` the relation `isIdenticalTo`, which Zenodo requires on each entry.
- The Playground has a new layout. One row of tabs reaches every tool: convert and check, batch validation, repository checks, identifier lookup, field lookup and rules, which used to sit two disclosures deep below the page. A status line beside the tabs shows the one current state, such as "Checked", "Edited" or "2 warnings: Fix lines 16 and 17 and they clear", and mirrors the open tool's own status while another tab is open, and keeps its size, so the page no longer jumps when the converter finishes loading (Chromium layout shift on load 0.20 to under 0.001 on a desktop, 0.22 to 0 on a phone). The citation gets the wider column and wraps long lines, the findings list stays open under the source, and screen readers hear each new check result once, from one live region instead of twelve.
- The Playground opens with an example that has no findings. **Load the example with problems** shows two warnings on purpose.
- The docs site uses the Playground's colours, masthead and Playground link, and its sidebar marks the current page on a tinted row.
- The [hosted API](api/README.md#github-token-for-citation-lookup) sends an optional `GITHUB_TOKEN` secret to the GitHub API, so citing a GitHub repository is less likely to hit GitHub's anonymous rate limit (HTTP 403).
- The Playground loads faster: its converter download is about 18% smaller (1.15 MB instead of 1.41 MB gzipped), and on a slow 4G connection the converter is ready in 8.0 s instead of 9.5 s. The native executable is 7.2 MB instead of 12 MB.
- Linting a `CITATION.cff` reads the YAML once instead of twice. A 400-author file takes about 10% less CPU time.

### Removed

- **Breaking:** The package no longer contains the Python CLI, and the Python Worker and Pyodide Playground are retired. The Python release remains rebuildable from `v0.10.0`.
- **Breaking:** citesync no longer reports ten 0.10.0 rules, such as `required-field-missing`, `keywords-not-subset` and `not-checked`. `citesync rules` and the API's `/rules` leave them out. Links to them from older reports land on [retired rules](docs/rules.md#retired-rules), which says what replaced each one.

### Fixed

- A mapping path filter such as `[k=v]` compares a JSON boolean as `true` or `false` and a whole number as its digits, so `2.0` matches `2`, as codemeta-drift's path grammar says. It compared `True` and `False`, and `2.0` as written.
- The Playground encodes reserved characters in filenames in downloaded SARIF reports.
- `citesync generate` makes the other files when Zenodo can't take the licence, such as a Cargo crate's `MIT OR Apache-2.0`. It notes that `.zenodo.json` was not generated instead of failing ([export](docs/export.md)).
- DataCite XML leaves out control characters, which made the XML invalid when one was in a keyword, name or licence. Keywords that are blank or repeat an earlier keyword once cleaned are left out.
- `citesync generate` leaves the version out of the DESCRIPTION template, with a note, when a component is too large for R, such as `1.99999999999999999999999.0`. R read it as `NA.0`.
- `citesync lint` text output names the key each finding is about, such as `"author.nick"`, as the JSON report's `term` does ([lint](docs/check.md#lint-many-files)).
- APA citations, and the repository and DOI fields of BibTeX, drop control characters and bidirectional overrides, as the other plain-text formats already did. A metadata file can no longer send terminal escapes through `citesync export --format apa`.
- `citesync lint` warns with [`metadata-omitted`](docs/rules.md#metadata-omitted) when it leaves a PKG-INFO or METADATA licence out: a legacy `License` that isn't SPDX, or a `LicenseRef-` expression.
- Without a configured source, `check` and `write` use `CITATION.cff` when the project has one, as the [config guide](docs/config.md#source) and ADR 0001 say. A project with a CITATION.cff and a released pyproject.toml, package.json or Cargo.toml exited 3 with "multiple eligible authorities". The error stays for several candidates without a CITATION.cff.
- A bug that stops citesync exits 3 with `error: internal error` and a link to report it, as documented for errors. It exited 134 (abort) on Linux and macOS and 0xC0000409 on Windows.
- `--root` follows a symlink in its path, as `cd` does, so `--root /tmp/project` works on macOS, where `/tmp` is a symlink. It exited 3 with "refuse symlink". Symlinks inside the project are still refused.
- A file that `citesync write` creates, and a `--save-responses` directory, get the permissions your umask allows, as other new files do. They were readable only by you (mode 600 and 700).
- `citesync.toml` can no longer manage a file inside `.git` through another name for it, such as the Windows short name `GIT~1` or `.git` with an invisible Unicode character in it on macOS HFS+. Such a `[managed]` path is refused like `.git` ([managed outputs](docs/config.md#managed-outputs)).
- The Playground previews the first 256 kB of a large output, such as a citation capture, and offers Show all. Filling the preview with a 4 MB capture froze the page for about 200 ms. Download output still saves the whole file.
- On Windows, a folder where citesync expects a metadata file reads as unreadable with the reason `unexpected file type`, as on Linux and macOS, not `Access is denied`.
- `cite --save-responses DIR` stops before the lookup when the parent of `DIR` is missing, or on Windows is a file. It used to look the citation up and only then fail to save it.
- A command whose output goes to a reader that stops early, such as `citesync generate pyproject.toml | head`, exits with code 3 and no "Broken pipe" error.
- CITATION.cff output writes only valid CFF dates. A datetime such as `2026-03-01T10:00:00Z` becomes `2026-03-01`, a preferred citation published in `2026` gets `year: 2026`, and a year or year-month release date is left out, which `generate` and `cite` note. cffconvert rejected the `"2026"` it wrote before. `check` treats a datetime and its date as the same release date.
- `.zenodo.json` output writes `publication_date` as `YYYY-MM-DD`, the format Zenodo documents. A datetime keeps its date, and a year or year-month is left out, which `generate` notes; Zenodo then uses the publication date.
- `.zenodo.json` output escapes `&`, `<` and `>` in the description, which Zenodo reads as HTML. A plain-text `<lenses>` was stripped as an unknown tag. Reading a `.zenodo.json` turns the escapes back into text.
- CodeMeta output writes `license` as an SPDX URL, such as `https://spdx.org/licenses/MIT`, with one URL per alternative of an OR expression. CodeMeta types `license` as an IRI, so a bare `MIT` read as a relative link. The `jsonld` export already wrote URLs.
- CSL-JSON output gives a preprint, such as an arXiv paper, the type `article`, which CSL 1.0.2 names for preprints, instead of `manuscript`.
- A DOI whose registrant has subdivisions, such as `10.1000.10/abc`, is read and exported. It was dropped from every export.
- BibTeX, RIS and CSL-JSON exports, `generate` and a managed `.bib` or `.ris` work again for a CFF whose `preferred-citation` has a type such as `software`, `book`, `report`, `thesis` or `generic`. They cite the main record, as 0.10.0 did, and `generate` notes it. A preferred citation of type `data` is cited as a dataset. These failed with "unsupported preferred citation type".
- pyproject.toml `[project.urls]` labels are compared as the packaging spec says: case, punctuation and spaces do not count, so `SOURCE` and `Home Page` match `Source` and `Homepage`. A repository under such a label was ignored, though the same URL in the built `PKG-INFO` was found.
- CodeMeta output from a CFF keeps its `preferred-citation` as `referencePublication`, with the title, authors, DOI and date, and a type such as `ScholarlyArticle`. It was dropped.
- The Playground's Validate a batch gives the same JSON, JSON Lines and SARIF reports as the HTTP API's `POST /validate` and `citesync lint`. Its SARIF lacked rule summaries, default levels, the `file://` form of an absolute path and the key in each message, and its JSON report lacked `tool` and `errors` and kept the files in upload order.
- An author kept as one string that reads as a group, such as "The Lensgrind Project Developers" or "Example Lab", stays whole in CITATION.cff, `.zenodo.json` and the Julia `Project.toml` template, as BibTeX, RIS and CSL-JSON already kept it, and the Playground no longer asks to review its name. CITATION.cff split it into `given-names: "The Lensgrind Project"` and `family-names: "Developers"`. The package templates keep an organization's name whole too, and the `Project.toml` template leaves out an empty `given-names`.
- `citesync cite --replay` and the HTTP API's `POST /cite` resolve a citation with the same code, so they fail with the same messages. A DOI that neither Crossref nor DataCite knows gives `DOI '10.1234/example': no record at Crossref or DataCite`, and a GitHub error names the repository and commit, where replay gave a shorter message. The replay report lists its fields in the API's order.
- `citesync lint` and the HTTP API read the ORCID iDs of a CodeMeta Role and its people as `check` reads them. An iD spelled with a dotless `ı` or a long `ſ` in `orcid.org`, or wrapped in the control characters U+001C to U+001F, is not an ORCID iD, so a Role that points at that person gets a `role-dangling` warning.
- `citesync cite` reads HTML, JATS and MathML in a title, container title, description or publisher as plain text, so `A <i>Homo</i> &amp; B` becomes `A Homo & B`. The tags went into the citation as text. Other angle brackets, as in `a < b`, stay ([cite](docs/cite.md)).
- `citesync cite` splits a DataCite "Family, Given" name without a `nameType` when it reads as a person's. "University of California, Berkeley" stays whole.
- `citesync cite` accepts a GitHub repository whose codemeta.json has the type `SoftwareApplication`, alone or in a list of types.

## [0.10.0] - 2026-12-03

To upgrade from 0.9.0:

- **Breaking:** `citesync lint` scans for all supported metadata filenames. If a CodeMeta corpus uses a name reserved for another format, lint a copy with a different filename ([lint guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#lint-many-files)).
- **Breaking:** Invalid values for `--source`, `--dataset-codemeta` and `--dataset-license` now exit 2. A valid source path whose file is missing and an invalid project config still exit 3 ([exit codes](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#findings-and-exit-codes)).
- If your config lists `exports`, run `citesync write` to refresh them. A change to how citations split one-string names can make an existing export report [`export-stale`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#export-stale).
- Two files that split the same display name differently can now give [`author-mismatch`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#author-mismatch). Check which name parts are right before updating either file.

### Changed

- Every [playground example](playground/README.md) shows Radium Atlas, a fictional project credited to Marie Skłodowska-Curie. Automatic detection keeps the selected example’s format. The playground and docs link to the [HTTP API guide](api/README.md).
- The [playground](playground/README.md) opens with an example you can edit and export. It asks before replacing an edited draft. One source drives expandable findings and a citation preview, with the files beside the editor on wide screens. Jump from a finding to its source line, or fetch a public file to edit and check it in the browser. The theme switch is beside the site navigation. The page explains what it does and invites visitors to edit the example. The field comparison shows one term at a time, with the copyable repository check beside it on wide screens.
- Help, version and rules commands start without loading the metadata readers. The lint API initializes CFF parsing before the first request. CodeMeta lint checks scalar types without iterating over a one-item list.
- The lint API warms CodeMeta 4.0 before it starts accepting requests. Lint skips a redundant Unicode scan for ASCII JSON without Unicode escapes and avoids walking scalar values twice.
- New [design decisions](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/decisions/index.md) appear in the documentation menu automatically.
- The [lint API](api/README.md) reads common `CITATION.cff` files faster without changing lint reports or how citesync writes YAML.
- The [roadmap](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/roadmap.md) puts checks on built Python releases and a stable v1.0 interface first. Interoperability and assistive-technology checks are still being explored.
- Each command's help has its own example. Errors about unknown or incompatible options point to that command's help.
- `lint --files-from` reads paths as they arrive. JSONL can emit each result before the producer closes its output ([lint](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#lint-many-files)).
- Plain text respects `CLICOLOR`, `CLICOLOR_FORCE` and `TERM=dumb` in addition to the existing colour settings. Console reports use UTF-8 with LF line endings ([accessibility](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/accessibility.md)).
- The [quickstart](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/getting-started.md) now separates checking, previewing and applying changes. The playground’s copyable command only checks the repository.
- `citesync lint` checks supported metadata files offline, without a source or config. Directory searches skip `node_modules` and Python virtual environments. You can still name an individual file inside either ([lint guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#lint-many-files)). For non-CodeMeta files, it reports format-specific findings and [`metadata-omitted`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#metadata-omitted) when an importer leaves out a value.
- `citesync explain` and reports that include rule help use revised descriptions and suggested fixes ([rules](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md)).
- On the same v0.9.0 files, `check` averaged 70.2 ms versus 61.5 ms. `lint` averaged 52.1 ms versus 50.7 ms for one file and 1.27 s versus 1.41 s for 10,000 files, within its [runtime budget](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/decisions/0008-lint-codemeta-offline.md). Measurements used Python 3.14 on one pinned CPU on a shared Linux host.

### Added

- The Playground and HTTP API validate metadata batches, check repositories, preview writes and initialization, export citations, show configuration, explain rules and resolve public identifiers. Repository previews return files and patches without modifying a checkout ([interface guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/parity.md)).
- `citesync generate`, `citesync lookup` and `citesync lint-url` expose the Playground generator, pinned field lookup and public URL lint on the CLI. `POST /generate` returns the same files, notes and review as the Playground.
- `just bench-suite` measures CLI startup and batch lint as well as API lint and the other HTTP operations. API cases include CodeMeta, CFF and a Python manifest. CI saves both sets of results. Choose a case for `just profile-api`, or emit its request body with `just bench-api-body`.
- An HTTP API runs `citesync lint` on any supported citation or package metadata file by URL or in the request body (with optional `?filename=` override) and answers with the JSON report, for catalogues that can't install citesync. It takes files up to 100 kB, does not cache lint reports, and supports conditional GET from browsers on any site ([lint over HTTP](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#lint-over-http)).
- `citesync lint` reads CodeMeta-like JSON-LD with an inline schema.org `@vocab` and no CodeMeta context, such as NASA HSSI records, as CodeMeta 4.0 instead of `unreadable`. It warns with [`context-not-codemeta`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#context-not-codemeta), and with [`context-prefix-mismatch`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#context-prefix-mismatch) where an inline context binds `codemeta` or `schema` to the wrong IRI or disables the prefix. A null context entry clears the earlier vocabulary and prefix definitions. A `foreign-term` message says when a key resolves under schema.org, and a JSON-LD `{"@value": ...}` is checked as its value.
- `write --json` includes the paths it changed and the number of findings it fixed, even with `--quiet`. The installed package ships the versioned JSON schema at `citesync/output.schema.json`, with the source at `src/citesync/output.schema.json` and a definition for each `lint --format jsonl` record ([output formats](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md#json)).

### Fixed

- Repository [checks](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md) can locate findings in CFF and Quarto files that contain an empty YAML mapping.
- DataCite XML uses a dedicated write profile, so it still includes a known source repository even though DataCite REST lookup no longer guesses one from a landing page or supplement link.
- Local filenames with a question mark or hash keep those characters when `citesync lint` picks the format.
- `citesync generate -` reads UTF-8 even when the terminal uses another encoding, and reports a closed input stream. Interrupted HTTP responses give a network error in `lint-url` and `cite`.
- In the playground, Cancel stays visible while fetching, an edited URL clears the old confirmation, and Undo restores the original file’s line endings. The footer names the converter’s download host.
- The JSON-LD export keeps a licence expression of SPDX ids joined by upper-case `OR`, such as `MIT OR Apache-2.0`, as a list of SPDX URLs, even with extra spaces or tabs between the terms. It used to leave `license` out. An expression with `AND`, `WITH` or a `LicenseRef-` id is still left out: a list reads back as `OR`, so an `AND` would change meaning.
- `write` no longer crashes with "Unsupported insert value type: InlineTable" when `pyproject.toml` lists authors as `[[project.authors]]` tables. It renames and adds authors as tables and keeps the spacing and comments before the next section ([write](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md)).
- A CodeMeta person whose `name` ends with their `givenName` ("Hua Luogeng" with given name "Luogeng") keeps their given name in CFF. If the known part does not match the full name, CFF keeps the full name rather than shortening it. CodeMeta and schema.org JSON-LD exports preserve partial names ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- Citation exports (APA, BibTeX, CSL-JSON, RIS, EndNote, DataCite) split an author kept as one string, such as a Cargo or npm author, as `init` splits it for CITATION.cff. APA now prints `Lovelace, A.`, not `Ada Lovelace`. A group such as "The Rust Project Developers" stays whole ([export](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/export.md)).
- Licence expressions joined only by `OR` compare in any order regardless of the case or spacing of `OR`. For example, `MIT OR Apache-2.0` and a CFF list `[Apache-2.0, MIT]` agree.
- `ssh://git@host:2222/owner/repo` reads as `https://host/owner/repo`, without the port. This also works with an empty port or a bracketed IPv6 host. An SSH address with a port but no path no longer treats the port as a repository.
- `write` keeps a CITATION.cff's closing `...` marker and any comments that follow it.
- `write` updates a JSON value that changes type but not number, such as `1` to `true` or `1.0`. If a list also grows, unchanged entries keep their original spelling.
- `IV` reads as a generational suffix, so "Carberry, Josiah, IV" and "Josiah Carberry IV" keep `Carberry IV` as the family name.
- A CodeMeta person with a `name` and only `givenName` or `familyName` keeps the whole `name`. Check no longer reports `author-mismatch` against the full name, and write and init fill in the other part from the name, so `{"name": "Ada Lovelace", "givenName": "Ada"}` becomes given name `Ada` and family name `Lovelace`, not family name `Ada` ([check](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md)).
- Comma-separated display names from a package manifest round-trip through `.zenodo.json`, including generational suffixes. When two files use the same display name but split it differently, `author-mismatch` shows the name parts.
- Renaming an author by ORCID removes a stale CodeMeta display name when the updated name parts replace it. A missing dataset CodeMeta file points at the `dataset-codemeta` setting.
- A closed output pipe exits quietly with 141, including for help, version and usage errors. Other output write failures exit 3 without a traceback. Output to a stream the shell closed (`>&-`, `2>&-`) is dropped without changing the exit code. Ctrl-C during output does not retry the failed write ([exit codes](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#findings-and-exit-codes)).
- `write --diff` produces an applicable patch for files without a final newline, files with Unicode line separators and in-repo symlink targets. Preview and write both exit 3 on conflicting edits and indirect edits to the source. Write reports and `written_files` name a symlink's target, as the patch does ([write](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md)).
- `init` and CFF export respect which metadata files the project selects ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- `config` escapes terminal control characters while keeping the original TOML values. An invalid non-printable `dataset-license` is rejected. SARIF output escapes spaces and reserved URI characters in filenames. When run inside a Git repository, `lint --format sarif` uses absolute `file:` URIs for files outside it, such as `file:///tmp/record.json` ([output formats](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md)).
- An explicitly named lint path takes precedence over a symlink skipped during directory discovery. Diagnostic text escapes terminal control, line-separator and bidi-override characters in filenames while keeping joiners and non-breaking spaces. Citation lookups strip unsafe characters from provider text. Findings for symlinks skipped during a walk explain how to lint them. On Unix, SIGTERM exits 143 and removes staged files, as Ctrl-C removes them when interrupting a citation capture.
- `lint --files-from -` reports a closed stdin as an input error. A malformed path in an open list gets its own finding and does not stop the rest of the batch.
- Metadata nested too deeply to read is reported as [`unreadable`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#unreadable) instead of crashing the command.
- On Windows, output piped into a reader that stops early, such as `citesync rules | more`, now ends quietly with exit 141, as on Linux and macOS, instead of a traceback and exit 120.
- On Windows, `citesync lint` reports a directory named in a `--files-from` list as `cannot read: Is a directory`, not `Permission denied`.

## [0.9.0] - 2026-12-02

To upgrade from 0.8.0:

- `check` can fail on a codemeta.json that passed before: a value whose type its term's range rules out is now a `wrong-type` error, such as `"author": {"@type": "SoftwareSourceCode"}`. `ignore = ["wrong-type"]` turns it off ([rules](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#wrong-type)).
- `init` and `write` can split a one-string name differently, such as `Ana de Sousa Santos` with family name `de Sousa Santos`. Check the names `init` lists before you commit its files ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md#where-each-field-comes-from)).

### Added

- `check` and `lint` compare each codemeta.json value with its term's range, from codemeta-drift's export for the file's CodeMeta version. An object of a type outside the range, or a number or boolean where the range allows neither, is a [`wrong-type`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#wrong-type) error. Text where the range lists only objects, such as `"author": "Ada Lovelace"`, is a [`text-not-object`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#text-not-object) warning. Both are lenient, as schema.org's ranges are: an object with no `@type`, a Role, and values under another context pass ([check](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md)).
- `citesync lint` checks many `codemeta.json` files offline, with no source file or config: `unknown-term`, `foreign-term`, `wrong-type`, `text-not-object`, `role-dangling` and `unreadable`. It reads paths, directories or a `--files-from` list, and `--format jsonl` prints one object per file ([check](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#lint-many-files), [decision 0008](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/decisions/0008-lint-codemeta-offline.md)).

### Changed

- The playground, documentation, favicon and social card have a new look, with self-hosted fonts. The [roadmap](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/roadmap.md) lists what remains before 1.0.
- In a 3.0 or 3.1 codemeta.json, the keys of a type only CodeMeta 4.0 defines, such as `DefinedTerm`, are no longer checked as CodeMeta terms, so they no longer give `unknown-term`. The types now come from codemeta-drift's export for each version, not a list in citesync.
- The field mapping uses [codemeta-drift 0.11.0](https://github.com/simonvanlierde/codemeta-drift/releases/tag/v0.11.0), whose export adds each term's range, each context's types and each class's parents. Its mapping rows are the same as 0.10.0's.

### Fixed

- Every command exits 141, quietly, when the reader closes its output early, as `| head -1` does. It used to print `unexpected error: BrokenPipeError` and exit 120 or 3 ([exit codes](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#findings-and-exit-codes)).
- `check` reports a JSON file holding `NaN`, `Infinity` or `-Infinity` as `unreadable`. JSON doesn't allow them, but Python's parser read them as numbers.
- `check` reports a codemeta.json nested about 1,000 levels deep as `unreadable`. It used to stop with an unexpected `RecursionError`.
- `init`, `write` and `cite` split a one-string name by CRediT Matrix's shared name rules, version 4. They read `Family, Given` and `Family, Given, Jr.`, keeps a compound family name led by a particle together (`de Sousa Santos`), and reads `Júnior` as a suffix ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md#where-each-field-comes-from)).
- `check` reads a `.zenodo.json` creator written `Carberry, Josiah, Jr.` with the suffix in the family name. It used to report a false `author-mismatch` against a CITATION.cff with `name-suffix: Jr.`.
- The documentation header's theme toggle now hides the inactive sun or moon icon instead of stacking both.

## [0.8.0] - 2026-12-01

### Added

- `write` and `export` say when a file they write leaves out CodeMeta contribution roles, such as CRediT roles from CRediT Matrix. CITATION.cff, .zenodo.json and the citation exports have no field for them; codemeta.json keeps them ([decision 0005](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/decisions/0005-vocabulary-blind-roles.md)).

### Fixed

- `init` and `write` split a one-string name with its particles and suffix in the family name: `Antonie van Leeuwenhoek` gives family `van Leeuwenhoek`, and `Josiah Carberry Jr.` gives `Carberry Jr.`. The particles and suffixes are CRediT Matrix's, and the split is right for 98.4% of 2,000 real author names, up from 97.0%. Normalized family names agree for 92.0% of 12,628 filtered OpenAlex names with model-generated labels ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- An ORCID written as `orcid.org/0000-…`, without `https://`, is read as that ORCID. It used to be dropped as invalid.
- `cite arxiv:` takes given and family names from the preprint's DataCite record, so names such as "Johannes Diderik van der Waals" are split correctly. An author DataCite doesn't split falls back to the two-word rule ([cite](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/cite.md)).
- A YAML file with an invalid Unicode escape, such as a lone `\ud800` in CITATION.cff, is reported as unreadable. `write` used to stop with an unexpected `UnicodeEncodeError`.
- `cite` splits an arXiv author into given and family names only for a two-word name. Longer names stay whole, and so do two-word groups such as "ATLAS Collaboration", "Google Brain" and "Meta AI" ([cite](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/cite.md)).
- `cite` splits a DataCite "Family, Given" name only when the creator's `nameType` is `Personal`, so an organisation name with a comma stays whole.
- A `cite --save-responses` directory gets the permissions a new directory normally gets, not owner-only, and keeps a setgid parent's group bit.
- `check` reports a `codemeta:` key whose term the file's CodeMeta version doesn't define, such as `codemeta:softwareSuggestion`. Any `codemeta:` key used to pass.
- `check` points at the right line after a TOML value that spans lines, including arrays with strings that end in literal quotes. A last `["a"]` with no comma read as a table header, and a key inside a multi-line inline table counted as a key of the table around it.
- `write` no longer reports a `fill-missing` term as left out when the selected file is the source and already holds the value. When the source holds no value, the reason now says so.

## [0.7.0] - 2026-11-30

### Changed

- **Breaking:** Update scripts reading `rules --format json` to read the list from `.rules`. The list now sits inside the shared JSON envelope; `schema_version` stays 1 ([output](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md#config-init-explain-and-rules)).
- **Breaking:** Read usage errors from stdout when requesting JSON output. They now return an error report with exit code 2 and empty stderr ([exit codes](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#findings-and-exit-codes)). When several format options are given, the last recognized format before `--` decides.
- **Breaking:** Use full option names in scripts. Abbreviations such as `--jso` now return a usage error ([commands](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md)).
- The [documentation](https://simonvanlierde.com/citesync/docs/) uses Zensical with local search.
  Existing heading links still work, and the theme choice follows you between the docs and playground.
- `check` averaged 56.8 ± 1.5 ms versus 53.7 ± 3.5 ms in 0.6.0 (+6%, within the observed variation); median peak memory was 18.9 MiB versus 18.1 MiB. Measurements used the same repository files, Python 3.14 and one pinned CPU on a shared Linux host: 30 runs after three warm-ups, with five fresh processes for memory ([benchmark](https://github.com/simonvanlierde/citesync/blob/v0.10.0/.github/CONTRIBUTING.md#profile)).

### Added

- Import citations from [PHP Composer metadata](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#composer-import) with the CLI or the playground.
- Import citations from a [Maven POM](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#maven-import) with the CLI or the playground.
- The pre-commit hooks also run when `composer.json` or `pom.xml` changes.
- The refreshed CodeMeta mapping reads `license-url` from CITATION.cff when `license` is absent.
- `citesync config`, `init` and `explain` accept `--json`. Their reports include the active configuration, initialization results or rule details ([output](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md#config-init-explain-and-rules)).
- `rules --json` is an alias of `rules --format json` ([output](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md#config-init-explain-and-rules)).
- `--help` includes two JSON command examples.
- Opt in to [filling selected missing citation fields](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md#fill-missing-fields) from your metadata source. Preview additions with `citesync write --diff`.
- `citesync cite` prints a citation for a DOI, arXiv ID, GitHub repository or OpenAlex work ID in BibTeX, RIS or CSL-JSON, and in CFF or CodeMeta for software and datasets. `--save-responses` and `--replay` make a citation reproducible offline ([cite](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/cite.md)).
- The field mapping uses [codemeta-drift 0.10.0](https://github.com/simonvanlierde/codemeta-drift/releases/tag/v0.10.0), which adds rows for CFF preferred citations, Crossref works and arXiv entries. A codemeta.json author or contributor with a `name` but blank `givenName` and `familyName` is now read by that name, so `check` compares people it used to skip.

### Fixed

- A JSON metadata file with an invalid Unicode escape, such as a lone `\ud800`, is reported as unreadable. `export` used to stop with an unexpected `UnicodeEncodeError`, and `init` could copy the escape into CITATION.cff.

## [0.6.0] - 2026-11-16

### Added

- The [documentation website](https://simonvanlierde.com/citesync/docs/) includes installation, playground guides and reference pages beside the playground. Search the full documentation without leaving the website; guides remain readable without JavaScript.
- The playground's **Field lookup** searches the pinned CodeMeta mappings across six metadata formats, including fields those formats cannot represent ([playground](playground/README.md)).
- Shared website links show a social card with an example of package metadata converted to CITATION.cff.
- Opt-in [`required-fields`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/config.md#require-values-in-selected-files) checks report missing values in selected metadata files as `required-field-missing` errors. Missing files and values fail even when the source lacks the facts. Default omission handling and write behavior stay the same.
- `dataset-codemeta` and `dataset-license` (plus `--dataset-codemeta` and `--dataset-license`) write and check a dataset CodeMeta file (`@type: https://schema.org/Dataset`, defaulting to `dataset.codemeta.json`) for `sourceledger release --codemeta`, keeping code and dataset licences separate, including RO-Crate and Croissant checks and optional required-field checks ([configuration](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/config.md)).
- Documentation code examples have keyboard-accessible copy buttons and feedback when copying is blocked.
- The website publishes an [accessibility statement](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/accessibility.md), with keyboard instructions and testing limitations. Documentation links include page-specific social previews.

### Changed

- On the same v0.5.0 metadata, `check` averaged 59.2 ± 3.3 ms versus 55.9 ± 1.7 ms in 0.5.0 (about 6% higher). Both used Python 3.14.4 with JIT disabled on the same pinned CPU, with 30 runs after three warm-ups. Shared-host variation is comparable to the difference.
- The playground and documentation share a compact footer with a sun/moon theme toggle that remembers your choice.
- The playground and documentation use a shared green design with local IBM Plex Sans fonts. File actions sit above the preview; documentation search sits beside the article on desktop, with compact navigation on phones ([playground guide](playground/README.md)).

### Fixed

- Conversion problems that block playground exports are announced to assistive technology.
- Documentation omits author comments from guides, search results and share previews, and gives linked pages without headings a readable title.
- The CFF export guide saves previews to a separate file, avoiding shell truncation of an existing source. JSON output documentation includes the `@type` keyword used by dataset type findings.
- Both pre-commit hooks now recognize `dataset.codemeta.json`, including nested paths. For custom names, use `always_run: true` ([hook setup](README.md#usage)).
- CLI help and finding links open the on-site documentation.
- Dataset CodeMeta uses the full `https://schema.org/Dataset` resource type. `check` respects inline JSON-LD name overrides, and `write` repairs missing or incorrect types ([configuration](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/config.md)).
- Invalid dataset destination paths return a configuration error before filesystem access.
- Software citation exports no longer inherit a dataset's licence or other fields when the software source lacks them. [Dataset files](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#dataset-files) supply export values only when explicitly selected as the source.
- Choosing an output format stays selected while the preview updates.
- Documentation navigation preserves command names and marks the current guide or section. Reference tables scroll on narrow screens without splitting filenames; field lookup starts with a search prompt.
- Playground file selectors display their dropdown arrows under the website's Content Security Policy.

## [0.5.0] - 2026-11-10

To upgrade from 0.4.0:

- citesync needs Python 3.13 or newer, the git hooks included.
- A run that couldn't finish exits 3, not 2: a script that tests for 2 tests for 3. In `--json` output, `version` is now `schema_version`, and every report has `errors` ([output](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md)).
- `check` can fail on a codemeta.json that passed before: an unknown key is now an `unknown-term` error, and `typst.toml` keywords compare with their separators. `ignore = ["unknown-term"]` and `keywords-ignore-separators = true` keep the old behaviour ([configuration](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/config.md)).

### Added

- `check` reports a codemeta.json key that isn't a term of its CodeMeta version as an [`unknown-term`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#unknown-term) error, with the closest term or the version that has it, and one another declared context may define as a [`foreign-term`](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md#foreign-term) warning. The term lists come from codemeta-drift's export, for CodeMeta 3.0, 3.1 and 4.0 ([checks](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md)). A codemeta.json that passed before can now fail; `ignore = ["unknown-term"]` in the config turns the check off.
- The playground makes incomplete R DESCRIPTION, Julia Project.toml, Typst typst.toml and Quarto _extension.yml templates beside the Python, Rust and JavaScript ones ([playground](playground/README.md)).
- `check` compares `ro-crate-metadata.json` and `croissant.json`, as sourceledger's `release` writes them, with the source on every field, from codemeta-drift's new rows. It finds them at the repo root, or under `manifests`, `write` never changes them, and `init` takes nothing from them ([dataset files](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#dataset-files)).
- `citesync export --format ris` and `--format endnote` print a RIS or EndNote tagged record of type computer program, each tag where codemeta-drift's rows put it. List a `.ris` or `.enw` file under `exports` to keep it in step; the playground offers both ([citation exports](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/export.md)).
- `citesync export --format datacite` prints DataCite Metadata Schema 4.7 XML (`citation.datacite.xml`, resource type `Software`). List a `.datacite.xml` file under `exports` to have `write` keep it in step and `check` report it as `export-stale`. It needs a DOI, an author, a publisher and a release year, and says which source field to set when one is missing. The playground offers it when the record has all four ([citation exports](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/export.md)).

### Changed

- **Breaking:** exit codes and JSON reports follow one convention across the tools: 0 done, 1 an error finding, 2 a usage error, 3 citesync couldn't run (a bad config, a missing source file), 130 interrupted with Ctrl-C. A run that couldn't run exited 2 before, the same code as a mistyped option. The `--json` report names its version `schema_version`, not `version`, and has an `errors` list of `{message, help}` objects; a run that couldn't finish prints a report with only its errors instead of a line on stderr ([exit codes](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#findings-and-exit-codes), [JSON](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md#json)).
- **Breaking:** `typst.toml` and `_extension.yml` are read through their own rows in the field mapping, not Cargo's and npm's. `init` and `export` now take a Quarto extension's `title` as its name; `check` still doesn't compare it. `typst.toml` keywords are now compared with their separators (`big data` is not `big-data`), as other manifests' are; set `keywords-ignore-separators = true` to keep the old leniency ([plugin manifests](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#plugin-manifests)).
- The field mapping uses [codemeta-drift 0.8.0](https://github.com/simonvanlierde/codemeta-drift/releases/tag/v0.8.0), which adds rows for DataCite, typst.toml, Quarto extensions, RIS, EndNote, RO-Crate and Croissant among others, reads PKG-INFO's `Author` as a list, and mapping paths can now combine parts with `+` and filter on a member of a list.
- PKG-INFO, METADATA, R DESCRIPTION and Julia Project.toml files are read through codemeta-drift's own rows for those formats, not reshaped into PEP 621 or CodeMeta first. What each one gives is unchanged, and `check` findings on them now carry a line number ([formats](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#python-distribution-metadata)).
- The playground's input and output file lists are grouped under labelled headers, sorted by name and searchable, and **Names look right** closes the name split until the author names change ([playground](playground/README.md)).

### Fixed

- An empty `.git` folder, such as a stray `/tmp/.git`, no longer marks a repo root. Like git, citesync now needs a `.git` folder with `HEAD`, or a `.git` file. Before, a stray one moved the root, and GitHub and SARIF output gave paths relative to the wrong folder.
- `citesync init` and `export --format cff` name each manifest they skipped, such as a private package.json, and say how to read it. Before, its licence and keywords were left out without a word ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- A codemeta.json that holds its version as `softwareVersion` is checked against the source, and `write` updates it there. Before, its version was never compared.
- The `schema.jsonld` export writes `license` only as a URL: the SPDX page for a single licence id, or the URL the source gives. A `LicenseRef-` id, an expression such as `MIT OR Apache-2.0` and other text are left out instead of written as a made-up or non-URL value.
- A PKG-INFO or METADATA `Author` such as `Datadog, Inc.` is one author, not two: a company suffix stays with the name before it, and an `et al.` entry is dropped ([formats](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#python-distribution-metadata)).
- `init` reads the manifests the `manifests` setting lists, so a Quarto extension under `_extensions/<name>/` can give the new CITATION.cff ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- A codemeta.json with no `@context` is reported as having none, not as `@context None is not CodeMeta`.
- `write --diff -q` no longer prints the `would fix` count on stderr.

### Removed

- **Breaking:** Python 3.12 is no longer supported. citesync needs Python 3.13 or newer.

## [0.4.0] - 2026-11-01

### Added

- `citesync export --format apa|bibtex|csl-json|jsonld` prints a citation made from the source. List files under `exports` to have `write` keep them in step, `check` report a stale one, and the pre-commit hooks run when one changes ([citation exports](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/export.md)).
- `citesync export --format cff|codemeta|zenodo` prints the CITATION.cff, codemeta.json or .zenodo.json citesync would make from the source, without writing it ([citation files](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/export.md#citation-files)).
- APA 7 references and schema.org JSON-LD for websites, in the CLI and the [playground](https://simonvanlierde.com/citesync/).
- Check and update Typst `typst.toml` and Quarto `_extension.yml` plugin manifests, so a release moves their version with CITATION.cff; `init` reads them too ([plugin manifests](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#plugin-manifests)).

### Changed

- The field mapping uses [codemeta-drift 0.5.0](https://github.com/simonvanlierde/codemeta-drift/releases/tag/v0.5.0), with its schema 1.4 contract and rows for PKG-INFO, R DESCRIPTION, Julia and BibTeX. Its paths for the six formats citesync already read are unchanged.
- PKG-INFO and METADATA take the description from Summary only, not the README in Description or the body, and the repository from a Project-URL labelled source, repository, sourcecode or github before Home-page ([distribution metadata](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md)).
- BibTeX and CSL-JSON citation keys come from the title, such as `credit-matrix`, instead of `software`.
- BibTeX citations are biblatex-software `@software` entries with the version, licence, DOI, SWHID, abstract and keywords, named as codemeta-drift's bibtex rows name them. Plain BibTeX styles print them as `@misc` ([citation exports](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/export.md)).
- An R DESCRIPTION gives the citation name as `Package: Title`, as cffr and codemetar do, instead of the title alone ([R and Julia imports](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#r-and-julia-imports)).
- A Julia Project.toml no longer gives a description or licence: the format has neither field, so keys added by hand aren't read ([R and Julia imports](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md#r-and-julia-imports)).

### Fixed

- `citesync init` keeps every author when package.json is the source and codemeta.json or .zenodo.json lists more than one ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- `citesync write` names the file it can't write and why, such as one in a read-only folder, instead of reporting an unexpected error ([writing](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md)).
- An `author` list in package.json is reported as `unreadable` instead of being skipped without a finding ([checks](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md)).
- `citesync init` stops when the source named with `--source` or `source` is missing, instead of building CITATION.cff from another file ([init](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).

## [0.3.0] - 2026-11-01

### Added

- Generate citation files in the [browser playground](https://simonvanlierde.com/citesync/) from an existing metadata file or basic project details, with live previews, input detection and editable author names. Export CITATION.cff, CodeMeta, Zenodo metadata, BibTeX and CSL-JSON; Python, Rust and npm outputs are labelled as incomplete package templates ([guide](playground/README.md)).
- Import Python PKG-INFO/METADATA, R DESCRIPTION and Julia Project.toml/JuliaProject.toml in the CLI and playground without executing package code. Imported files remain read-only; unsupported or omitted values are reported ([supported files](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/formats.md)).
- Create a missing .zenodo.json with `citesync write` when `files` lists it. Set `zenodo-contributor-type` to supply a default for new contributors; existing types are preserved ([configuration](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/config.md), [writing](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md#create-citation-files)).
- Use the [contribution handoff guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/contributions.md) for linked CodeMeta people and roles from CRediT Matrix, and the [Pandoc guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/pandoc.md) for software citations from CSL-JSON or BibTeX.
- A [Matrix consumer check](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/contributions.md) runs the published Credit Matrix 0.10.0 CLI through citesync write/check, including linked roles, local identities and explicit Zenodo contributor types.

### Changed

- The field mapping uses [codemeta-drift 0.4.0](https://github.com/simonvanlierde/codemeta-drift/releases/tag/v0.4.0), with original crosswalk cells and its schema 1.3 contract. Field paths remain unchanged.
- The playground uses larger text for file previews, code snippets, hints and footer links.

### Fixed

- CodeMeta person identifiers that are not ORCIDs no longer overwrite ORCIDs in other files. Writes preserve these identifiers and refuse to remove a person if that would discard them. Both `id`/`@id` and `type`/`@type` spellings are supported ([contribution guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/contributions.md)).
- `citesync write` preserves a byte order mark at the start of CITATION.cff ([writing](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md)).

## [0.2.0] - 2026-10-30

To upgrade from 0.1.0:

- `citesync check` has five new error rules: `contributor-mismatch`, `date-mismatch`, `swhid-mismatch`, `zenodo-license-list` and `file-missing`. To turn any of them off for now, list it under `ignore` ([docs/rules.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md)).
- `codemeta-version` no longer defaults to 3.0. To keep checking codemeta.json's `@context` as before, set `codemeta-version = "3.0"`.
- Use citesync through its command line or the pre-commit hook. Its Python modules are internal and may change in any release.
- `write-manifests` takes only `version`, `author`, `contributor`, `license`, `codeRepository` and `keywords`, the fields a manifest holds. Take any other field off the list.
- The text output changed: each finding starts with `file:line:col` and has a `help:` line under it, a failing check ends with an `N fixable` line, and `citesync write` ends with `N fixed, M left in K files`. In GitHub output, each annotation ends with its `help:` line and the `::notice::` line gives write's new count, so scripts should read `--format json` instead ([docs/output.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md)).

### Added

- `citesync init` writes a CITATION.cff from codemeta.json, .zenodo.json and the package manifests when a repo has none. It passes `citesync check` when those files already agree, and `citesync write` fixes the rest ([docs/init.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/init.md)).
- Contributors are compared across codemeta.json, .zenodo.json and package.json, the same way as authors (`contributor-mismatch`).
- Release dates are compared across CITATION.cff, codemeta.json and .zenodo.json (`date-mismatch`).
- Software Heritage identifiers (SWHIDs) are compared across CITATION.cff, codemeta.json and .zenodo.json, and `citesync write` fixes them (`swhid-mismatch`, [docs/check.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#how-values-compare)).
- `version-behind-tag` warns when the source's version is older than the repo's newest git tag.
- `--format sarif` prints a SARIF log that GitHub code scanning can upload.
- `citesync write` creates codemeta.json when the `files` setting lists it and it doesn't exist yet.
- `citesync --help` lists the exit codes and where config is read from. `citesync` with no command prints the help.
- Two rules for repos where Zenodo reads CITATION.cff: `zenodo-license-list` and `zenodo-drops-field`.
- A keyword that differs from another file's only in hyphens, underscores or spaces is named as such, and `citesync write` gives it the source's spelling. `keywords-ignore-separators = true` treats such keywords as equal.
- A failing `citesync check` says how many findings `citesync write` would fix, and `citesync write` how many it fixed and left ([docs/check.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/check.md#findings-and-exit-codes)).
- `-v` names each manifest check left out, and why (`manifest-skipped`). `citesync config` prints the repo root in use.
- `--color auto|always|never` sets colour whatever `NO_COLOR` and `FORCE_COLOR` say, and `-V` is short for `--version`.
- Each finding on a key gives the key's line and column, so an editor or code scanning can jump to it ([docs/output.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/output.md)).
- A mistyped rule id, `--format` value or `write-manifests` field gets a "did you mean" suggestion. On Python before 3.14, option values get none.

### Changed

- **Breaking:** `codemeta-version` has no default. When it's unset, any CodeMeta version passes and `citesync write` leaves `@context` alone.
- **Breaking:** a file listed in the `files` setting that doesn't exist is a `file-missing` error. 0.1.0 skipped it.
- The field mapping comes from codemeta-drift 0.3.0, which adds contributors, release dates and SWHIDs.
- `citesync check` starts about a third faster.
- **Breaking:** `write-manifests = "all"` means the six manifest fields, and naming any other field is a config error.
- A keyword finding between citation files lists the missing and extra words, not both files' lists.
- A missing source file names the directory citesync looked in. Run outside any citation files, citesync uses the git root, and `--root` must be a directory.
- A bad `ignore` entry is named in the error, and an unquoted `codemeta-version = 3.0` says to write it as a string ([docs/config.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/config.md)).
- The warning about an unused `ignore` entry is quiet under `-q`.

### Fixed

- `citesync write` dropped an author's ORCID when the source renamed them and had no ORCID for them. It now leaves that file's authors for you to edit ([docs/write.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md#authors-and-contributors)).
- `citesync write` wrote a CITATION.cff entity (an author with only a name) to codemeta.json as a `Person`. It's now an `Organization`.
- `citesync write` reformatted the existing entries of a JSON author list when it added an author.
- `python -m citesync` failed with "No module named `citesync.__main__`".
- With `doi: ""` in CITATION.cff, the DOI under `identifiers` was ignored.
- codemeta.json entries written with `type` and `id` instead of `@type` and `@id` were ignored.
- A name in one string, such as codemeta.json `name`, written family name first (`Tu Youyou`, `屠呦呦`) was an `author-mismatch` against CITATION.cff's given and family names, and `citesync write` rewrote it.
- A title with an accent typed two different ways didn't match itself.
- `citesync write` folded an author's `name-particle` and `name-suffix` into `family-names` when it changed the given name.
- GitHub annotations didn't attach to their files when the root was a subdirectory of the git repo.
- codemeta.json keywords given as one string weren't split on full-width (`，`) or ideographic (`、`) commas.
- A manifest or .zenodo.json that starts with a byte order mark gave a confusing parser error.
- A file behind a symlink that points out of the repo was read, and `write` could change it. It's now `unreadable`.
- Control characters in a file could retitle the terminal or hide lines. They now print as `\xNN`.
- Printing non-ASCII text to a stdout that isn't UTF-8, such as a Windows pipe, crashed.
- Some inputs made `citesync check` run for minutes, such as an author string with a long run of spaces or a keyword list thousands long.
- A repository URL with whitespace before a trailing slash, such as `https://example.org/r /`, kept that whitespace when read.
- `citesync write` dropped the comments above a `---` line at the top of CITATION.cff.
- An author with an ORCID and no name was written to pyproject.toml, Cargo.toml or package.json as an empty entry, one more on each run. `citesync write` now leaves that list for a hand edit and says why.
- `citesync write` turned every line end of a file with both LF and CRLF line ends into CRLF, even when it changed nothing else. It now keeps the more common one ([docs/write.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/write.md#safety)).

## [0.1.0] - 2026-10-29

### Added

- `citesync check`: compares title/name, version, authors with ORCID, licence, DOI, repository URL, description and keywords across CITATION.cff, codemeta.json, .zenodo.json, pyproject.toml, Cargo.toml and package.json, with any of them as the source. Exit 0 when they agree, 1 on an error finding, 2 when citesync couldn't run (a bad config or option, a missing source file, an internal error).
- Each finding names its rule, such as `version-mismatch` or `keywords-not-subset`, and has a severity. `citesync rules` lists the rules and `citesync explain <rule>` describes one; [docs/rules.md](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md) has them all.
- A file citesync can't read or parse is an `unreadable` finding, with the parser's line and column when it gives them, and the other files are still checked against each other.
- Output as text, JSON (`--format json` or `--json`) or GitHub workflow annotations (`--format github`). Text is coloured on a terminal (`NO_COLOR` and `FORCE_COLOR` are honoured) and ends with a summary line; `--quiet` prints only errors. JSON is one document with a `version`, the tool, a summary and the findings, each with its rule, severity, help, a link to the rule's docs and its position when known. GitHub output ends with a notice that counts the findings. JSON always lists every finding, whatever `-q` or `-v` say.
- A JSON compatibility policy: a minor release may add rule ids and optional fields, so ignore what you don't know; removing or retyping a field bumps the report's `version`, in a major release.
- `citesync --version`.
- Without `--root`, citesync walks up from the current directory to the nearest directory with a citation file or a citesync config, stopping at the git root.
- A `role-dangling` warning for a CodeMeta `Role` in codemeta.json's `author` or `contributor` list, such as a CRediT role from credit-matrix, whose `schema:author` ORCID no listed person has. `write` keeps Roles as they are.
- A pre-commit hook, `citesync`, for prek or pre-commit. It runs `citesync check` when a commit changes a citation file, a package manifest or citesync's config, at any depth, and fails the commit on an error finding.
- A manual-stage hook, `citesync-write`, that runs `citesync write` when you ask for it.
- `ignore` in the config drops the findings of the rules it lists, and warns about an entry that matched nothing.
- `citesync config`, and config discovery from `citesync.toml`, `.citesync.toml`, pyproject.toml, Cargo.toml or package.json. Config keys are kebab-case, such as `codemeta-version`.
- The field mapping, vendored from codemeta-drift 0.1.0 with its JSON Schema.
- An author with only a name, such as an organization, compares as a family name in CITATION.cff, codemeta.json and .zenodo.json, and write keeps it.
- Keywords compare case-insensitively, as author names do, so `LCA` matches `lca`. Set `keywords-case-sensitive = true` in the config to compare them by case. codemeta.json may give them as one comma-separated string, as schema.org allows.
- Repository URLs compare by the repository they name: `http://www.github.com/Owner/Repo/tree/v1.0` matches `https://github.com/owner/repo`. Branch, tag and file pages count on GitHub, GitLab, Codeberg, Gitea and Bitbucket; paths ignore case on GitHub only. Findings show the URLs as written.
- A codemeta.json `identifier` given as a schema.org PropertyValue is read as a DOI when its `propertyID` is `DOI` or its `value` or `url` is a DOI. Other PropertyValues, such as a SWHID or a ROR id, are skipped.
- Versions compare as PEP 440 versions, so `v1.2.3` matches `1.2.3`, `1.0` matches `1.0.0` and `0.3.1-rc.1` matches `0.3.1rc1`. A version that isn't PEP 440, such as `unreleased`, must match exactly.
- `citesync write`: rewrites the citation files that disagree with the source, and the manifest fields listed in `write-manifests`, keeping comments, key order, formatting and CRLF line ends, and writing through symlinks. Fields a file leaves out stay out. A value a file can't hold without losing something is left for you, with the reason: a compound licence in .zenodo.json, an `AND` licence in CITATION.cff or codemeta.json, a version semver can't spell in Cargo.toml or package.json, a version that isn't PEP 440 in pyproject.toml, or a renamed author whose old entry holds an email or affiliation. It reports the findings left as `check` does, each saying what to do, and never writes an ignored finding or an unreadable file. Exit 0 when the files agree afterwards, 1 when an error finding remains, 2 when it couldn't run and wrote nothing.
- `citesync write --diff` prints the edits write would make as a unified diff and writes nothing. Exit 0 when there is nothing to change, 1 when there is or when a file can't be read (listed on stderr), as `ruff format --diff` does.

[Unreleased]: https://github.com/simonvanlierde/citesync/compare/v0.11.0...HEAD
[0.11.0]: https://github.com/simonvanlierde/citesync/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/simonvanlierde/citesync/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/simonvanlierde/citesync/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/simonvanlierde/citesync/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/simonvanlierde/citesync/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/simonvanlierde/citesync/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/simonvanlierde/citesync/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/simonvanlierde/citesync/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/simonvanlierde/citesync/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/simonvanlierde/citesync/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/simonvanlierde/citesync/releases/tag/v0.1.0
