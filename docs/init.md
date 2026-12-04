# How `citesync init` works

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

`citesync init` creates a CITATION.cff from the metadata you already have. It
needs a title and at least one author. It never overwrites an existing
CITATION.cff or looks up missing values online.

```sh
citesync init --diff
```

The preview writes nothing and prints notes to stderr. Review the title and
author names, then run `citesync init` to create the file. Run `citesync check`
afterwards to find disagreements. Fix them at the source, then use
[`citesync write`](write.md) to apply the supported updates.

## Where each field comes from

For each field, init uses the first file with a value. The file set by
`--source` or the `source` setting comes first. Next are codemeta.json,
.zenodo.json and [the manifests](formats.md) in format order: Python, Cargo,
npm, Typst and Quarto, followed by any explicitly listed read-only imports.
Keywords are the exception: init combines them from all these files.

Use [`files` and `manifests`](config.md) to select inputs, including nested paths.
Init skips unselected files unless you name one as the source. It also skips private package.json
files and pyproject.toml files without `[build-system]`, unless no eligible input remains.
Use `manifests` to include such a file. Derived datasets never supply fallback values.

Check the name splits that init prints. It can read `Family, Given` and uses
name particles when splitting names without commas. A string such as
`Tu Youyou` does not indicate which name comes first. Give authors explicit
name parts in the source or correct the new CITATION.cff. Citation exports such as
APA and BibTeX split such names the same way.

If a CodeMeta full name ends with its explicit given name, the words before
it become the family name in CFF. For example, "Hua Luogeng" with given name
"Luogeng" becomes family name "Hua". If the source gives one name part that
does not match the full name, CFF keeps the full name in `family-names`
instead of shortening it to that part.

Init reports values that CITATION.cff cannot store. For example, it omits
licences joined with `AND`. It also omits a list of alternative licences if
there is no .zenodo.json, unless you ignore the
[`zenodo-license-list`](rules.md#zenodo-license-list) rule.

## When it refuses

Init exits 3 and writes nothing if CITATION.cff already exists, a selected input
is unreadable, a named source is missing, or the available inputs do not supply
a title and an author. To update an existing CITATION.cff from another file,
use [`citesync write --source`](write.md).
