"""The rules a finding can come from: id, severity, a one-line summary, what to do, and the details.

``docs/rules.md`` is generated from these: ``uv run python -m citesync.rules > docs/rules.md``.
"""

from dataclasses import dataclass

DOCS_URL = "https://simonvanlierde.com/citesync/docs/rules/"


def url(rule: str) -> str:
    """The link to ``rule``'s section of the rules page."""
    return f"{DOCS_URL}#{rule}"


@dataclass(frozen=True)
class Rule:
    """One rule. ``help`` says what to do about a finding; ``details`` how the rule compares."""

    severity: str
    summary: str
    help: str
    details: str


# Both keyword rules: what happens to a keyword that only spells its separators differently.
_SEPARATORS = (
    " Keywords that differ only in separators (`big-data`, `big_data`, `big data`) are named in the message,"
    " and write gives them the source's spelling. `keywords-ignore-separators = true` makes them equal."
    " Against Cargo.toml they are always equal, because crates.io refuses a keyword with a space."
)

_FIX = "Make the file agree with the source, or the other way round if the source is wrong."
# term: (rule id, summary, how the field compares)
_FIELDS = {
    "name": (
        "name-mismatch",
        "The title differs from the source's.",
        (
            "CFF `title` and CodeMeta and Zenodo `name`/`title` compare as written, with whitespace collapsed."
            " Manifests are not compared: a manifest `name` is a package id, and a Quarto `title` a display title."
        ),
    ),
    "version": (
        "version-mismatch",
        "The version differs from the source's.",
        "Semver pre-release tags are read as PEP 440 first, so `0.3.1-rc.1` equals `0.3.1rc1`.",
    ),
    "author": (
        "author-mismatch",
        "The authors differ from the source's.",
        (
            "Citation files must list the same people in the same order, with equal ORCIDs where both have one."
            " Names compare case-insensitively. Zenodo's `Family, Given` and npm, Cargo or Typst `Name <email>` count"
            " as names. Manifests are compared on names only. npm's one `author` and Quarto's one `author` string"
            " are compared with the first author."
        ),
    ),
    "contributor": (
        "contributor-mismatch",
        "The contributors differ from the source's.",
        (
            "Compared as authors are. Only the people count, not a CodeMeta Role or a Zenodo contributor `type`."
            " CITATION.cff, pyproject.toml and Cargo.toml have no contributor list. npm's `contributors` is compared"
            " on names."
        ),
    ),
    "license": (
        "license-mismatch",
        "The licence differs from the source's.",
        (
            "SPDX ids, SPDX URLs and Zenodo's lowercase ids are the same licence, compared case-insensitively."
            " A list of licences reads as `A OR B`."
        ),
    ),
    "identifier": (
        "doi-mismatch",
        "The DOI differs from the source's.",
        "DOIs compare case-insensitively, with or without `https://doi.org/`. Manifests have no DOI.",
    ),
    "swhid": (
        "swhid-mismatch",
        "The Software Heritage identifier (SWHID) differs from the source's.",
        (
            "CFF `identifiers` of type `swh`, Zenodo `related_identifiers` with scheme `swh` (or no scheme),"
            " and a SWHID in CodeMeta `identifier`, as a string or a PropertyValue beside the DOI. Only the core,"
            " `swh:1:<type>:<hash>`, compares, with the hash in any case: qualifiers after `;` are ignored, since"
            " CFF 1.2.0 takes none. Manifests have no SWHID."
        ),
    ),
    "codeRepository": (
        "repository-mismatch",
        "The repository URL differs from the source's.",
        (
            "`git+`, `.git` and a trailing slash are removed first, and npm shorthands and SSH remotes"
            " are read as https URLs."
        ),
    ),
    "description": (
        "description-mismatch",
        "The description differs from the source's.",
        (
            "Compared as written, with whitespace collapsed. Manifests are not compared, because a manifest"
            " description is a one-line summary, not an abstract."
        ),
    ),
    "keywords": (
        "keywords-mismatch",
        "The keywords differ from the source's.",
        (
            "Citation files must hold the same keywords, in any order. A manifest's keywords are"
            " checked by `keywords-not-subset` instead." + _SEPARATORS
        ),
    ),
    "datePublished": (
        "date-mismatch",
        "The release date differs from the source's.",
        (
            "CFF `date-released`, CodeMeta `datePublished` and Zenodo `publication_date` compare as `YYYY-MM-DD`."
            " A time after the date is ignored. Manifests have no release date."
        ),
    ),
}
MISMATCH = {term: rule for term, (rule, _, _) in _FIELDS.items()}

