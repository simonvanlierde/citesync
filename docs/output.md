# JSON output

Every command takes `--json` and then prints one JSON document on stdout. Each
document has `schema_version`, which is 1. `--json` doesn't change the
[exit codes](check.md#findings-and-exit-codes). `lint-url` and `generate` always
print JSON.

Accept unknown keys and rule IDs: new versions can add them.

## Check and write

`citesync check --json` prints the plan:

```json
{
  "schema_version": 1,
  "source": "CITATION.cff",
  "authored": [
    {
      "path": "pyproject.toml",
      "rule": "version-mismatch",
      "term": "version",
      "message": "version differs from CITATION.cff: expected '1.2.0', found '1.1.0'"
    }
  ],
  "managed": [],
  "edits": []
}
```

- `source` is the authority citesync used.
- `authored` holds findings for the files you maintain. `term` is the CodeMeta term
  that differs, or `null`.
- `managed` holds `export-stale` findings.
- `edits` lists what `write` would do: `path`, `kind` (`create` or `replace`) and
  `bytes`, the new content as an array of byte values.

`citesync write --json` adds `apply`. It lists the paths written in `applied`, the
paths not written in `pending`, and the failure in `error`, or `null`:

```json
{"applied": ["codemeta.json"], "pending": [], "error": null}
```

`write --dry-run --json` prints the plan without `apply`.

## Lint

`citesync lint --json` and `citesync lint-url` print a lint report:

```json
{
  "schema_version": 1,
  "tool": { "name": "citesync", "version": "0.11.0" },
  "summary": { "files": 1, "errors": 1, "warnings": 0, "info": 0 },
  "findings": [
    {
      "file": "record.json",
      "term": "nick",
      "rule": "unknown-term",
      "message": "not a CodeMeta 3.0 term",
      "severity": "error",
      "help": "Fix the spelling, or declare the context the term comes from in `@context`.",
      "url": "https://simonvanlierde.com/citesync/docs/rules/#unknown-term",
      "line": null,
      "column": null
    }
  ],
  "errors": []
}
```

The HTTP API's lint endpoints return the same report. In a large hosted report, `lint-url` included,
`summary.omitted` counts the [findings left out](api.md#endpoints). `citesync lint --format
jsonl` prints one line per file instead, and `--format sarif` a SARIF 2.1.0 log. `line` and `column` are
one-based, or `null` when citesync has no location.

## Other commands

- `citesync rules --json` adds `rules`: a list of `rule`, `severity`, `summary` and
  `url`.
- `citesync export --json` prints `format` and `text`, the citation itself.
- `citesync generate FILE` prints `files` (citation files by name), `templates`
  (package manifest templates, when the record is simple enough), `notes`,
  `template_notes`, `findings` and `review` (how one-string names were split). Add
  `--archive` for `zip`, a base64 ZIP of the files.
- `citesync cite --json` adds `input`, `work`, `selected`, `citation`, `notes` and
  `provenance`. The [citation guide](cite.md#inspect-authors-and-references)
  describes them.

## Errors

When a command can't run (exit 2 or 3), `--json` prints an error report on stdout
and nothing on stderr:

```json
{
  "schema_version": 1,
  "tool": { "name": "citesync", "version": "0.11.0" },
  "error": "authority \"nope.cff\" is missing",
  "errors": [{ "message": "authority \"nope.cff\" is missing", "help": null }]
}
```
