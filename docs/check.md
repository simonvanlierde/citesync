# How `citesync check` works

`citesync check` compares eleven fields with one file, the source (CITATION.cff by default): title/name, version, authors and contributors with ORCID, licence, DOI, Software Heritage identifier (SWHID), repository URL, description, keywords and release date. When the source doesn't hold a field (pyproject.toml has no DOI), the other files that hold it must agree with each other.

To check metadata files on their own, with no source, see [Lint many files](#lint-many-files).

To compare an actual wheel and source distribution before publishing, follow the [release metadata check](release-metadata.md).

## Options

```sh
citesync check --source pyproject.toml  # pick another source file
citesync check --root path/to/repo      # check another directory
citesync check --format json            # or --json; also github and sarif, see output.md
citesync check -v                       # also list the fields not compared and the manifests left out
citesync check -q                       # only errors, no summary line
citesync check --color never            # or always; the default, auto, colours on a terminal
citesync rules                          # every rule and its severity; --json or --format json too
```

## Which files it reads

By default it reads every citation file present, and the package manifests and dataset files (`ro-crate-metadata.json`, `croissant.json`) at the repo root. It skips a pyproject.toml without `[build-system]`, a private package.json, and any field in pyproject's `dynamic` list. `-v` names each manifest it skipped and why ([`manifest-skipped`](rules.md#manifest-skipped)). It reads a Cargo workspace through `[workspace.package]`. [Configuration](config.md) changes the lists.

Run from a subdirectory, citesync walks up to the nearest directory with a citation file or a citesync config. It stops at the git root, so a submodule keeps its own files, and uses the git root when it found neither. File paths in findings are relative to that root. `citesync config` prints the root in use. `--root` must be a directory.

A file citesync can't read or parse is an [`unreadable`](rules.md#unreadable) finding. The other files are still checked against each other.

Every key in codemeta.json must be a term of the CodeMeta version its `@context` names, by the term list citesync vendors from codemeta-drift. A misspelt or unknown key is an [`unknown-term`](rules.md#unknown-term) error, such as `licence` for `license`, or `softwareSuggestions` in a 4.0 file. The same term check applies after the `codemeta:` prefix. A `schema:` key passes unchecked. Unknown keys another context may define, including keys with other prefixes, give a [`foreign-term`](rules.md#foreign-term) warning. citesync doesn't look inside a schema.org object such as a `PropertyValue`, and doesn't check a 2.0 file. A key repeated in several list items, such as `nick` on two authors, is one finding, at the first.

Each value must also fit its term's range, from the same export: `author` expects a Person or an Organization. An object whose `@type`, and every schema.org class above it, is outside the range is a [`wrong-type`](rules.md#wrong-type) error, such as `"author": {"@type": "SoftwareSourceCode"}`. So is a number or boolean where the range has no Number, Boolean or Text. Text where the range lists only objects, such as `"author": "Ada Lovelace"`, is a [`text-not-object`](rules.md#text-not-object) warning. schema.org treats ranges as guidelines, so these pass: an object with no `@type` or only an `@id`, a Role, a type with a prefix such as `ex:Robot`, a schema.org type the export names no parents for, such as `Corporation`, any object where the range has only datatypes, such as a Grant under 3.x `funding` (Text), a term with no range, and any value under another context. A key gets one finding, the error first.

## How values compare

citesync treats these spellings as equal:

- SPDX ids, SPDX URLs and Zenodo's lowercase ids. A licence list reads as `A OR B`.
- ORCID URLs and bare iDs.
- Zenodo's `"Family, Given"` and npm or Cargo `"Name <email>"`. CFF `name-particle` and `name-suffix` count as part of the family name. A name in one string, such as codemeta `name` or npm `author`, also matches given and family names written family name first, as in `Tu Youyou` or `屠呦呦`. Two split names must have the same parts.
- DOIs with or without `https://doi.org/`, and a DOI in a codemeta.json PropertyValue.
- SWHIDs by their core, `swh:1:<type>:<hash>`, in any case of the hash. Qualifiers after `;`, such as `;origin=...`, don't compare, since CFF 1.2.0 takes none: `write` spells a SWHID in CITATION.cff without them, and elsewhere keeps them with the hash in lower case, as Zenodo requires. CFF reads the `identifiers` entry of type `swh`, .zenodo.json the `related_identifiers` entry with scheme `swh` or with no scheme, and codemeta.json a SWHID in `identifier`, as a string or a PropertyValue beside the DOI.
- Repository URLs, read as npm's hosted-git-info reads them: with or without `git+`, `.git`, `http://` or `www.`, as npm shorthands (`github:owner/repo`) or SSH remotes. A branch, tag or file page on GitHub, GitLab, Codeberg, Gitea or Bitbucket names its repository, as in `…/tree/v1.0`. Host names, and GitHub paths, compare in any case.
- PEP 621 url labels, normalised as packaging does (`Source Code`, `homepage`).
- PEP 440 versions: `v1.2.3` = `1.2.3`, `1.0` = `1.0.0`, `0.3.1-rc.1` = `0.3.1rc1`, `1.0.0-dev.1` = `1.0.0.dev1`. A version that isn't PEP 440 (`unreleased`) must match exactly.

Names and keywords compare case-insensitively. Titles and descriptions compare as written. All of them compare with whitespace collapsed and Unicode in NFC. Findings show each file's own spelling. Two config keys change how keywords compare:

- `keywords-case-sensitive = true` compares keywords by case too.
- `keywords-ignore-separators = true` treats `big-data`, `big_data` and `big data` as equal. Without it, the finding names such a keyword as a near miss, and write gives it the source's spelling.

A [dataset file](formats.md#dataset-files) is compared like a citation file, on every field it holds.
When `dataset-license` is configured, dataset CodeMeta, RO-Crate and Croissant use that licence instead of the software source's. Manifests are compared on version, authors' names (and npm contributors' names), licence, repository URL and keywords. They aren't compared on name or description. npm's and Quarto's one `author` is compared with the first author, and an `author` list there, in package.json or a Quarto `_extension.yml`, makes the file `unreadable`.

## Findings and exit codes

Each finding is a line, `file:line:column: severity[rule] field: message`, with a `help:` line under it that says what to do. The line and column point at the key the finding is about; a finding with no such key, such as a file citesync can't read at all, names the file alone. A line after the findings counts them. When check fails, a last line counts the errors `citesync write` would fix:

```text
.zenodo.json:2:1: error[unreadable] Expecting property name enclosed in double quotes
  help: Fix the file so its parser accepts it.
codemeta.json:3:3: error[version-mismatch] version: '2.0.0', CITATION.cff has '1.0.0'
  help: Make the file agree with the source, or the other way round if the source is wrong.
2 errors, 0 warnings in 3 files
1 fixable with `citesync write`
```

A keyword finding between citation files names the words that are missing and extra, not both lists.

On a terminal the severity is in colour. `NO_COLOR` turns colour off. `FORCE_COLOR` turns it on anywhere, and `FORCE_COLOR=0` or `false` turns it off. `NO_COLOR` wins. `--color always` or `never` wins over both.

A config error names the bad entry first and suggests the closest valid one. An `ignore` entry that matched no finding prints a warning to stderr, unless you pass `-q`.

`citesync rules` lists every rule id and its severity. [rules.md](rules.md) says how to fix each one.

| Exit | When |
| ---: | --- |
| 0 | no error finding: warnings and info don't fail a run |
| 1 | an error finding, an unreadable file included |
| 2 | usage error: an unknown command or option, an option that doesn't go with another, or an unknown rule for `explain`. stdout is empty; stderr prints the usage and says why, or with `--json` stdout holds the report |
| 3 | citesync couldn't run: a bad config, a missing source file, a file it can't write, or an internal error. stdout is empty and stderr says why, or with `--json` the report holds the error. A missing source names the root it looked in |
| 130 | interrupted with Ctrl-C. Files `write` moved into place before stay written. The command then ends by SIGINT, as Ctrl-C does, so a shell loop around it stops too |
| 141 | the reader of the output closed it early, as `head -1` does. Nothing is printed to stderr. A shell gives the same status to a command killed by SIGPIPE |

The JSON, GitHub and SARIF formats are in [output.md](output.md).

## Require selected fields

Set [`required-fields`](config.md#require-values-in-selected-files) to fail check when selected files omit values.
The check uses CodeMeta terms and the pinned format mapping. It reports missing values even when the source also lacks them.
By default, check allows omissions and write preserves them.
Set [`fill-missing`](write.md#fill-missing-fields) to let write copy selected missing values from the source.

## Lint many files

`citesync lint` checks each [supported metadata file](formats.md) on its own, offline. It uses no source file or config and doesn't compare files. It checks what citesync can read, not the full schema of each format. Use `check` to verify generated exports against a source.

All formats can report [`unreadable`](rules.md#unreadable), with a line and column when the parser gives them. Importers can also warn about [`metadata-omitted`](rules.md#metadata-omitted). CodeMeta files get the same vocabulary and Role rules as `check`: `unknown-term`, `foreign-term`, `wrong-type`, `text-not-object` and `role-dangling`. A CodeMeta 2.0 file is read, but its terms aren't checked.

```sh
citesync lint                            # supported metadata files under .
citesync lint CITATION.cff pyproject.toml
citesync lint corpus/ extra/1234.json     # search corpus/ and read 1234.json as CodeMeta
find corpus -name 'record-*.json' | citesync lint --files-from -
citesync lint corpus --format jsonl       # one JSON object per file, as it goes
```

Directory searches use the filenames in the [supported files list](formats.md), including `dataset.codemeta.json`. They skip generated exports, other filenames and hidden directories. An explicitly named file uses its recognized format, or CodeMeta if its name isn't recognized. If a CodeMeta corpus uses a name reserved for another format, lint a copy with a different filename.

The directory search doesn't follow symlinks. It reports links with supported metadata filenames as `unreadable` and skips other links. To lint the file a symlink points to, name the symlink on its own or before the directory that contains it. A path named twice is linted once.

`--files-from FILE` reads one path per line, including paths with spaces. Use `-` to read stdin. Lines may end in `\r\n`, and lint skips only empty lines. An empty list with no other paths lints nothing. When lint finds no file, it says so on stderr and exits 0.

One bad file doesn't stop the batch. A directory lint can't list or a file it can't read gets an `unreadable` finding. A filename that isn't valid UTF-8 is printed with `\xNN` escapes.

`--format` takes `text`, `json`, `github`, `sarif` or `jsonl`, and `--json` works too. `--color` acts as in `check`. `-q` hides warnings and the summary in text, GitHub and SARIF output. JSON and JSONL keep all findings. The exit codes are the same as in `check`: 0 for no error finding, 1 for an error finding, 2 for a usage error, 3 when lint can't run, such as with an unreadable `--files-from` list. With `jsonl`, each line is `{"file": "...", "findings": [...]}`, and the findings are the objects of the [JSON format](output.md#json). It has no summary line: the exit code says whether any error was found, and a run that can't finish prints its error on stderr as text. `github` and `sarif` give each path relative to the git repository, as code scanning expects. With `sarif` and more than 5,000 results, lint prints a note on stderr, unless `-q`. GitHub code scanning shows only the top 5,000 results of a run by severity, and refuses a run with more than 25,000.

`just bench-lint` times a generated corpus of 10,000 files, then one file. The [decision](decisions/0008-lint-codemeta-offline.md) gives the budget: 3 s for the corpus and 70 ms for one file, on one core, and the reasons for the design. On an idle Linux machine, with the type rules, the corpus took 0.81 s and one file 63 ms (means of 5 and 30 runs).
