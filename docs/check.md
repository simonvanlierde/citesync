# How `citesync check` works

`citesync check` compares the metadata files in a project with one source file,
the authority. It reads [`citesync.toml`](config.md) for the source and the managed
outputs. It never changes a file. Use [`citesync write`](write.md) to regenerate
managed outputs.

Use [`citesync lint`](#lint-many-files) to check files on their own, without a
source or config.

## Options

| Option | Use |
| --- | --- |
| `--source PATH` | Compare against this project-relative file instead of the configured source. |
| `--root DIR` | Use this directory as the project root. A symlink in `DIR` is followed. |
| `--cargo-workspace PATH` | Read inherited Cargo fields from this workspace manifest. |
| `--migrate-codemeta` | Allow a managed CodeMeta 4.0 file to be planned as 3.0. |
| `--json` | Print a [JSON report](output.md#check-and-write). |

The [configuration guide](config.md) explains how citesync finds the root, picks the
source (`CITATION.cff` when there is one) and decides which files to read.

## How values compare

Each file that is not the source or a managed output is compared field by field.
A field is compared only when both files have a value. An omitted value is never
a finding.

| Field | Compared as |
| --- | --- |
| Title and description | Exact text, except that repeated spaces and line breaks count as one space. Skipped when either file is a package manifest. |
| Version | Equivalent spellings match, such as `v1.2.3` and `1.2.3`. |
| Licence and DOI | Case is ignored. |
| Software Heritage ID | The core identifier. Qualifiers after `;` are ignored. |
| Repository | SSH, `.git` and trailing-slash forms match the HTTPS URL. Case counts, and a branch or file URL doesn't match. |
| Release date | The date. A time after it is ignored. |
| Keywords | As a set: order doesn't matter, case does. |
| Authors and contributors | Same number of people, in the same order. |

Two people match when their names match. A full name matches split given and family
names in either order. When both files split the name, both parts must match.
Case is ignored. If both files give an ORCID, it must match too. A package.json has
one author, so citesync compares it with the first author of the source.

## Findings and exit codes

Each text finding names the file, the rule and the problem. A field rule's message gives the source's value, then the file's:

```text
"pyproject.toml": version-mismatch: "version differs from CITATION.cff: expected '1.2.0', found '1.1.0'"
```

| Rule | Meaning |
| --- | --- |
| `name-mismatch`, `version-mismatch` and the other [field rules](rules.md) | A field differs from the source. The JSON report names the field in `term`. |
| `unreadable` | citesync couldn't parse the file. The message says why. |
| [`export-stale`](rules.md#export-stale) | A managed output is missing or differs from what the source gives. |

Fix a field mismatch by hand, in whichever file is wrong. Run `citesync write` to
fix `export-stale`.

| Exit | When |
| ---: | --- |
| 0 | No findings. |
| 1 | At least one finding. |
| 2 | Invalid command-line arguments. |
| 3 | citesync couldn't run, for example because of a bad config, a missing or unreadable source, more than one possible source and no CITATION.cff, or a failed write. A bug in citesync also exits 3, with `error: internal error` and a request to report it. |

For exit 2 or 3, text mode prints the error on stderr. With `--json`, the
[error report](output.md#errors) goes to stdout. When the reader of stdout stops
early, as `head` does, citesync exits 3 without a message.

## Lint many files

`citesync lint` checks the files you name, without a source or config. It reads the
filename to pick the format. A JSON file with any other name is read as CodeMeta.

```sh
citesync lint CITATION.cff codemeta.json pyproject.toml
```

| File | What lint checks |
| --- | --- |
| CITATION.cff | CFF 1.2.0 structure and values. |
| codemeta.json and other JSON | CodeMeta 2.0, 3.0, 3.1 and 4.0 keys, value types and roles. 2.0 terms are not checked. |
| Cargo.toml, pyproject.toml | TOML syntax. |
| .zenodo.json, package.json | That citesync can read the metadata. |
| PKG-INFO, METADATA | That citesync can read the metadata, and whether it leaves out the licence. |
| DESCRIPTION | That citesync can read the metadata, and which values it leaves out. |
| pom.xml, Project.toml, composer.json, _extension.yml | That citesync can read the metadata. |

A text finding names the file, the rule, the key when there is one, and the problem:

```text
"codemeta.json": unknown-term: "author.nick": "not a CodeMeta 3.0 term"
```

Name each file: lint doesn't search directories. It exits 1 if any file has a
finding, including a warning, and 3 if a file can't be opened. See the
[rules](rules.md) for each finding and [lint output](output.md#lint) for the JSON
report, which `--format json` also prints. `--format jsonl` prints one `{"file", "findings"}` line per file, and
`--format sarif` prints SARIF 2.1.0 for code scanning, as the HTTP API's
`POST /validate` does.

### Lint over HTTP

To lint a published record, pass its URL to `citesync lint-url`. citesync sends
it to the [HTTP API](api.md), which answers with the same report as
`citesync lint --json`:

```sh
citesync lint-url 'https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
```

Use `--filename` to pick the format when the URL has no supported filename.
