# Output formats

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

`check`, `lint` and `write` print text by default. Choose a format with
`--format`. Format changes do not change [exit codes](check.md#findings-and-exit-codes).

## JSON

`--format json` prints one document:

```json
{
  "schema_version": 1,
  "tool": { "name": "citesync", "version": "0.10.0" },
  "summary": { "files": 3, "errors": 1, "warnings": 0, "info": 0 },
  "findings": [
    {
      "rule": "version-mismatch",
      "severity": "error",
      "file": "codemeta.json",
      "term": "version",
      "message": "'2.0.0', CITATION.cff has '1.0.0'",
      "help": "Make the file agree with the source, or the other way round if the source is wrong.",
      "url": "https://simonvanlierde.com/citesync/docs/rules/#version-mismatch",
      "line": 3,
      "column": 3
    }
  ],
  "errors": []
}
```

A finished run can contain error findings and still have an empty `errors`
array. If citesync cannot finish (exit 2 or 3), the error report contains only
`schema_version`, `tool` and `errors`. Each error has a `message` and a
`help` string or `null`. For a usage error, the last supported format option
before a standalone `--` determines whether citesync prints JSON.

Ctrl-C before output starts gives the same error report with the message
`interrupted` and exit status 130 as seen by the shell. If stdout fails or
Ctrl-C interrupts the transfer, a report already started may be incomplete.
citesync does not append another JSON object. It reports the failure on stderr if available,
except that a closed pipe exits quietly.

`citesync write --json` adds `written_files`, a list of repo-relative paths, and `fixed`, the number
of findings it fixed. For an in-repo symlink, `written_files` names its target, as the patch does. These fields are present with `--quiet` and when some findings remain.
If nothing changed, the values are `[]` and `0`.

### config, init, explain and rules

These, and `cite`, add command-specific keys beside `schema_version`, `tool` and `errors`:

- `citesync config --json` adds `root`, `origin` (the file the settings came from, or `defaults`) and `config`: every setting under its config key, `null` where unset, and `required-fields` and `fill-missing` as objects from file to terms.
- `citesync init --json` writes CITATION.cff as usual and adds `written`, `skipped` (`term` and `reason` for each term left out; `roles` for CodeMeta contribution roles), `name_splits` (`name`, `given`, `family`) and `notes`. It takes no `--diff`.
- `citesync explain <rule> --json` adds `rule`: `rule`, `severity`, `summary`, `details`, `help` and `url`. An unknown rule is a usage error.
- `citesync rules --json` adds `rules`: a list of `rule`, `severity`, `summary` and `url`, one per rule.
- `citesync cite --json` adds `input`, `work`, `selected` (`main` or `preferred`), `citation` (`format` and `text`), `notes` and `provenance`, plus `openalex` with `--openalex` and a portable `capture` with `--capture`. The [citation lookup guide](cite.md#inspect-authors-and-references) describes them.

Three commands always print JSON without `--json`:

- `citesync lint-url URL` returns the `lint --format json` report. Use `--filename` to override the format inferred from the URL.
- `citesync generate REQUEST` returns the HTTP API's generation result, including files, notes and name review when applicable.
- `citesync lookup QUERY` returns the mapping pin and matching field paths.

Generate and lookup successes have no report envelope. All three commands use the versioned error envelope if they cannot run.

`export` prints the citation itself, so it has no `--json`.

Each finding uses the file's path and a one-based `line` and `column`.
Columns count characters, not bytes. `file` is null for a repo-wide finding.
`line` and `column` are null when there is no location. A finding about an
author list points to the list's key. If the key is missing, citesync uses
the enclosing table or object when possible.

`term` is a CodeMeta term, `@context` or `@type`. For an unknown or foreign
term, it is the key path, such as `author.nick`. It can be null for whole-file
findings. `-q` and `-v` do not filter JSON findings.

The installed package includes the [JSON Schema](https://github.com/simonvanlierde/citesync/blob/v0.10.0/src/citesync/output.schema.json)
as `citesync/output.schema.json`; read it with `importlib.resources.files("citesync") / "output.schema.json"`.
Accept unknown rule IDs and optional fields. Removing or retyping a field
increments `schema_version`.

## GitHub

`--format github` prints workflow annotations titled `citesync <rule>`, with
locations when available. It ends with a notice giving the totals, unless you
pass `-q`.

## JSON Lines

`citesync lint --format jsonl` prints one object per file as it goes. Each
object has `file` and `findings`. Validate each object against
`#/$defs/jsonl_record` in the shipped schema. There is no summary object.
With `--files-from -`, lint prints results while stdin is still open.
It doesn't retain previous findings, but it remembers each path to avoid
duplicates and sorts the entries in each directory it walks.

## SARIF

`--format sarif` writes a SARIF 2.1.0 log for code scanning. It omits findings
without a file. Use `-v` to include info findings as SARIF notes, or `-q` for
errors only. Artifact locations use URI escaping. Inside the git repository they are
relative to its root, and outside any repository they are relative to the working directory.
For other files, `lint` uses absolute `file:` URIs.

```sh
citesync check --format sarif > citesync.sarif
```

Exit 1 means the command found errors but produced a report. Exit 2 or 3 means
the report is missing or incomplete. Upload a completed log
using the `sarif_file` input of `github/codeql-action/upload-sarif`.
The job needs `security-events: write`. See the
[Scorecard workflow](../.github/workflows/scorecard.yml) for an upload example.
