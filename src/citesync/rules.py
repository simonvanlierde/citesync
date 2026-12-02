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
        "A value was skipped when reading Python Core Metadata or R DESCRIPTION.",
        "Add an explicit supported value in the source metadata, then generate the citation files again.",
        (
            "Python Core Metadata can omit licence text that cannot be converted to an SPDX expression"
            " or a licence reference with no public SPDX URL. R DESCRIPTION can omit licence, author, date"
            " and repository values that cannot be converted. The source files are not rewritten."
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
    "context-not-codemeta": Rule(
        "warning",
        "codemeta.json names no CodeMeta context, so lint reads it as CodeMeta 4.0 by its schema.org `@vocab`.",
        "Add `https://w3id.org/codemeta/4.0` to `@context` after the last null reset and before inline objects.",
        "Only `lint` reads such a file, and only when the active `@context` sets `@vocab` to"
        " `https://schema.org/` or `http://schema.org/`. Without one the file is `unreadable`. `check` and `write`"
        " still need a CodeMeta context, since write would replace the inline context with it.",
    ),
    "context-prefix-mismatch": Rule(
        "warning",
        "An inline `@context` binds `codemeta` or `schema` to the wrong IRI or does not enable it as a prefix.",
        "Bind `codemeta` to the term namespace of the file's CodeMeta version and `schema` to `https://schema.org/`."
        " In an object definition, set `@prefix` to `true`.",
        "`codemeta` must be a CodeMeta term namespace: `https://w3id.org/codemeta/terms/` (4.0) or"
        " `https://codemeta.github.io/terms/` (2.0 to 3.1). `schema` must be `https://schema.org/` or"
        " `http://schema.org/`. An IRI that doesn't end in `/` or `#`, such as a link to the CodeMeta context"
        " file, isn't even used as a prefix by JSON-LD 1.1, so `codemeta:` keys expand to nonsense IRIs."
        " An object definition needs `@prefix: true`, even when `@id` names the right namespace."
        " citesync still reads `codemeta:` keys as CodeMeta terms. One finding per prefix.",
    ),
    "role-dangling": Rule(
        "warning",
        "A CodeMeta Role in codemeta.json points at a person who isn't listed.",
        "Add the person back, point the Role at their ORCID, or remove the Role.",
        "The rule checks ORCID references in `schema:author` on Role entries under `author` or `contributor`."
        " It warns when neither list contains that ORCID. It does not check document-local identifiers."
        " Write leaves the Role unchanged.",
    ),
    "unknown-term": Rule(
        "error",
        "A key in codemeta.json isn't a term of its CodeMeta version.",
        "Fix the spelling, or declare the context the term comes from in `@context`.",
        "The pinned term list comes from the file's CodeMeta version. Versions 3.0 and 3.1 share a list,"
        " 4.0 has its own, and 2.0 has no term check. The check applies to bare keys and the part after"
        " `codemeta:`, but skips JSON-LD keywords, `type`, `id`, `schema:` keys and keys inside objects"
        " of types outside CodeMeta. The message names a version with the key or suggests a close match."
        " Write does not rename keys.",
    ),
    "foreign-term": Rule(
        "warning",
        "A key in codemeta.json may come from a context other than CodeMeta.",
        "Check the key is meant to come from that context, or use the CodeMeta term.",
        "An unknown key may come from an inline term, another prefix or a full IRI. A remote context besides"
        " CodeMeta, a custom `@vocab` or an object's own context can also define keys. citesync does not fetch"
        " contexts to check them. Under a schema.org `@vocab`, the message says the key resolves there, and the"
        " values of CodeMeta terms are still type-checked.",
    ),
    "wrong-type": Rule(
        "error",
        "A codemeta.json value has a type its term's range doesn't allow.",
        "Use a value of a type the message names, or move the value to the term that expects it.",
        "A value is checked against the pinned range for the file's CodeMeta version. An object fails when"
        " neither its type nor any known parent type is in the range. A number or boolean fails when the range"
        " allows none of Number, Boolean or Text. Objects pass if the type is absent, a Role, prefixed, an IRI,"
        " or has no known parents. Values under foreign contexts, terms with no range and CodeMeta 2.0 files"
        " skip type checks. An object also passes if the range lists only datatypes.",
    ),
    "text-not-object": Rule(
        "warning",
        "A codemeta.json term holds text where its range lists only objects.",
        "Write the value as an object of a type the message names, such as a Person with `givenName` and"
        " `familyName`, or ignore the rule if plain text is what you mean.",
        'For example, `"author": "Ada Lovelace"` warns because CodeMeta expects a Person or an Organization.'
        " Readers that expect an object may lose the name. See `wrong-type` for the range and its exceptions.",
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
        "A configured citation or dataset CodeMeta file is missing.",
        "Run `citesync write` to create CodeMeta or Zenodo files, or `citesync init` for CITATION.cff."
        " If you don't need the file, remove it from the configuration.",
        "This applies to a citation file listed under `files` or a dataset CodeMeta file configured with"
        " `dataset-codemeta` or `dataset-license`. A missing source or a missing file listed under"
        " `manifests` stops discovery with exit 3 instead.",
    ),
    "required-field-missing": Rule(
        "error",
        "A field listed under `required-fields` has no normalized value in its selected file.",
        "Set the verified value in the selected file, or remove the requirement if it does not apply.",
        "Every selected file must hold each listed value, even if discovery excludes the file or the source"
        " lacks the value. `identifier` requires a DOI. A missing file produces one finding per required term."
        " An unreadable file produces `unreadable` instead. A missing source or explicitly listed manifest stops"
        " discovery with exit 3. To copy an omitted value from the source, also select it under `fill-missing`.",
    ),
    "credit-review-mismatch": Rule(
        "error",
        "A citation file disagrees with the approved release credit record.",
        "Check the approved review and correct the citation file. `write` does not use the review.",
        "With `check --credit-review`, the release version, author identities and order, and any listed"
        " contributors must match the approval. Moving an author to the contributor list or a contributor"
        " to the author list is an error.",
    ),
    "credit-review-incomplete": Rule(
        "warning",
        "A citation file leaves out an approved contributor or ORCID.",
        "Copy the approved details into the file if this is where the project wants them recorded.",
        "With `check --credit-review`, a contributor may be missing even in a format that supports them."
        " An approved ORCID that is missing in the file falls back to an unambiguous name match.",
    ),
    "credit-review-unsupported": Rule(
        "info",
        "The file format has no separate contributor list.",
        "Keep non-author contributors in a format that can record them. Do not add them as authors.",
        "With `check --credit-review`, this finding distinguishes an unsupported acknowledgement"
        " from a missing contributor in a format that supports contributors.",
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
        "Either no file holds a value for the field, or the source could not be read. Use `--verbose` to see"
        " info findings in text, GitHub or SARIF output. SARIF omits findings with no file to point to.",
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