RULES = {
    "metadata-omitted": Rule(
        "warning",
        "An imported metadata value cannot be represented safely.",
        "Add an explicit supported value in the source metadata, then generate the citation files again.",
        (
            "Legacy Core Metadata License text is not assumed to be an SPDX expression."
            " Values that cannot be represented are omitted with this notice; import-only metadata is never rewritten."
        ),
    ),
    **{rule: Rule("error", summary, _FIX, details) for rule, summary, details in _FIELDS.values()},
    "keywords-not-subset": Rule(
        "error",
        "A manifest has a keyword the citation file doesn't.",
        "Add the keyword to the citation file, or remove it from the manifest.",
        "A manifest's keywords must all be in the citation file's, whichever of the two is the source."
        " A citation file can hold more keywords than a registry allows (crates.io allows five)." + _SEPARATORS,
    ),
    "dataset-type-mismatch": Rule(
        "error",
        "The dataset CodeMeta file does not declare the Dataset type.",
        "Run citesync write to set the dataset resource type.",
        "The configured or discovered dataset CodeMeta file must declare Dataset in its JSON-LD type."
        " Full schema.org Dataset IRIs pass. Compact names such as schema:Dataset or Dataset pass only when"
        " their active supported CodeMeta and inline contexts expand to schema.org Dataset."
        " Lists may contain other types.",
    ),
    "context-mismatch": Rule(
        "error",
        "codemeta.json's `@context` is not the configured CodeMeta version.",
        "Change the `@context` to the configured version, or set `codemeta-version` in the config.",
        "With `codemeta-version` unset, the rule is silent: CodeMeta 2.0, 3.0, 3.1 and 4.0 all pass.",
    ),
    "role-dangling": Rule(
        "warning",
        "A CodeMeta Role in codemeta.json points at a person who isn't listed.",
        "Add the person back, point the Role at their ORCID, or remove the Role.",
        "A `Role` entry in codemeta.json's `author` or `contributor` list names its person by ORCID in"
        " `schema:author`. credit-matrix writes CRediT roles this way. The rule warns when no `Person` in either"
        " list has that ORCID as its `@id`, for example after someone is replaced. `write` never changes a Role.",
    ),
    "unknown-term": Rule(
        "error",
        "A key in codemeta.json isn't a term of its CodeMeta version.",
        "Fix the spelling, or declare the context the term comes from in `@context`.",
        "Every key in codemeta.json, at any depth, must be a property term of the CodeMeta version its `@context`"
        " names, a JSON-LD keyword such as `@type`, the alias `type` or `id`, or a key that may come from another"
        " context. The same term check applies after the `codemeta:` prefix. A `schema:` key passes unchecked."
        " The term lists come from the vendored codemeta-drift export:"
        " 3.0 and 3.1 share one list, 4.0 has its own, so `softwareSuggestions` is unknown there. A 2.0 file isn't"
        " checked. The message names the CodeMeta version that has the term, or else suggests the closest one."
        " `write` never changes the key.",
    ),
    "foreign-term": Rule(
        "warning",
        "A key in codemeta.json may come from a context other than CodeMeta.",
        "Check the key is meant to come from that context, or use the CodeMeta term.",
        "A key that isn't a CodeMeta term warns instead of failing when another context the file declares may"
        " define it: a key with a prefix other than `schema:` or `codemeta:`, such as `ex:grant`, even one the"
        " file doesn't declare, or a full IRI;"
        " a term an inline `@context` object defines; any key when `@context` also names a remote context that"
        " isn't CodeMeta or sets `@vocab`; and any key in an object with its own `@context`. citesync reads no"
        " context from the network, so it can't tell whether that context defines the key.",
    ),
    "wrong-type": Rule(
        "error",
        "A codemeta.json value has a type its term's range doesn't allow.",
        "Use a value of a type the message names, or move the value to the term that expects it.",
        "Each term's range comes from the codemeta-drift export for the file's CodeMeta version, as its term list"
        " does. An object fails when its `@type`, and every schema.org class above that type, is outside the"
        ' range: `author: {"@type": "SoftwareSourceCode"}`. A number or boolean fails where the range has'
        " no Number, Boolean or Text. Ranges are guidelines in schema.org's data model, so these pass: an object"
        " with no `@type`, a Role, a type with a prefix or an IRI, a type the export names no parents for (it may be"
        " a subclass), any object where the range has only datatypes such as Text, a term with no range, a"
        " CodeMeta 2.0 file, and any value under another context. Text is `text-not-object`. `citesync lint` runs"
        " this rule too.",
    ),
    "text-not-object": Rule(
        "warning",
        "A codemeta.json term holds text where its range lists only objects.",
        "Write the value as an object of a type the message names, such as a Person with `givenName` and"
        " `familyName`, or ignore the rule if plain text is what you mean.",
        "schema.org expects text to be accepted anywhere, so this warns rather than fails. It fires where the"
        ' range has no datatype, such as `"author": "Ada Lovelace"`, where CodeMeta expects a Person or an'
        " Organization: tools that read authors as objects lose the name. The range comes from the codemeta-drift"
        " export, and the same values pass as for `wrong-type`. `citesync lint` runs this rule too.",
    ),
    "version-behind-tag": Rule(
        "warning",
        "The source's version is older than the repo's newest git tag.",
        "Bump the version in the source and run `citesync write`, so the next release isn't cited as the last one.",
        "Tags that read as a PEP 440 version count, with or without a leading `v`, so `v0.2.0` is newer than"
        " `0.1.0`. Outside a git repository, or when no tag reads as a version, the rule is silent. `write` never"
        " changes the version for this warning.",
    ),
    "zenodo-license-list": Rule(
        "error",
        "CITATION.cff's `license` is a list, and Zenodo would refuse the release.",
        "Give one licence in CITATION.cff, or add a .zenodo.json, which Zenodo reads instead.",
        "Without a .zenodo.json, Zenodo's GitHub integration reads CITATION.cff and takes its `license` as one"
        ' string. A list, even of one licence, fails the release with "Citation metadata load failed".'
        " Checked only when no .zenodo.json sits beside CITATION.cff.",
    ),
    "zenodo-drops-field": Rule(
        "warning",
        "Zenodo won't carry this CITATION.cff field into the record.",
        "Add a .zenodo.json with the field's Zenodo form (`related_identifiers`, `references`) if the record needs it.",
        "Without a .zenodo.json, Zenodo reads CITATION.cff but leaves out `identifiers` and `references`."
        " It takes the DOI from the release, and the version and date from the tag. Checked only when no"
        " .zenodo.json sits beside CITATION.cff.",
    ),
    "file-missing": Rule(
        "error",
        "A file listed under `files` doesn't exist.",
        "Run `citesync write` to create codemeta.json or .zenodo.json; use `citesync init` for CITATION.cff,"
        " or take the file off `files`.",
        "Only for a citation file named in the `files` setting. Without that setting, citesync checks the citation"
        " files that are there. `citesync write` creates codemeta.json from the source, with the configured"
        " `codemeta-version`, else 3.0. It also creates .zenodo.json from the source, with upload_type set to software."
        " Use `citesync init` to create a CITATION.cff.",
    ),
    "required-field-missing": Rule(
        "error",
        "A field listed under `required-fields` has no normalized value in its selected file.",
        "Set the verified value in the selected file, or remove the requirement if it does not apply.",
        "Each configured path must exist and hold a non-empty normalized value for every listed CodeMeta term."
        " The check uses the pinned mapping, even when discovery excludes the file or a manifest is private."
        " A missing file reports one finding per required term. An unreadable file reports `unreadable` instead."
        " A missing source or explicitly listed manifest still stops discovery with exit 3 before this check runs."
        " The source need not know the value. `identifier` requires a DOI, not an arbitrary identifier."
        " This validates presence, not factual accuracy or full format conformance."
        " `write` preserves omitted fields and does not fill them to satisfy this rule.",
    ),
    "export-stale": Rule(
        "error",
        "A file listed under `exports` is missing or differs from what the source gives.",
        "Run `citesync write`; for an export that can't be made, set the missing field in the source. A link or folder"
        " at that path, which write won't replace, has to move first.",
        "Each `exports` entry is a citation made from the source: BibTeX (`.bib`), CSL-JSON (`.csl.json`), APA 7"
        " (`.apa.txt`), schema.org JSON-LD (`.jsonld`), DataCite XML (`.datacite.xml`), RIS (`.ris`) or EndNote"
        " (`.enw`). The file must equal what `citesync export` prints for its format, with CRLF line ends read as LF."
        " A term the source doesn't hold comes from the first other file that holds it. `write` rewrites the whole"
        " file, so don't edit an export by hand.",
    ),
    "unreadable": Rule(
        "error",
        "citesync could not read the file.",
        "Fix the file so its parser accepts it.",
        "The file could not be opened or parsed, is not UTF-8, or points outside the repo root through a symlink."
        " Or its content has a shape its format doesn't allow, or a format version citesync doesn't read: CFF"
        " other than 1.2.0, or a codemeta.json whose `@context` is not CodeMeta. The finding gives the parser's"
        " message, with a line and column when the parser reports them. The other files are still checked"
        " against each other. When the source is unreadable, each field it has a place for is `not-checked`."
        " This rule can't be ignored. `citesync lint` also gives it for a path that isn't a regular file and for a"
        " directory it can't list.",
    ),
    "manifest-skipped": Rule(
        "info",
        "A manifest at the repo root was left out, because it isn't released.",
        "List it under `manifests` to check it anyway.",
        'A pyproject.toml without `[build-system]` and a package.json with `"private": true` aren\'t packages'
        " anyone installs, so citesync doesn't compare them. Text, GitHub and SARIF output show it"
        " only with `--verbose`.",
    ),
    "not-checked": Rule(
        "info",
        "A field was not compared.",
        "Add the field to the source if the files should carry it.",
        "Either no file holds a value for the field, or the source could not be read. It never changes the"
        " exit code. Text and GitHub output show it only with `--verbose`.",
    ),
}


def explain(rule: str) -> str:
    """The rule's section of ``docs/rules.md``."""
    r = RULES[rule]
    return f"## {rule}\n\n{r.summary} Severity: {r.severity}.\n\n{r.details}\n\nTo fix: {r.help}\n"


def markdown() -> str:
    """The whole of ``docs/rules.md``."""
    head = (
        "# Rules\n\n<!-- Generated from src/citesync/rules.py by"
        " `uv run python -m citesync.rules > docs/rules.md`. Edit that file, not this one. -->\n\n"
        "`citesync rules` lists these rules, and `citesync explain <id>` prints one section.\n\n"
        "The eleven rules from `name-mismatch` to `date-mismatch` compare a field with the source."
        " When the source doesn't hold the field (pyproject.toml has no DOI),"
        " the other files that hold it must agree with each other.\n"
    )
    return "\n".join([head, *map(explain, RULES)])


if __name__ == "__main__":
    print(markdown(), end="")  # noqa: T201
