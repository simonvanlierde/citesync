# How `citesync check` works

`citesync check` compares citation files, package manifests and dataset metadata with a source file (CITATION.cff by default). If the source lacks a value, the other files that hold it must agree. See the [rules](rules.md) for what each check compares.

Use [`citesync lint`](#lint-many-files) to check metadata files without comparing them, or the [release metadata guide](release-metadata.md) to check a built wheel and source distribution.

## Options

| Option | Use |
| --- | --- |
| `--source pyproject.toml` | Compare against a different source. |
| `--dataset-codemeta dataset.json` | Read a different dataset CodeMeta file. |
| `--dataset-license CC-BY-4.0` | Compare datasets against a separate licence. |
| `--credit-review review.json` | Compare selected software citation files with an approved release credit record. |
| `--root path/to/repo` | Use an existing directory as the root. |
| `--format json`, `github` or `sarif` | Produce a [machine-readable report](output.md). |
| `--json` | Same as `--format json`. |
| `-v` | Show skipped fields and manifests. |
| `-q` | Show only errors in text output, without a summary. |
| `--color always` or `never` | Override the default terminal detection. |

## Check approved release credit

Pass the approved credit snapshot for the release you are checking. The release workflow chooses
that snapshot. citesync compares it with the files but does not verify who approved it, decide
authorship or write any changes.

```sh
citesync check --credit-review review.json --json
```

The path is relative to the working directory, even with `--root`. The JSON uses this format:

```json
{
  "schema_version": 1,
  "version": "1.2.3",
  "authors": [{"name": "Ada Example"}],
  "acknowledged": [{"name": "Kim Example"}]
}
```

Use a nonempty version and list authors in their approved order. Use an empty array if no
contributors are acknowledged. A person can also have an `orcid` (bare or URL). Use each identity
once across the two lists. An ORCID match still requires the name to agree.

The review checks the software `CITATION.cff`, `codemeta.json` and `.zenodo.json` selected by the normal check. It requires at least one of those files and does not check live Zenodo records. Version, author order, and unexpected, misclassified or unreadable credit entries are errors. An absent approved ORCID or contributor is a warning if the format can hold it. CFF has no contributor list, so it reports that limitation as info, visible with `--verbose` or `--json`. The review compares people, not role labels or contributor types.

## Which files it reads

Without [configuration](config.md), check reads the citation files, [automatically discovered manifests](formats.md) and dataset files at the repository root. It skips a pyproject.toml without `[build-system]`, a private package.json and fields that pyproject.toml lists as `dynamic`. Use `-v` to see skipped manifests. Explicitly listing a manifest under `manifests` checks it even if it is private.

From a subdirectory, citesync looks up to the nearest directory with a citation file or configuration. If it finds neither, it uses the git root or, outside git, the starting directory. Run `citesync config` to see the selected root. Paths in findings are relative to that root.

An unreadable file produces an [`unreadable`](rules.md#unreadable) error. Check still compares the readable files. It also checks CodeMeta keys and value types offline. See [`unknown-term`](rules.md#unknown-term), [`foreign-term`](rules.md#foreign-term), [`wrong-type`](rules.md#wrong-type), [`text-not-object`](rules.md#text-not-object), [`role-dangling`](rules.md#role-dangling) and [`context-prefix-mismatch`](rules.md#context-prefix-mismatch).

## How values compare

Equivalent spellings do not cause findings. For example, SPDX identifiers match their URLs, bare ORCIDs and DOIs match their resolver URLs, and `v1.2.3` matches `1.2.3`. Repository URLs match their npm shorthands and SSH forms. On GitHub, GitLab, Codeberg, Gitea and Bitbucket a branch, tag or file URL names its repository. Software Heritage identifiers compare by their core, without qualifiers. Names and keywords ignore case by default. Titles and descriptions do not.

Citation files must agree on author and contributor order. A full name can match split given and family names in either order. When both files split the name, the parts must agree. A CodeMeta person with a `name` and only `givenName` or `familyName` takes the other part from the whole words of `name` around it, and otherwise keeps `name` as written. Two files that give different given names for the same full name disagree. See [how CFF creation handles partial names](init.md#where-each-field-comes-from). If both files give an ORCID, it must agree too. A single author in npm or Quarto is compared with the first author. An author list in either of those files is unreadable. See [`author-mismatch`](rules.md#author-mismatch) and [`contributor-mismatch`](rules.md#contributor-mismatch).

Manifests compare version, names of authors and supported contributors, licence, repository URL and keywords. Manifest keywords can be a [subset](rules.md#keywords-not-subset) of citation keywords. Dataset files compare like citation files, using the configured [dataset licence](datasets.md) when set.

## Findings and exit codes

A text finding names the file, the location when known, the [rule](rules.md) and what to do next.

```text
codemeta.json:3:3: error[version-mismatch] version: '2.0.0', CITATION.cff has '1.0.0'
  help: Make the file agree with the source, or the other way round if the source is wrong.
1 error, 0 warnings in 2 files
1 fixable with `citesync write`
```

Text findings use colour on a terminal unless an override applies. See [terminal output](accessibility.md#use-the-command-line) for which override takes precedence.

| Exit | When |
| ---: | --- |
| 0 | No error findings. Warnings and info do not fail a run. |
| 1 | At least one error finding, including an unreadable file. |
| 2 | Usage error, including an invalid command, option name or option value. |
| 3 | Could not run, for example because of a bad config, missing source file, failed write, conflicting edits to one file (`write`) or internal error. |
| 130 | Interrupted with Ctrl-C. Files already moved into place by `write` stay written. |
| 141 | The reader closed the output early, for example with `head`. There is no broken-pipe diagnostic. |
| 143 | SIGTERM (non-Windows). Temporary files are cleaned up. Files already moved into place by `write` stay written. |

For exit 2 or 3, text mode explains the error on stderr. In JSON mode, read the [error report](output.md#json) from stdout. If stdout fails, citesync reports the failure on stderr and the output may be incomplete.

## Require selected fields

By default, check allows omissions. Set [`required-fields`](config.md#require-values-in-selected-files) to report missing or empty values even if the source does not supply them. Use [`fill-missing`](write.md#fill-missing-fields) to let write copy selected missing values.

## Lint many files

`citesync lint` checks [supported metadata files](formats.md) offline, without a source or config. It checks what citesync can read, without validating the full schema of each format. CodeMeta also gets key, type and role checks. CodeMeta 2.0 files are read but their terms are not checked. A JSON-LD file with no CodeMeta context but an inline `@vocab` of schema.org, as some catalogues publish, reads as CodeMeta 4.0 with a [`context-not-codemeta`](rules.md#context-not-codemeta) warning. Inline contexts that bind `codemeta` or `schema` to the wrong IRI or disable the prefix get [`context-prefix-mismatch`](rules.md#context-prefix-mismatch). Use `check` to verify generated exports against a source.

```sh
citesync lint                            # supported metadata files under .
citesync lint CITATION.cff pyproject.toml
citesync lint corpus/ extra/1234.json     # search corpus/ and read 1234.json as CodeMeta
find corpus -name 'record-*.json' | citesync lint --files-from -
citesync lint corpus --format jsonl
```

Directory searches use supported filenames, including `dataset.codemeta.json`. They skip generated exports, other filenames, hidden directories, `node_modules` and directories with a `pyvenv.cfg` file. You can still lint individual files in those directories by naming them, or name `node_modules` to search it. Explicit files with unrecognized names read as CodeMeta. If a CodeMeta file uses a filename reserved for another format, lint a copy with a different name.

Directory searches don’t follow symlinks. A walked symlink with a supported filename is `unreadable` unless you name it on the command line. In that case, lint reads its target at that operand, even if a directory walk reaches it first.

Keep the paths together on the command line. Pass options before or after the path list.

`--files-from FILE` reads one path per line. Use `-` to read stdin. Spaces are part of the name, lines may end in LF or CRLF, and empty lines are skipped. Lint reports each path once. If a listing names a symlink after a directory walk has reported it, lint won't process it again. An empty list with no other paths checks nothing.

An [unreadable file](rules.md#unreadable) does not stop the batch. Parser errors can include a line and column, and importers can warn about [omitted metadata](rules.md#metadata-omitted). When no files are found, lint exits 0 and prints a warning unless you pass `-q`.

Lint uses the [same exit codes](#findings-and-exit-codes) and [report formats](output.md) as check, plus [JSON Lines](output.md#json-lines) for large batches. JSON and JSON Lines keep warnings even with `-q`. A run that cannot finish, for example because its `--files-from` list cannot be read, exits 3. In JSON Lines mode, that error goes to stderr as text.

Run `just bench-lint` to time a 10,000-file CodeMeta corpus and a single file against the [performance budget](decisions/0008-lint-codemeta-offline.md).

### Lint over HTTP

To lint a published record without installing citesync, send its URL to the lint API. It answers with the report `citesync lint --format json` prints:

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
```

URL-encode the record URL, as `--data-urlencode` does. Pass `filename` to select a format when the URL has no supported filename. Use `POST` to lint a file without a URL. For CodeMeta, send `application/json` and omit `filename`. The API takes records up to 100 kB; lint larger ones with the CLI. Web pages on any site may call it. The [API README](https://github.com/simonvanlierde/citesync/blob/main/api/README.md) lists the endpoints, limits and errors, and `https://simonvanlierde.com/citesync/api/v1/openapi.json` describes them.
