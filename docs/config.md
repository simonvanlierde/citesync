# Configuration

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

citesync reads the first config it finds. It does not merge them.

1. `citesync.toml`
2. `.citesync.toml`
3. `[tool.citesync]` in pyproject.toml
4. `[workspace.metadata.citesync]`, then `[package.metadata.citesync]` in Cargo.toml
5. `"citesync"` in package.json

Run `citesync config` to see the settings in use, their origin and the repo
root. Paths are relative to that root, with `/` separators.

```toml
source = "CITATION.cff"
files = ["codemeta.json", ".zenodo.json"]
manifests = ["src/core/package.json"]
```

Without `source`, citesync uses CITATION.cff. Override it for one run with
`--source`. Without `files`, citesync reads the citation files it finds.
`manifests` replaces default discovery of root manifests and dataset files,
including when you set it to an empty list. The source is always read.

## Require values in selected files

By default, omitted values do not fail check. To require values in a file, use
CodeMeta terms:

```toml
required-fields = { "codemeta.json" = ["version", "identifier", "author", "license"] }
```

A missing file or value gives
[`required-field-missing`](rules.md#required-field-missing) and exit 1, even if
the source also lacks the value. An unreadable file gives `unreadable`.
A missing source or explicitly listed manifest stops discovery with exit 3 first.

Requirements can include supported files omitted from `files` or `manifests`.
They do not change what write reads or edits. A file must have a mapped slot
for every selected term. Choose from `name`, `version`, `author`,
`contributor`, `license`, `identifier`, `swhid`, `codeRepository`,
`description`, `keywords` and `datePublished`.

Use a non-empty list per file. An empty table requires nothing. This checks for
a usable value, not schema validity or factual accuracy. For example,
`identifier` requires a DOI, and `author` requires at least one decoded
person or organization. It does not require every author to have an ORCID.

## Fill values in existing citation files

[`fill-missing`](write.md#fill-missing-fields) lets write copy selected missing
values by filename and CodeMeta term. Without it, write preserves omissions.

## Other settings

- `write-manifests` opts into editing supported manifest fields. It accepts
  `version`, `author`, `contributor`, `license`, `codeRepository` and
  `keywords`, or `"all"` for all six. Use `codeRepository`, not the rule's
  shorthand `repository`.
- `exports` lists [generated citation files](export.md#keep-exports-up-to-date).
  The file suffix selects the format.
- `codemeta-version` pins the context. Quote the version, such as `"3.0"`.
  Without a pin, check accepts CodeMeta 2.0, 3.0, 3.1 and 4.0, and write leaves
  `@context` unchanged. With a pin, check reports
  [`context-mismatch`](rules.md#context-mismatch) and write repairs it.
- `keywords-case-sensitive = true` compares keyword case.
  `keywords-ignore-separators = true` compares `big-data`, `big_data` and
  `big data` as equal. Both default to false. Cargo comparisons always ignore
  separators.
- `ignore` drops findings by rule ID, for example
  `ignore = ["description-mismatch"]`. You cannot ignore `unreadable`. An
  unknown rule is a config error. An unused rule prints a warning unless you
  pass `-q`.

### Dataset files

`dataset-codemeta` names a separate [dataset CodeMeta file](datasets.md).
Use a printable relative `.json` path that is distinct from other inputs and
exports. If you set only `dataset-license`, the path defaults to
`dataset.codemeta.json`. Both settings have command-line overrides.

The dataset file gets its shared fields from the source and its licence from
`dataset-license`, or the source when that setting is absent. The dataset
licence also applies when checking RO-Crate and Croissant, not to the software
citation files. Check reports a missing or incorrect Dataset type. Write
repairs it and keeps valid JSON-LD type aliases. Use `required-fields` with
the dataset path to check for omitted values.

### Zenodo contributors

`zenodo-contributor-type` supplies the type for new .zenodo.json contributors.
Existing contributors keep their type. citesync does not translate CRediT roles.
In an existing file, add `"contributors": []` or select the absent field under
`fill-missing` to allow additions.

Use exact spelling from [Zenodo's contributor types](https://developers.zenodo.org/#representation),
such as `Researcher` or `Other`. Accepted values are
`ContactPerson`, `DataCollector`, `DataCurator`, `DataManager`, `Distributor`,
`Editor`, `HostingInstitution`, `Other`, `Producer`, `ProjectLeader`,
`ProjectManager`, `ProjectMember`, `RegistrationAgency`, `RegistrationAuthority`,
`RelatedPerson`, `ResearchGroup`, `RightsHolder`, `Researcher`, `Sponsor`,
`Supervisor` and `WorkPackageLeader`.
