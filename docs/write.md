# How `citesync write` works

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

Preview changes before editing files:

```sh
citesync write --diff
```

The preview writes nothing. It exits 1 if it would change a file or if a file
is unreadable. Review the diff, then run `citesync write` to apply the changes
it can make. If you used `--source` to check a different file, use the same
option for preview and write.

The patch, the `wrote` lines and `written_files` name the target of an in-repo symlink and leave the link alone.
Preview and write exit 3 if two paths need different edits to the same target or an edit
would change the source through a different path. No files change in either case.

## What it writes

Write edits selected citation files to match the source, CITATION.cff by
default. It leaves values in the source alone, but can change the source CodeMeta
context when you set `codemeta-version`. It changes supported manifest fields
only when you opt in with [`write-manifests`](config.md#other-settings).
Read-only imports, RO-Crate and Croissant stay unchanged. See
[supported files](formats.md) for what write can edit.

Write leaves these alone:

- Omitted values, unless selected under [`fill-missing`](#fill-missing-fields).
- Fields the source lacks, even when other files disagree.
- Values that compare equal, such as `v1.2.3` and `1.2.3`.
- Unreadable files and findings whose rule is in `ignore`.

For a [dataset CodeMeta file](datasets.md), write also sets the Dataset type
and the configured dataset licence.

## Fill missing fields

In citesync.toml, name an existing citation file and the CodeMeta terms to
copy from the source:

```toml
[fill-missing]
"codemeta.json" = ["version", "codeRepository"]
```

For nested paths, include the file under [`files`](config.md) as well.
The source must have a value the target can store. Preview and write report
additions they cannot make. Use [`required-fields`](config.md#require-values-in-selected-files)
if omitted values should also fail check.

## Create citation files

List missing citation files under `files` to create them from the source:

```toml
files = ["codemeta.json", ".zenodo.json"]
```

Preview with `citesync write --diff`. Run `citesync write` to create the files.
Ignoring `file-missing` prevents creation. Use [`citesync init`](init.md) for
CITATION.cff and [`exports`](export.md#keep-exports-up-to-date) for generated
bibliographies.

A new codemeta.json uses `codemeta-version`, or 3.0 if unset. A new
.zenodo.json uses `upload_type: software`. Write copies supported fields
from the source and reports values it cannot represent, such as a compound
licence. It does not combine values from other files.

Review .zenodo.json before releasing. It is for Zenodo's GitHub integration,
not a complete deposition API request. Add or check funding, affiliations,
communities and references separately. Passing `citesync check` does not mean
Zenodo will accept the metadata.

## How it spells values

Write uses the destination's conventions, such as `Family, Given` and bare
ORCID iDs in .zenodo.json. It preserves comments, order and unmapped fields
where the format's writer permits. It leaves unsupported values unchanged and
reports why. For example, Cargo cannot store a PEP 440 post-release version.
Edit inherited Cargo values in `[workspace.package]`, not in a field assigned
with `.workspace = true`.

## Authors and contributors

- Write matches people by name or ORCID and keeps other fields on the matched
  entry, such as an email or affiliation.
- If a change would drop an entry with extra metadata, edit the list by hand.
  The same applies if a renamed entry without an ORCID could replace one with
  an ORCID.
- A new organization goes into codemeta.json as an `Organization`. Formats
  with no organization field can store it as a family name.
- Set [`zenodo-contributor-type`](config.md#zenodo-contributors) to add a new
  Zenodo contributor. Write preserves existing types and never derives them
  from CRediT roles. See [contributions](contributions.md) for format limits
  and how write reports roles it cannot store.

## Output and exit codes

Write prints `wrote <file>` for each changed file. This goes to stderr in
JSON, GitHub and SARIF modes. `--quiet` hides it. Write then checks the result
and reports remaining findings. A run can write some changes and still exit 1
with unresolved errors. See [exit codes](check.md#findings-and-exit-codes).

## Safety

Write stages each changed file before replacing any. A failed replacement can
leave earlier replacements in place. It follows symlinks inside the repo.
A destination selected for filling cannot resolve to the source or another
planned edit.

Write preserves CRLF and a CITATION.cff byte order mark. Mixed line endings
become the more common kind, or LF on a tie. In CITATION.cff, a replaced list
item loses its end-of-line comment. Write may also reindent sequences. It keeps
the closing `...` marker and any comments that follow it.
