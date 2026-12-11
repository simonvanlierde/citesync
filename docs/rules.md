# Rules

`citesync rules` lists these rules. `citesync check` and `write` report the field
rules and `export-stale`, as [findings and exit codes](check.md#findings-and-exit-codes)
describes. `citesync lint`, `lint-url` and the HTTP API report the format rules, and each
finding links to its section here.

## metadata-omitted

A value was skipped when reading a metadata file. Severity: warning.

`citesync lint` gives it for a PKG-INFO or METADATA licence it cannot read as SPDX: a legacy `License` that isn't an SPDX expression, or a `LicenseRef-` expression. It also gives it for a CFF or Zenodo `orcid`, or an orcid.org CodeMeta `@id`, that is not an ORCID iD. `check` reads the person without that ORCID. The source files are not rewritten.

To fix: Add an explicit supported value in the source metadata, then generate the citation files again.

## name-mismatch

The title differs from the source's. Severity: error.

CFF `title` and CodeMeta and Zenodo `name`/`title` compare as written, with whitespace collapsed. Cargo.toml, pyproject.toml, package.json and PKG-INFO are not compared: their `name` is a package id.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## version-mismatch

The version differs from the source's. Severity: error.

Semver pre-release tags are read as PEP 440 first, so `0.3.1-rc.1` equals `0.3.1rc1`.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## author-mismatch

The authors differ from the source's. Severity: error.

Citation files must list the same people in the same order, with equal ORCIDs where both have one. Names compare case-insensitively. Zenodo's `Family, Given` and npm, Cargo or Typst `Name <email>` count as names. Manifests are compared on names only. npm's one `author` and Quarto's one `author` string are compared with the first author.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## contributor-mismatch

The contributors differ from the source's. Severity: error.

Compared as authors are. Only the people count, not a CodeMeta Role or a Zenodo contributor `type`. CITATION.cff, pyproject.toml and Cargo.toml have no contributor list. npm's `contributors` is compared on names.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## license-mismatch

The licence differs from the source's. Severity: error.

SPDX ids, SPDX URLs and Zenodo's lowercase ids are the same licence, compared case-insensitively. A list of licences reads as `A OR B`.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## doi-mismatch

The DOI differs from the source's. Severity: error.

DOIs compare case-insensitively, with or without `https://doi.org/`. Manifests have no DOI.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## swhid-mismatch

The Software Heritage identifier (SWHID) differs from the source's. Severity: error.

CFF `identifiers` of type `swh`, Zenodo `related_identifiers` with scheme `swh` (or no scheme), and a SWHID in CodeMeta `identifier`, as a string or a PropertyValue beside the DOI. Only the core, `swh:1:<type>:<hash>`, compares, with the hash in any case: qualifiers after `;` are ignored, since CFF 1.2.0 takes none. Manifests have no SWHID.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## repository-mismatch

The repository URL differs from the source's. Severity: error.

`git+`, `.git` and a trailing slash are removed first, and npm shorthands and SSH remotes are read as https URLs.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## description-mismatch

The description differs from the source's. Severity: error.

Compared as written, with whitespace collapsed. Cargo.toml, pyproject.toml, package.json and PKG-INFO are not compared, because a manifest description is a one-line summary, not an abstract.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## keywords-mismatch

The keywords differ from the source's. Severity: error.

Each file must hold the same keywords as the source, in any order, manifests included. Keywords compare as written, with whitespace collapsed: `big-data` and `big_data` differ, and so do `Alpha` and `alpha`. A CodeMeta `keywords` string is split at commas.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## date-mismatch

The release date differs from the source's. Severity: error.

CFF `date-released`, CodeMeta `datePublished` and Zenodo `publication_date` compare by date, so `2024-01-02` and `2024-01-02T10:00:00Z` agree, while `2024` and `2024-01-01` differ. Manifests have no release date.

To fix: Make the file agree with the source, or the other way round if the source is wrong.

## context-not-codemeta

codemeta.json names no CodeMeta context, so lint reads it as CodeMeta 4.0 by its schema.org `@vocab`. Severity: warning.

Only `lint` reads such a file, and only when the active `@context` sets `@vocab` to `https://schema.org/` or `http://schema.org/`. Without one the file is `unreadable`. `check` and `write` still need a CodeMeta context, since write would replace the inline context with it.

To fix: Add `https://w3id.org/codemeta/4.0` to `@context` after the last null reset and before inline objects.

## context-prefix-mismatch

An inline `@context` binds `codemeta` or `schema` to the wrong IRI or does not enable it as a prefix. Severity: warning.

`codemeta` must be a CodeMeta term namespace: `https://w3id.org/codemeta/terms/` (4.0) or `https://codemeta.github.io/terms/` (2.0 to 3.1). `schema` must be `https://schema.org/` or `http://schema.org/`. An IRI that doesn't end in `/` or `#`, such as a link to the CodeMeta context file, isn't even used as a prefix by JSON-LD 1.1, so `codemeta:` keys expand to nonsense IRIs. An object definition needs `@prefix: true`, even when `@id` names the right namespace. citesync still reads `codemeta:` keys as CodeMeta terms. One finding per prefix.

To fix: Bind `codemeta` to the term namespace of the file's CodeMeta version and `schema` to `https://schema.org/`. In an object definition, set `@prefix` to `true`.

## role-dangling

A CodeMeta Role in codemeta.json points at a person who isn't listed. Severity: warning.

The rule checks ORCID references in `schema:author` on Role entries under `author` or `contributor`. It warns when neither list contains that ORCID. It does not check document-local identifiers. Write leaves the Role unchanged.

To fix: Add the person back, point the Role at their ORCID, or remove the Role.

## unknown-term

A key in codemeta.json isn't a term of its CodeMeta version. Severity: error.

The pinned term list comes from the file's CodeMeta version. Versions 3.0 and 3.1 share a list, 4.0 has its own, and 2.0 has no term check. The check applies to bare keys and the part after `codemeta:`, but skips JSON-LD keywords, `type`, `id`, `schema:` keys and keys inside objects of types outside CodeMeta. The message names a version with the key or suggests a close match. Write does not rename keys.

To fix: Fix the spelling, or declare the context the term comes from in `@context`.

## foreign-term

A key in codemeta.json may come from a context other than CodeMeta. Severity: warning.

An unknown key may come from an inline term, another prefix or a full IRI. A remote context besides CodeMeta, a custom `@vocab` or an object's own context can also define keys. citesync does not fetch contexts to check them. Under a schema.org `@vocab`, the message says the key resolves there, and the values of CodeMeta terms are still type-checked.

To fix: Check the key is meant to come from that context, or use the CodeMeta term.

## wrong-type

A codemeta.json value has a type its term's range doesn't allow. Severity: error.

A value is checked against the pinned range for the file's CodeMeta version. An object fails when neither its type nor any known parent type is in the range. A number or boolean fails when the range allows none of Number, Boolean or Text. Objects pass if the type is absent, a Role, prefixed, an IRI, or has no known parents. Values under foreign contexts, terms with no range and CodeMeta 2.0 files skip type checks. An object also passes if the range lists only datatypes.

To fix: Use a value of a type the message names, or move the value to the term that expects it.

## text-not-object

A codemeta.json term holds text where its range lists only objects. Severity: warning.

For example, `"author": "Ada Lovelace"` warns because CodeMeta expects a Person or an Organization. Readers that expect an object may lose the name. See `wrong-type` for the range and its exceptions.

To fix: Write the value as an object of a type the message names, such as a Person with `givenName` and `familyName`, or leave it if plain text is what you mean.

## export-stale

A file listed under `[managed]` is missing or differs from what its renderer makes from the source. Severity: error.

`check` compares each managed file with the bytes `write` would put there. A managed file is made again whole from the source, so don't edit it by hand. See [managed outputs](config.md#managed-outputs) for the renderers.

To fix: Run `citesync write --dry-run` to see the change, then `citesync write`.

## unreadable

citesync could not read the file. Severity: error.

The file could not be parsed, is not UTF-8, or has a shape its format doesn't allow, or a format version citesync doesn't read: CFF other than 1.2.0, or a codemeta.json whose `@context` is not CodeMeta. The finding gives the parser's message, with a line and column when the parser reports them. The other files are still checked against the source. `citesync lint` also gives it for a file in a format it doesn't support.

To fix: Fix the file so its parser accepts it.

## Retired rules

citesync 0.11.0 no longer reports these 0.10.0 rules. They stay here so that links from
older reports still land. The
[0.10.0 rules page](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/rules.md)
describes each one as it was.

### keywords-not-subset

Replaced by [`keywords-mismatch`](#keywords-mismatch), which now compares manifests too.

### dataset-type-mismatch

Removed with the dataset checks.

### context-mismatch

Removed with the `codemeta-version` setting. [`context-not-codemeta`](#context-not-codemeta)
still flags a `@context` that names no CodeMeta version.

### version-behind-tag

Removed. citesync no longer reads git tags.

### zenodo-license-list

Removed with the Zenodo import checks.

### zenodo-drops-field

Removed with the Zenodo import checks.

### file-missing

Replaced by [`export-stale`](#export-stale) for a missing `[managed]` output.

### required-field-missing

Removed with the `required-fields` setting.

### manifest-skipped

Removed. `check` still skips unreleased manifests, without a finding. See
[which files it reads](config.md#which-files-it-reads).

### not-checked

Removed. A field that no file holds is not reported.
