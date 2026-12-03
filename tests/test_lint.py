"""``citesync lint``: check metadata files on their own, with no source or config."""

import io
import json
import os
import select
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path
from typing import TYPE_CHECKING

import jsonschema
import pytest

from citesync import formats
from citesync.formats import codemeta_rules, read_doc
from citesync.lint import _key, lint_file, lint_text
from citesync.mapping import load_mapping
from citesync.rules import RULES
from tests.conftest import OUTPUT_SCHEMA

if TYPE_CHECKING:
    from tests.conftest import Run

CONTEXT = "https://w3id.org/codemeta/3.0"
ADA = "https://orcid.org/0000-0002-1825-0097"


def _codemeta(**body: object) -> str:
    return json.dumps({"@context": CONTEXT, "name": "x", **body})


# file content: the (term, rule) findings lint gives it
FILES: dict[str, tuple[str | bytes, list[tuple[str | None, str]]]] = {
    "valid": (_codemeta(author=[{"@type": "Person", "@id": ADA, "givenName": "Ada"}]), []),
    "typo": (_codemeta(licence="MIT"), [("licence", "unknown-term")]),
    "wrong-type": (_codemeta(author={"@type": "SoftwareSourceCode", "name": "y"}), [("author", "wrong-type")]),
    "prefixed": (_codemeta(**{"ex:colour": "red"}), [("ex:colour", "foreign-term")]),
    "dangling": (
        _codemeta(author={"@type": "Role", "schema:author": ADA, "roleName": "Software"}),
        [("author", "role-dangling")],
    ),
    "not-json": ("{", [(None, "unreadable")]),
    "not-codemeta": (json.dumps({"@context": "https://schema.org", "name": "x"}), [(None, "unreadable")]),
    "no-mapping": ("[]", [(None, "unreadable")]),
    # Python's json module takes these three; JSON doesn't
    "nan": ('{"@context": "' + CONTEXT + '", "version": NaN}', [(None, "unreadable")]),
    "infinity": ('{"@context": "' + CONTEXT + '", "version": Infinity}', [(None, "unreadable")]),
    "minus-infinity": ('{"@context": "' + CONTEXT + '", "version": -Infinity}', [(None, "unreadable")]),
    "latin-1": (b'{"name": "\xe9"}', [(None, "unreadable")]),
    "too-deep": (
        '{"@context": "' + CONTEXT + '", "keywords": ' + "[" * 5000 + "]" * 5000 + "}",
        [(None, "unreadable")],
    ),
}


# (CodeMeta version, term, value): the rule its range gives, or None when it passes
RANGES = {
    "typed object": ("3.0", "author", {"@type": "Person", "name": "Ada"}, None),
    "subclass": ("3.0", "citation", {"@type": "ScholarlyArticle", "name": "x"}, None),
    "type outside the range": ("3.0", "author", {"@type": "SoftwareSourceCode", "name": "y"}, "wrong-type"),
    "schema: prefix read as the type": ("3.0", "author", {"@type": "schema:SoftwareSourceCode"}, "wrong-type"),
    "one of two types fits": ("3.0", "author", {"@type": ["Person", "SoftwareSourceCode"]}, None),
    "type from another vocabulary": ("3.0", "author", {"@type": "ex:Robot"}, None),
    "no @type": ("3.0", "author", {"name": "Ada"}, None),
    "@id only": ("3.0", "author", {"@id": ADA}, None),
    "nested Role": ("3.0", "author", [{"@type": "Role", "schema:author": ADA, "roleName": "Software"}], None),
    "bare text, classes only": ("3.0", "author", "Ada", "text-not-object"),
    "bare text, Text allowed": ("3.0", "citation", "Lovelace 1843", None),
    "bare text, URL allowed": ("3.0", "license", "https://spdx.org/licenses/MIT", None),
    "number, Number allowed": ("3.0", "version", 2, None),
    "number, no Number or Text": ("3.0", "codeRepository", 5, "wrong-type"),
    "boolean, Text allowed": ("3.0", "version", True, None),
    "boolean, no Boolean or Text": ("3.0", "author", False, "wrong-type"),
    "boolean, Boolean allowed": ("3.0", "isAccessibleForFree", True, None),
    "boolean is no number": ("3.0", "copyrightYear", True, "wrong-type"),
    "number is no boolean": ("3.0", "isAccessibleForFree", 1, "wrong-type"),
    "error wins over warning": ("3.0", "author", ["Ada", {"@type": "SoftwareSourceCode"}], "wrong-type"),
    "4.0 range": ("4.0", "funding", {"@type": "Grant", "name": "g"}, None),
    "subclass the export doesn't list": ("3.0", "author", {"@type": "ResearchOrganization"}, None),
    "another unlisted subclass, 4.0": ("4.0", "funder", {"@type": "CollegeOrUniversity"}, None),
    "empty @type": ("3.0", "author", {"@type": ""}, None),
    "object where the range is Text only": ("3.0", "funding", {"@type": "Grant", "name": "g"}, None),
    "DefinedTerm keyword, 4.0": ("4.0", "keywords", [{"@type": "DefinedTerm", "name": "lca"}], None),
    "sibling class": ("3.0", "softwareRequirements", {"@type": "SoftwareApplication"}, "wrong-type"),
    "@list items": ("3.0", "author", {"@list": [{"@type": "SoftwareSourceCode"}]}, "wrong-type"),
    "@set items": ("3.0", "author", {"@set": ["Ada"]}, "text-not-object"),
    "2.0 file unchecked": ("2.0", "author", "Ada", None),
}


@pytest.mark.parametrize(("version", "term", "value", "rule"), RANGES.values(), ids=RANGES.keys())
def test_values_against_ranges(version: str, term: str, value: object, rule: str | None) -> None:
    context = (
        "https://doi.org/10.5063/schema/codemeta-2.0" if version == "2.0" else f"https://w3id.org/codemeta/{version}"
    )
    found = codemeta_rules({"@context": context, term: value}, version, "codemeta.json")
    types = [r for key, r, _ in found if key == term and r in {"wrong-type", "text-not-object"}]
    assert types == ([rule] if rule else [])


@pytest.mark.parametrize(
    "context",
    [[CONTEXT, {"ex": "https://example.org/"}], [CONTEXT, "https://example.org/context.jsonld"]],
    ids=["inline-term", "remote-context"],
)
def test_values_under_another_context_are_not_type_checked(context: list[object]) -> None:
    data = {"@context": context, "author": "Ada"}
    if isinstance(context[1], dict):
        context[1]["author"] = "ex:author"  # the inline context redefines author
    assert codemeta_rules(data, "3.0", "codemeta.json") == ()


def test_an_error_in_a_later_list_item_replaces_an_earlier_warning() -> None:
    """Paths drop list indexes, so both affiliations are ``author.affiliation``; the error must be the one kept."""
    authors = [
        {"@type": "Person", "affiliation": "Example University"},
        {"@type": "Person", "affiliation": {"@type": "SoftwareSourceCode"}},
    ]
    found = codemeta_rules({"@context": CONTEXT, "author": authors}, "3.0", "codemeta.json")
    assert [(key, rule) for key, rule, _ in found] == [("author.affiliation", "wrong-type")]


def test_a_codemeta_prefixed_term_is_range_checked() -> None:
    found = codemeta_rules({"@context": CONTEXT, "codemeta:author": "Ada"}, "3.0", "codemeta.json")
    assert [(key, rule) for key, rule, _ in found] == [("codemeta:author", "text-not-object")]


@pytest.mark.parametrize("author", ["Ada", ["Ada"], {"@list": ["Ada"]}, {"@set": ["Ada"]}, {"@value": "Ada"}])
def test_text_not_object_names_the_expected_classes(author: object) -> None:
    [(_, _, message)] = codemeta_rules(json.loads(_codemeta(author=author)), "3.0", "codemeta.json")
    assert message == "text, CodeMeta 3.0 expects Organization or Person"


REMOTE = [CONTEXT, "https://example.org/context.jsonld"]
PROPERTY_VALUE = {"propertyID": "doi", "value": "10.5555/12345678"}

# body under CONTEXT, or with its own @context: the (key, rule, message) findings
FINDINGS = {
    "a number where Number is allowed": ({"copyrightYear": 2024}, []),
    "a boolean after an allowed number": (
        {"copyrightYear": [2024, True]},
        [("copyrightYear", "wrong-type", "a boolean, CodeMeta 3.0 expects Number")],
    ),
    "a number": ({"codeRepository": 5}, [("codeRepository", "wrong-type", "a number, CodeMeta 3.0 expects URL")]),
    "a boolean": ({"codeRepository": True}, [("codeRepository", "wrong-type", "a boolean, CodeMeta 3.0 expects URL")]),
    "a wrong type after a null": (
        {"author": [None, {"@type": "SoftwareSourceCode"}]},
        [("author", "wrong-type", "SoftwareSourceCode, CodeMeta 3.0 expects Organization or Person")],
    ),
    "a wrong type after an untyped object": (
        {"author": [{"name": "Ada"}, {"@type": "SoftwareSourceCode"}]},
        [("author", "wrong-type", "SoftwareSourceCode, CodeMeta 3.0 expects Organization or Person")],
    ),
    "two wrong types": (
        {"author": {"@type": ["SoftwareSourceCode", "Dataset"]}},
        [("author", "wrong-type", "Dataset and SoftwareSourceCode, CodeMeta 3.0 expects Organization or Person")],
    ),
    "one class expected": ({"editor": "Ada"}, [("editor", "text-not-object", "text, CodeMeta 3.0 expects Person")]),
    "the first of two errors on one path": (
        {"author": [{"@type": "Person", "affiliation": 5}, {"@type": "Person", "affiliation": True}]},
        [("author.affiliation", "wrong-type", "a number, CodeMeta 3.0 expects Organization")],
    ),
    "an object under @id is not looked inside": ({"author": {"@type": "Person", "@id": {"x": 1}}}, []),
    "a type set by the type alias is not looked inside": (
        {"identifier": {"type": "PropertyValue", **PROPERTY_VALUE}},
        [],
    ),
    "a type list is not looked inside": ({"identifier": {"@type": ["PropertyValue"], **PROPERTY_VALUE}}, []),
    "remote context, under a term": (
        {"@context": REMOTE, "author": {"foo": 1}},
        [("author.foo", "foreign-term", "not a CodeMeta 3.0 term; from another context")],
    ),
    "remote context, in a list under a term": (
        {"@context": REMOTE, "author": [{"foo": 1}]},
        [("author.foo", "foreign-term", "not a CodeMeta 3.0 term; from another context")],
    ),
    "remote context, under @graph": (
        {"@context": REMOTE, "@graph": [{"foo": 1}]},
        [("foo", "foreign-term", "not a CodeMeta 3.0 term; from another context")],
    ),
}


@pytest.mark.parametrize(("body", "expected"), FINDINGS.values(), ids=FINDINGS.keys())
def test_findings(body: dict[str, object], expected: list[tuple[str, str, str]]) -> None:
    assert list(codemeta_rules({"@context": CONTEXT, **body}, "3.0", "codemeta.json")) == expected


def test_three_expected_kinds_are_listed() -> None:
    found = codemeta_rules(
        {"@context": "https://w3id.org/codemeta/4.0", "developmentStatus": {"@type": "Person"}}, "4.0", "codemeta.json"
    )
    assert [m for _, _, m in found] == ["Person, CodeMeta 4.0 expects DefinedTerm, Text or URL"]


def test_a_4_0_only_type_is_not_looked_past_in_a_3_x_file() -> None:
    """DefinedTerm is a 4.0 context type. In a 3.x file its keys are schema.org's, not CodeMeta terms to check."""
    status = {"@type": "DefinedTerm", "termCode": "active", "name": "Active"}
    found = codemeta_rules({"@context": CONTEXT, "developmentStatus": status}, "3.0", "codemeta.json")
    assert found == ()


def _write(path: Path, content: str | bytes) -> None:
    path.write_bytes(content if isinstance(content, bytes) else content.encode())


def _stdin(data: bytes) -> io.TextIOWrapper:
    """A stdin whose ``buffer`` holds ``data``, as --files-from reads it."""
    return io.TextIOWrapper(io.BytesIO(data), encoding="utf-8")


def _corpus(root: Path) -> Path:
    for name, (content, _) in FILES.items():
        (root / name).mkdir(parents=True)
        _write(root / name / "codemeta.json", content)
    (root / ".hidden").mkdir()
    (root / ".hidden" / "codemeta.json").write_text("{", encoding="utf-8")  # skipped: hidden directory
    (root / "valid" / "other.json").write_text("{", encoding="utf-8")  # skipped: not a recognized name
    return root


@pytest.mark.parametrize(("name", "expected"), [(n, e) for n, (_, e) in FILES.items()])
def test_lint_file(tmp_path: Path, name: str, expected: list[tuple[str | None, str]]) -> None:
    path = tmp_path / f"{name}.json"  # explicitly named files with no known format are read as CodeMeta
    _write(path, FILES[name][0])
    assert [(f.term, f.rule) for f in lint_file(str(path))] == expected
    content = FILES[name][0]
    if isinstance(content, str):  # the text path that the playground and the web API take
        assert [(f.term, f.rule) for f in lint_text(content, name)] == expected


@pytest.mark.parametrize(
    "filename",
    [
        pytest.param(
            "package.json?draft", marks=pytest.mark.skipif(sys.platform == "win32", reason="invalid on Windows")
        ),
        "package.json#draft",
    ],
)
def test_url_delimiters_in_local_filenames_are_literal(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, run: "Run", filename: str
) -> None:
    monkeypatch.chdir(tmp_path)
    Path(filename).write_text(_codemeta(licence="MIT"), encoding="utf-8")
    code, stdout, _ = run("lint", filename, "--format", "jsonl")
    assert code == 1
    line = json.loads(stdout)
    assert line["file"] == filename
    assert [(finding["term"], finding["rule"]) for finding in line["findings"]] == [("licence", "unknown-term")]


# A NASA HSSI record, trimmed and with example people: an inline schema.org @vocab and no CodeMeta context,
# with codemeta bound to the context file's HTML page, which JSON-LD 1.1 doesn't use as a prefix
HSSI_CONTEXT = {
    "@vocab": "https://schema.org/",
    "prov": "http://www.w3.org/ns/prov#",
    "codemeta": "https://github.com/codemeta/codemeta/blob/master/codemeta.jsonld",
    "dcat": "http://www.w3.org/ns/dcat#",
}
HSSI = {
    "@id": "https://doi.org/10.5555/12345678",
    "@type": ["SoftwareSourceCode", "SoftwareApplication"],
    "@context": HSSI_CONTEXT,
    "author": {
        "@list": [
            {
                "@id": ADA,
                "@type": "Person",
                "givenName": "Josiah",
                "familyName": "Carberry",
                "affiliation": {"@type": "Organization", "name": "Carberry Institute"},
                "jobTitle": "Professor",
            }
        ]
    },
    "codemeta:buildInstructions": "https://example.org/docs/",
    "codemeta:developmentStatus": "Active",
    "creativeWorkStatus": {"@type": "DefinedTerm", "name": "Active"},
    "name": "Example Toolkit",
    "offers": {"@type": "Offer", "price": 0, "priceCurrency": "USD"},
    "subjectOf": {"@id": "https://example.org/record", "@type": ["CreativeWork", "dcat:CatalogRecord"]},
}
_HSSI_FOREIGN = [
    ("author.jobTitle", "foreign-term"),
    ("creativeWorkStatus", "foreign-term"),
    ("offers", "foreign-term"),
    ("subjectOf", "foreign-term"),
]
_NOT_CODEMETA = ("@context", "context-not-codemeta")
_PREFIX = ("@context", "context-prefix-mismatch")
# @context, then other keys over HSSI: the (term, rule) findings lint gives
VOCAB_FILES = {
    "https @vocab": (HSSI_CONTEXT, {}, [_NOT_CODEMETA, _PREFIX, *_HSSI_FOREIGN]),
    "http @vocab": ({**HSSI_CONTEXT, "@vocab": "http://schema.org/"}, {}, [_NOT_CODEMETA, _PREFIX, *_HSSI_FOREIGN]),
    "context list": ([HSSI_CONTEXT], {}, [_NOT_CODEMETA, _PREFIX, *_HSSI_FOREIGN]),
    "codemeta 3.x namespace": (
        {**HSSI_CONTEXT, "codemeta": "https://codemeta.github.io/terms/"},
        {},
        [_NOT_CODEMETA, *_HSSI_FOREIGN],
    ),
    "codemeta 4.0 namespace": (
        {**HSSI_CONTEXT, "codemeta": {"@id": "https://w3id.org/codemeta/terms/", "@prefix": True}},
        {},
        [_NOT_CODEMETA, *_HSSI_FOREIGN],
    ),
    "schema prefix elsewhere": (
        {**HSSI_CONTEXT, "schema": "https://example.org/schema/"},
        {},
        [_NOT_CODEMETA, _PREFIX, _PREFIX, *_HSSI_FOREIGN],
    ),
    "beside a CodeMeta context": (
        ["https://w3id.org/codemeta/4.0", {"@vocab": "https://schema.org/", "codemeta": "https://example.org/"}],
        {},
        [_PREFIX, *_HSSI_FOREIGN],
    ),
    "@list of the wrong type": (
        HSSI_CONTEXT,
        {"author": {"@list": [{"@type": "SoftwareSourceCode"}]}},
        [_NOT_CODEMETA, _PREFIX, ("author", "wrong-type"), *_HSSI_FOREIGN[1:]],
    ),
    "@set of text": (
        HSSI_CONTEXT,
        {"author": {"@set": ["Josiah Carberry"]}},
        [_NOT_CODEMETA, _PREFIX, ("author", "text-not-object"), *_HSSI_FOREIGN[1:]],
    ),
    "@value text": (
        HSSI_CONTEXT,
        {"author": {"@value": "Josiah Carberry"}},
        [_NOT_CODEMETA, _PREFIX, ("author", "text-not-object"), *_HSSI_FOREIGN[1:]],
    ),
    "@value number": (
        HSSI_CONTEXT,
        {"codeRepository": {"@value": 5}},
        [_NOT_CODEMETA, _PREFIX, *_HSSI_FOREIGN, ("codeRepository", "wrong-type")],
    ),
    "no @vocab": ({k: v for k, v in HSSI_CONTEXT.items() if k != "@vocab"}, {}, [(None, "unreadable")]),
    "another @vocab": ({**HSSI_CONTEXT, "@vocab": "https://example.org/"}, {}, [(None, "unreadable")]),
    "a later @vocab wins": ([HSSI_CONTEXT, {"@vocab": "https://example.org/"}], {}, [(None, "unreadable")]),
    "empty context": ([], {}, [(None, "unreadable")]),
    "reset clears schema vocab": ([HSSI_CONTEXT, None], {}, [(None, "unreadable")]),
    "reset clears CodeMeta version": (["https://w3id.org/codemeta/4.0", None], {}, [(None, "unreadable")]),
    "reset clears old prefixes and inline terms": (
        [{**HSSI_CONTEXT, "jobTitle": "https://example.org/job"}, None, {"@vocab": "https://schema.org/"}],
        {},
        [_NOT_CODEMETA, *_HSSI_FOREIGN],
    ),
    "reset clears remote context": (
        ["https://example.org/context", None, HSSI_CONTEXT],
        {},
        [_NOT_CODEMETA, _PREFIX, *_HSSI_FOREIGN],
    ),
    "null prefix": ({**HSSI_CONTEXT, "codemeta": None}, {}, [_NOT_CODEMETA, *_HSSI_FOREIGN]),
    "prefix without @id": ({**HSSI_CONTEXT, "codemeta": {"@type": "@id"}}, {}, [_NOT_CODEMETA, *_HSSI_FOREIGN]),
    "prefix as a list": ({**HSSI_CONTEXT, "codemeta": ["x"]}, {}, [_NOT_CODEMETA, _PREFIX, *_HSSI_FOREIGN]),
    "@vocab as a list": ({**HSSI_CONTEXT, "@vocab": ["https://schema.org/"]}, {}, [(None, "unreadable")]),
}


@pytest.mark.parametrize(("context", "body", "expected"), VOCAB_FILES.values(), ids=VOCAB_FILES.keys())
def test_lint_reads_a_schema_org_vocab_as_codemeta_4_0(
    tmp_path: Path, context: object, body: dict[str, object], expected: list[tuple[str | None, str]]
) -> None:
    path = tmp_path / "codemeta.json"
    _write(path, json.dumps({**HSSI, "@context": context, **body}))
    found = lint_file(path.as_posix())
    assert [(f.term, f.rule) for f in found] == expected
    for f in found:
        if f.rule == "foreign-term":
            assert f.message == "not a CodeMeta 4.0 term; resolves under @vocab (schema.org)"
        elif f.rule == "context-not-codemeta":
            assert f.message == "no CodeMeta context; read as CodeMeta 4.0 because @vocab is schema.org"


@pytest.mark.parametrize(
    ("bindings", "messages"),
    [
        (
            {"codemeta": {"@id": "https://example.org/terms/"}, "schema": {"@id": "https://example.org/schema/"}},
            [
                'codemeta is "https://example.org/terms/", not a CodeMeta term namespace',
                'schema is "https://example.org/schema/", not schema.org',
            ],
        ),
        (
            {
                "codemeta": {"@id": "https://w3id.org/codemeta/terms/", "@prefix": False},
                "schema": {"@id": "https://schema.org/"},
            },
            [
                "codemeta needs @prefix: true in its object definition",
                "schema needs @prefix: true in its object definition",
            ],
        ),
        # null undefines codemeta, which must not stop the schema check after it
        (
            {"codemeta": None, "schema": "https://example.org/schema/"},
            ['schema is "https://example.org/schema/", not schema.org'],
        ),
    ],
    ids=["@id objects", "disabled prefixes", "null then schema"],
)
def test_a_prefix_bound_elsewhere_says_which_iri(bindings: dict[str, object], messages: list[str]) -> None:
    text = json.dumps({**HSSI, "@context": {**HSSI_CONTEXT, **bindings}})
    found = [(f.term, f.message) for f in lint_text(text, "codemeta.json") if f.rule == "context-prefix-mismatch"]
    assert found == [("@context", message) for message in messages]


@pytest.mark.parametrize(
    "context",
    [
        {"@vocab": ["https://schema.org/"]},
        {"@vocab": {"@id": "https://schema.org/"}},
        {"codemeta": ["https://w3id.org/codemeta/terms/"]},
        {"schema": {"@id": ["https://schema.org/"]}},
    ],
)
def test_a_context_value_of_the_wrong_shape_is_read(context: dict[str, object]) -> None:
    """A list or object where JSON-LD wants an IRI is a finding at most, never a crash."""
    text = json.dumps({"@context": ["https://w3id.org/codemeta/3.0", context], "name": "Example Toolkit"})
    assert all(f.rule != "unreadable" for f in lint_text(text, "codemeta.json"))


def test_a_typo_under_a_schema_org_vocab_keeps_its_hint() -> None:
    [finding] = [f for f in lint_text(json.dumps({**HSSI, "authors": []}), "codemeta.json") if f.term == "authors"]
    assert (finding.rule, finding.message) == (
        "foreign-term",
        "not a CodeMeta 4.0 term; resolves under @vocab (schema.org); did you mean 'author'?",
    )


def test_check_still_needs_a_codemeta_context(tmp_path: Path) -> None:
    """Only lint falls back to 4.0: write would replace the inline context, prefixes and all, with CodeMeta's."""
    _write(tmp_path / "codemeta.json", json.dumps(HSSI))
    with pytest.raises(formats.UnreadableError, match="is not CodeMeta"):
        read_doc(tmp_path, "codemeta.json", load_mapping())


def test_an_unreadable_finding_keeps_the_parser_position(tmp_path: Path) -> None:
    path = tmp_path / "codemeta.json"
    path.write_text('{\n  "name": }', encoding="utf-8")
    [found] = lint_file(str(path))
    assert (found.line, found.column, found.message) == (2, 11, "Expecting value")


@pytest.mark.parametrize("caller", ["lint", "check"])
def test_nesting_too_deep_for_the_term_walk_is_unreadable(tmp_path: Path, caller: str) -> None:
    """json.loads takes deeper nesting than the term walk, so both callers of codemeta_rules report it."""
    depth = 900
    text = _codemeta()[:-1] + ', "author": ' + '{"@type": "Person", "affiliation": ' * depth + '"x"' + "}" * depth + "}"
    json.loads(text)  # the parser takes it: the walk is what gives up
    path = tmp_path / "codemeta.json"
    path.write_text(text, encoding="utf-8")
    if caller == "lint":
        assert [(f.rule, f.message) for f in lint_file(str(path))] == [("unreadable", "metadata is nested too deeply")]
    else:
        with pytest.raises(formats.UnreadableError) as raised:
            read_doc(tmp_path, "codemeta.json", load_mapping())
        assert str(raised.value) == "codemeta.json: metadata is nested too deeply"


@pytest.mark.parametrize(
    ("make", "message"),
    [
        pytest.param(
            getattr(os, "mkfifo", None),
            "not a regular file",  # a FIFO would block the read
            id="fifo",
            marks=pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs FIFOs"),
        ),
        pytest.param(os.mkdir, "cannot read: Is a directory", id="directory-by-list"),
        pytest.param(lambda _: None, "cannot read: No such file or directory", id="missing"),
    ],
)
def test_a_path_that_is_not_a_file_is_unreadable(tmp_path: Path, make: Callable[[Path], object], message: str) -> None:
    path = tmp_path / "x.json"
    make(path)
    assert [(f.rule, f.message) for f in lint_file(str(path))] == [("unreadable", message)]


def test_lint_walks_a_directory(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    code, out, _ = run("lint", "--json")
    report = json.loads(out)
    assert code == 1
    severities = [RULES[rule].severity for _, found in FILES.values() for _, rule in found]
    counts = {s: severities.count(s) for s in ("error", "warning", "info")}
    assert report["summary"] == {
        "files": len(FILES),
        "errors": counts["error"],
        "warnings": counts["warning"],
        "info": 0,
    }
    jsonschema.validate(report, OUTPUT_SCHEMA)
    expected = sorted((f"{name}/codemeta.json", rule) for name, (_, found) in FILES.items() for _, rule in found)
    assert sorted((f["file"], f["rule"]) for f in report["findings"]) == expected


def test_lint_exits_0_on_warnings_only(tmp_path: Path, run: "Run") -> None:
    path = tmp_path / "codemeta.json"
    _write(path, FILES["prefixed"][0])
    code, out, _ = run("lint", str(path))
    assert code == 0
    assert out.endswith("0 errors, 1 warning in 1 file\n")


def test_lint_discovers_and_checks_a_mixed_batch(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    files = {
        "CITATION.cff": "cff-version: 1.1.0\n",
        "codemeta.json": _codemeta(licence="MIT"),
        "pyproject.toml": "[project\n",
        "typst.toml": '[package]\nname = "lensgrind"\nversion = "1.0.0"\n',
        "arbitrary.json": "{",
        "citation.bib": "{",
        ".citesync.toml": "[",
    }
    for name, content in files.items():
        _write(tmp_path / name, content)
    hidden = tmp_path / ".hidden"
    hidden.mkdir()
    _write(hidden / "package.json", "{")
    code, out, err = run("lint", "--format", "jsonl")
    assert (code, err) == (1, "")
    lines = [json.loads(line) for line in out.splitlines()]
    assert [(line["file"], [f["rule"] for f in line["findings"]]) for line in lines] == [
        ("CITATION.cff", ["unreadable"]),
        ("codemeta.json", ["unknown-term"]),
        ("pyproject.toml", ["unreadable"]),
        ("typst.toml", []),
    ]
    [toml] = lines[2]["findings"]
    assert (toml["line"], toml["column"]) == (1, 9)


@pytest.mark.parametrize(
    "paths",
    [(), ("packages/app/node_modules",), ("packages/app/node_modules/lensgrind/package.json",)],
    ids=["default-scan", "explicit-directory", "explicit-file"],
)
def test_lint_skips_dependency_directories_unless_named(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, paths: tuple[str, ...]
) -> None:
    monkeypatch.chdir(tmp_path)
    dependency = Path("packages/app/node_modules/lensgrind/package.json")
    dependency.parent.mkdir(parents=True)
    _write(dependency, "{")
    _write(Path("packages/app/package.json"), '{"name": "lensgrind-app"}')

    code, out, err = run("lint", "--format", "jsonl", *paths)

    expected = [(dependency.as_posix(), ["unreadable"])] if paths else [("packages/app/package.json", [])]
    assert (code, err) == (int(bool(paths)), "")
    lines = [json.loads(line) for line in out.splitlines()]
    assert [(line["file"], [finding["rule"] for finding in line["findings"]]) for line in lines] == expected


def test_lint_accepts_every_canonical_metadata_filename(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.chdir(tmp_path)
    core_metadata = "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.0\n"
    julia = 'name = "Lensgrind"\nversion = "1.0.0"\n'
    quarto = "title: Lensgrind\nversion: 1.0.0\n"
    samples = {
        ".zenodo.json": '{"title": "Lens Grind"}',
        "CITATION.cff": "cff-version: 1.2.0\ntitle: Lensgrind\nversion: 1.0.0\n",
        "Cargo.toml": '[package]\nname = "lensgrind"\nversion = "1.0.0"\n',
        "DESCRIPTION": "Package: lensgrind\nVersion: 1.0.0\n",
        "JuliaProject.toml": julia,
        "METADATA": core_metadata,
        "PKG-INFO": core_metadata,
        "Project.toml": julia,
        "_extension.yaml": quarto,
        "_extension.yml": quarto,
        "codemeta.json": _codemeta(name="Lensgrind", version="2.0.0"),
        "composer.json": '{"name": "optics/lensgrind"}',
        "croissant.json": '{"@type": "sc:Dataset", "name": "Lens shapes"}',
        "dataset.codemeta.json": _codemeta(name="Lens shapes", **{"@type": "Dataset"}),
        "package.json": '{"name": "lensgrind", "version": "1.0.0"}',
        "pom.xml": "<project><artifactId>lensgrind</artifactId></project>",
        "pyproject.toml": '[project]\nname = "lensgrind"\nversion = "1.0.0"\n',
        "ro-crate-metadata.json": '{"@graph": [{"@id": "./", "@type": "Dataset", "name": "Lens shapes"}]}',
        "typst.toml": '[package]\nname = "lensgrind"\nversion = "1.0.0"\n',
    }
    assert set(samples) == formats.FORMAT_OF.keys() | {"dataset.codemeta.json"}
    for name, content in samples.items():
        _write(tmp_path / name, content)
    code, out, err = run("lint", "--format", "jsonl")
    assert (code, err) == (0, "")
    assert [json.loads(line) for line in out.splitlines()] == [
        {"file": name, "findings": []} for name in sorted(samples)
    ]


@pytest.mark.parametrize(("name", "rules"), [("package.json", []), ("dataset.codemeta.json", ["unknown-term"])])
def test_lint_uses_the_named_format(tmp_path: Path, name: str, rules: list[str]) -> None:
    path = tmp_path / name
    _write(path, _codemeta(licence="MIT"))
    assert [finding.rule for finding in lint_file(str(path))] == rules


@pytest.mark.parametrize(
    ("name", "content", "diagnostic"),
    [
        ("_extension.yaml", "author: [Ada, Grace]\n", "author holds a list"),
        ("ro-crate-metadata.json", '{"@graph": []}', "no root data entity"),
        ("METADATA", "Metadata-Version: 2.6\nName: lensgrind\n", "Version"),
    ],
)
def test_lint_reports_errors_from_metadata_adapters(tmp_path: Path, name: str, content: str, diagnostic: str) -> None:
    path = tmp_path / name
    _write(path, content)
    [finding] = lint_file(str(path))
    assert (finding.file, finding.rule) == (path.as_posix(), "unreadable")
    assert diagnostic in finding.message


@pytest.mark.parametrize(
    ("name", "content", "position"),
    [
        ("METADATA", "Metadata-Version: 2.6\nName: lensgrind\nVersion: " + "1" * 10_000, (None, None)),
        (
            "METADATA",
            "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.0\nAuthor-email: " + "(" * 2_000 + "x" + ")" * 2_000,
            (None, None),
        ),
        ("Project.toml", "version = " + "1" * 10_000, (None, None)),
        ("JuliaProject.toml", "[package\n", (1, 9)),
    ],
    ids=["oversized-version-number", "deep-address-comments", "oversized-toml-number", "bad-julia-toml"],
)
def test_lint_continues_after_unusable_import(
    tmp_path: Path, run: "Run", name: str, content: str, position: tuple[int | None, int | None]
) -> None:
    bad = tmp_path / name
    good = tmp_path / "package.json"
    _write(bad, content + "\n")
    _write(good, '{"name": "lensgrind"}')
    code, out, err = run("lint", "--format", "jsonl", str(bad), str(good))
    assert (code, err) == (1, "")
    failure, success = map(json.loads, out.splitlines())
    assert failure["file"] == bad.as_posix()
    [finding] = failure["findings"]
    assert finding["rule"] == "unreadable"
    assert (finding.get("line"), finding.get("column")) == position
    assert success == {"file": good.as_posix(), "findings": []}


def test_lint_reports_import_omissions_as_warnings(tmp_path: Path, run: "Run") -> None:
    path = tmp_path / "METADATA"
    _write(path, "Metadata-Version: 2.6\nName: lensgrind\nVersion: 1.0\nLicense: Custom lab terms\n")
    code, out, err = run("lint", "--json", "-q", str(path))
    assert (code, err) == (0, "")
    [finding] = json.loads(out)["findings"]
    assert (finding["file"], finding["rule"], finding["term"], finding["severity"]) == (
        path.as_posix(),
        "metadata-omitted",
        "license",
        "warning",
    )


def test_lint_does_not_read_parent_cargo_manifests(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    (tmp_path / "member").mkdir()
    _write(tmp_path / "Cargo.toml", "[workspace\n")
    _write(tmp_path / "member" / "Cargo.toml", '[package]\nname = "lensgrind"\nversion.workspace = true\n')
    code, out, err = run("lint", "--format", "jsonl", "member/Cargo.toml")
    assert (code, err) == (0, "")
    assert json.loads(out) == {"file": "member/Cargo.toml", "findings": []}


@pytest.mark.parametrize("has_zenodo", [True, False])
def test_lint_does_not_depend_on_zenodo_sibling(tmp_path: Path, *, has_zenodo: bool) -> None:
    path = tmp_path / "CITATION.cff"
    _write(path, "cff-version: 1.2.0\ntitle: Lensgrind\nlicense: [MIT, BSD-3-Clause]\n")
    if has_zenodo:
        _write(tmp_path / ".zenodo.json", "{")
    assert lint_file(str(path)) == []


def test_jsonl_prints_one_line_per_file(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    code, out, _ = run("lint", "--format", "jsonl", "valid", "typo")
    assert code == 1
    lines = [json.loads(line) for line in out.splitlines()]
    assert [(line["file"], [f["rule"] for f in line["findings"]]) for line in lines] == [
        ("valid/codemeta.json", []),
        ("typo/codemeta.json", ["unknown-term"]),
    ]


def test_jsonl_walks_directories_in_order(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    _, out, _ = run("lint", "--format", "jsonl")
    assert [json.loads(line)["file"] for line in out.splitlines()] == [f"{n}/codemeta.json" for n in sorted(FILES)]


def test_a_path_named_twice_is_linted_once(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    _, out, _ = run("lint", "--json", "typo", "typo/codemeta.json", "./typo/codemeta.json")
    assert json.loads(out)["summary"]["files"] == 1


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_dotdot_through_a_symlink_is_another_file(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    """``alias/../good.json`` is ``actual/good.json`` when ``alias`` points at ``actual/sub``, not ``good.json``."""
    (tmp_path / "actual" / "sub").mkdir(parents=True)
    (tmp_path / "good.json").write_text(_codemeta(), encoding="utf-8")
    (tmp_path / "actual" / "good.json").write_text("{", encoding="utf-8")
    (tmp_path / "alias").symlink_to(tmp_path / "actual" / "sub")
    monkeypatch.chdir(tmp_path)
    code, out, _ = run("lint", "--json", "good.json", "alias/../good.json")
    assert (code, json.loads(out)["summary"]["files"]) == (1, 2)


@pytest.mark.skipif(os.name != "posix" or os.geteuid() == 0, reason="needs POSIX permissions and a non-root user")
def test_a_directory_it_cannot_list_is_unreadable(tmp_path: Path, run: "Run") -> None:
    locked = _corpus(tmp_path) / "locked"
    locked.mkdir()
    locked.chmod(0)
    try:
        _, out, _ = run("lint", "--json", str(tmp_path))
    finally:
        locked.chmod(0o700)
    found = [(f["file"], f["message"]) for f in json.loads(out)["findings"] if f["file"] == str(locked)]
    assert found == [(str(locked), "cannot list: Permission denied")]


def _write_or_skip(path: Path, text: str) -> None:
    """Write a file whose name the file system may refuse, as APFS refuses names that aren't UTF-8."""
    try:
        path.write_text(text, encoding="utf-8")
    except OSError as error:
        if sys.platform != "darwin":
            raise
        pytest.skip(f"the file system refuses the name: {error}")


@pytest.mark.skipif(os.name != "posix", reason="POSIX file names are bytes")
def test_a_file_name_that_is_not_utf8_is_printed_escaped(tmp_path: Path, run: "Run") -> None:
    name = os.fsdecode(b"\xff.json")
    _write_or_skip(tmp_path / name, "{")
    code, out, _ = run("lint", str(tmp_path / name))
    assert code == 1
    assert "\\xff.json:1:2: error[unreadable]" in out


def test_files_from(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("sys.stdin", _stdin(b"typo/codemeta.json\n\nmissing.json\n"))
    code, out, _ = run("lint", "--json", "--files-from", "-", "valid")
    assert code == 1
    found = [(f["file"], f["rule"]) for f in json.loads(out)["findings"]]
    assert found == [("missing.json", "unreadable"), ("typo/codemeta.json", "unknown-term")]


@pytest.mark.skipif(os.name != "posix", reason="select() needs to support subprocess pipes")
def test_jsonl_reads_paths_before_stdin_closes(tmp_path: Path) -> None:
    (tmp_path / "first.json").write_text(_codemeta(), encoding="utf-8")
    command = [sys.executable, "-m", "citesync", "lint", "--format", "jsonl", "--files-from", "-"]
    with subprocess.Popen(  # noqa: S603 - fixed command
        command, cwd=tmp_path, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    ) as proc:
        assert proc.stdin is not None
        assert proc.stdout is not None
        try:
            proc.stdin.write(b"first.json\n")
            proc.stdin.flush()
            ready, _, _ = select.select([proc.stdout], [], [], 5)
            assert ready, "lint did not emit a record while stdin stayed open"
            assert json.loads(os.read(proc.stdout.fileno(), 4096)) == {"file": "first.json", "findings": []}
            proc.stdin.write(b"missing.json\n")
            remaining, err = proc.communicate(timeout=5)
            second = json.loads(remaining)
            assert second["file"] == "missing.json"
            assert [f["rule"] for f in second["findings"]] == ["unreadable"]
            assert (proc.returncode, err) == (1, b"")
        finally:
            if proc.poll() is None:
                proc.kill()


def test_an_empty_files_from_list_lints_nothing(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("sys.stdin", _stdin(b""))
    code, out, _ = run("lint", "--json", "--files-from", "-")
    assert (code, json.loads(out)["summary"]["files"]) == (0, 0)


@pytest.mark.parametrize("fmt", ["json", "github", "sarif"])
def test_a_nul_byte_in_the_list_is_one_unreadable_path(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, fmt: str
) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("sys.stdin", _stdin(b"a\0b\nvalid/codemeta.json\nnot-json/codemeta.json\n"))
    code, out, _ = run("lint", "--format", fmt, "--files-from", "-")
    assert code == 1
    assert out.count("unreadable") >= 2  # both bad paths reach the report, in every format


@pytest.mark.parametrize("fmt", ["jsonl", "sarif"])
def test_a_nul_path_with_dotdot_does_not_stop_lint(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, fmt: str
) -> None:
    monkeypatch.chdir(tmp_path)
    bad = "folder/../missing\0name/codemeta.json"
    _write(tmp_path / "later.json", _codemeta(licence="MIT"))
    monkeypatch.setattr("sys.stdin", _stdin(f"{bad}\nlater.json\n".encode()))
    code, out, err = run("lint", "--format", fmt, "--files-from", "-")
    assert (code, err) == (1, "")
    if fmt == "jsonl":
        first, second = map(json.loads, out.splitlines())
        assert (first["file"], first["findings"][0]["rule"]) == (bad, "unreadable")
        assert (second["file"], second["findings"][0]["rule"]) == ("later.json", "unknown-term")
    else:
        results = json.loads(out)["runs"][0]["results"]
        assert {result["ruleId"] for result in results} == {"unreadable", "unknown-term"}


@pytest.mark.skipif(sys.platform == "win32", reason="Windows drops trailing spaces from file names")
def test_files_from_splits_only_at_newlines(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    """U+2028 and a name of spaces are file names, not separators or blank lines."""
    for name in ("a\u2028b.json", "   "):
        (tmp_path / name).write_text(_codemeta(), encoding="utf-8")
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr("sys.stdin", _stdin("a\u2028b.json\n   \n\n".encode()))
    code, out, _ = run("lint", "--json", "--files-from", "-")
    assert (code, json.loads(out)["summary"]) == (0, {"files": 2, "errors": 0, "warnings": 0, "info": 0})


@pytest.mark.skipif(os.name != "posix", reason="POSIX file names are bytes")
@pytest.mark.parametrize("source", ["stdin", "file"])
def test_files_from_reads_any_file_name_and_crlf(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, source: str
) -> None:
    """A name that isn't UTF-8 is linted, not a reason to stop; a CRLF list reads the same from stdin or a file."""
    _write_or_skip(tmp_path / os.fsdecode(b"x\xff.json"), _codemeta())
    (tmp_path / "v.json").write_text(_codemeta(), encoding="utf-8")
    listing = b"x\xff.json\r\nv.json\r\n\r\n"
    monkeypatch.chdir(tmp_path)
    if source == "stdin":
        monkeypatch.setattr("sys.stdin", _stdin(listing))
        args = ["-"]
    else:
        (tmp_path / "list.txt").write_bytes(listing)
        args = ["list.txt"]
    code, out, _ = run("lint", "--json", "--files-from", *args)
    assert (code, json.loads(out)["summary"]["files"]) == (0, 2)


@pytest.mark.parametrize("source", ["stdin", "file"])
def test_a_list_name_windows_cannot_decode_is_a_clear_error(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, source: str
) -> None:
    """Windows decodes file names strictly, so a list holding one that isn't UTF-8 can't be read."""
    if sys.platform != "win32":
        monkeypatch.setattr(os, "fsdecode", lambda name: name.decode("utf-8", "surrogatepass"))
    listing = b"x\xff.json\n"
    monkeypatch.chdir(tmp_path)
    if source == "stdin":
        monkeypatch.setattr("sys.stdin", _stdin(listing))
        args = ["-"]
    else:
        (tmp_path / "list.txt").write_bytes(listing)
        args = ["list.txt"]
    code, _, err = run("lint", "--files-from", *args)
    assert (code, f"{args[0]}: cannot read the list of paths" in err) == (3, True), err


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks and FIFOs")
@pytest.mark.parametrize("name", ["codemeta.json", "CITATION.cff"])
def test_a_walked_metadata_path_that_is_not_a_file_is_unreadable(tmp_path: Path, run: "Run", name: str) -> None:
    """A symlink could point outside the corpus, so it is reported, not followed; a FIFO would block the read."""
    (tmp_path / "outside.json").write_text('{"secret_key_name": 1}', encoding="utf-8")
    for subdir in ("link", "fifo"):
        (tmp_path / "corpus" / subdir).mkdir(parents=True)
    (tmp_path / "corpus" / "link" / name).symlink_to(tmp_path / "outside.json")
    os.mkfifo(tmp_path / "corpus" / "fifo" / name)
    code, out, _ = run("lint", "--json", str(tmp_path / "corpus"))
    assert code == 1
    assert "secret_key_name" not in out
    found = sorted((Path(f["file"]).parent.name, f["rule"], f["message"]) for f in json.loads(out)["findings"])
    assert found == [
        ("fifo", "unreadable", "not a regular file"),
        ("link", "unreadable", "a symlink, not followed in a directory"),
    ]


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize("dir_first", [False, True])
def test_an_explicit_symlink_uses_the_named_format(tmp_path: Path, run: "Run", *, dir_first: bool) -> None:
    (tmp_path / "corpus").mkdir()
    _write(tmp_path / "outside.txt", "cff-version: 1.2.0\ntitle: Lensgrind\n")
    path = tmp_path / "corpus" / "CITATION.cff"
    path.symlink_to(tmp_path / "outside.txt")
    operands = (path.parent, path) if dir_first else (path, path.parent)
    code, out, err = run("lint", "--format", "jsonl", *(str(p) for p in operands))
    assert (code, err) == (0, "")
    assert json.loads(out) == {"file": path.as_posix(), "findings": []}


def test_lint_continues_if_an_explicit_path_cannot_be_statted(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch
) -> None:
    bad = tmp_path / "missing" / "Cargo.toml"
    good = tmp_path / "package.json"
    _write(good, '{"name": "lensgrind"}')
    is_dir = Path.is_dir

    def blocked(path: Path) -> bool:
        if path == bad:
            raise PermissionError
        return is_dir(path)

    monkeypatch.setattr(Path, "is_dir", blocked)
    code, out, err = run("lint", "--format", "jsonl", str(bad), str(good))
    assert (code, err) == (1, "")
    failure, success = map(json.loads, out.splitlines())
    assert failure["file"] == bad.as_posix()
    assert [finding["rule"] for finding in failure["findings"]] == ["unreadable"]
    assert success == {"file": good.as_posix(), "findings": []}


@pytest.mark.parametrize("args", [["rules"], ["lint", "--json", "--files-from", "/nonexistent"]])
def test_a_reader_that_closes_at_once_gets_141_and_no_traceback(args: list[str]) -> None:
    """Output small enough for the buffer is flushed at exit, where a closed pipe used to give exit 120."""
    read, write = os.pipe()
    os.close(read)
    with os.fdopen(write, "wb") as stdout:
        proc = subprocess.run(  # noqa: S603 - fixed command
            [sys.executable, "-m", "citesync", *args],
            stdout=stdout,
            stderr=subprocess.PIPE,
            check=False,
        )
    assert (proc.returncode, proc.stderr) == (141, b"")


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_a_symlink_reached_twice_is_reported_once(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "d").mkdir()
    (tmp_path / "d" / "codemeta.json").symlink_to(tmp_path / "missing.json")
    _, out, _ = run("lint", "--json", str(tmp_path), str(tmp_path / "d"))
    assert len(json.loads(out)["findings"]) == 1


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize(
    ("args", "listing", "status"),
    [
        (["corpus", "corpus/codemeta.json"], b"", 0),
        (["corpus/codemeta.json", "corpus"], b"", 0),
        (["--files-from", "-"], b"corpus\ncorpus/codemeta.json\n", 1),
        (["--files-from", "-"], b"corpus/codemeta.json\ncorpus\n", 0),
    ],
    ids=["argv-dir-first", "argv-link-first", "stdin-dir-first", "stdin-link-first"],
)
def test_symlink_precedence(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, args: list[str], listing: bytes, status: int
) -> None:
    (tmp_path / "corpus").mkdir()
    (tmp_path / "valid.json").write_text(_codemeta(), encoding="utf-8")
    (tmp_path / "corpus" / "codemeta.json").symlink_to(tmp_path / "valid.json")
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr("sys.stdin", _stdin(listing))
    code, out, err = run("lint", "--format", "jsonl", *args)
    assert (code, err) == (status, "")
    row = json.loads(out)
    assert row["file"] == "corpus/codemeta.json"
    assert [f["rule"] for f in row["findings"]] == (["unreadable"] if status else [])


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize(
    ("cwd", "args"),
    [
        ("corpus", ["..", "codemeta.json"]),
        ("corpus", ["../corpus", "./codemeta.json"]),
        (".", ["corpus", "corpus/../corpus/codemeta.json"]),
        (".", ["corpus/..", "corpus/codemeta.json"]),
    ],
)
def test_a_named_symlink_wins_whatever_the_spelling(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, cwd: str, args: list[str]
) -> None:
    (tmp_path / "corpus").mkdir()
    (tmp_path / "valid.json").write_text(_codemeta(), encoding="utf-8")
    (tmp_path / "corpus" / "codemeta.json").symlink_to(tmp_path / "valid.json")
    monkeypatch.chdir(tmp_path / cwd)
    code, out, err = run("lint", "--format", "jsonl", *args)
    rows = [json.loads(line) for line in out.splitlines()]
    assert (code, err) == (0, "")
    assert [row["findings"] for row in rows if "codemeta" in row["file"]] == [[]]


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize("absolute", ["corpus", "corpus/codemeta.json"])
@pytest.mark.parametrize("directory_first", [False, True])
def test_positional_symlink_precedence_mixes_absolute_and_relative_paths(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, absolute: str, *, directory_first: bool
) -> None:
    (tmp_path / "corpus").mkdir()
    (tmp_path / "valid.json").write_text(_codemeta(), encoding="utf-8")
    (tmp_path / "corpus" / "codemeta.json").symlink_to(tmp_path / "valid.json")
    monkeypatch.chdir(tmp_path)

    paths = ["corpus", "corpus/codemeta.json"]
    paths[paths.index(absolute)] = (tmp_path / absolute).as_posix()
    if not directory_first:
        paths.reverse()
    code, out, err = run("lint", "--format", "jsonl", *paths)
    assert (code, err) == (0, "")
    assert json.loads(out) == {"file": paths[1 if directory_first else 0], "findings": []}


def test_an_empty_directory_says_so(tmp_path: Path, run: "Run") -> None:
    code, _, err = run("lint", str(tmp_path))
    assert code == 0
    assert "no supported metadata file found to lint" in err


@pytest.mark.skipif(os.name != "posix", reason="needs control characters in file names")
def test_a_file_name_is_escaped_for_github(tmp_path: Path, run: "Run") -> None:
    """ESC is written out; a newline stays a percent escape, which GitHub decodes back to the real path."""
    name = "a\x1b[31m\nb.json"
    (tmp_path / name).write_text("{", encoding="utf-8")
    code, out, _ = run("lint", "--format", "github", str(tmp_path / name))
    assert code == 1
    assert "\x1b" not in out
    assert "a\\x1b[31m%0Ab.json" in out


@pytest.mark.parametrize("fmt", ["text", "json", "github", "sarif", "jsonl"])
def test_lint_stops_quietly_when_the_reader_does(tmp_path: Path, fmt: str) -> None:
    for n in range(3000):
        (tmp_path / f"{n:04}").mkdir()
        (tmp_path / f"{n:04}" / "codemeta.json").write_text('{"x": 1}', encoding="utf-8")
    command = [sys.executable, "-m", "citesync", "lint", "--format", fmt, str(tmp_path)]
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:  # noqa: S603 - fixed command
        assert proc.stdout is not None
        assert proc.stderr is not None
        proc.stdout.readline()
        proc.stdout.close()
        err = proc.stderr.read()
    assert (proc.returncode, err) == (141, b"")


@pytest.mark.parametrize("fmt", ["github", "sarif"])
def test_code_scanning_paths_are_relative_to_the_repo(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, fmt: str
) -> None:
    (tmp_path / ".git").mkdir()
    (tmp_path / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    _corpus(tmp_path / "sub")
    monkeypatch.chdir(tmp_path / "sub" / "valid")
    _, out, _ = run("lint", "--format", fmt, str(tmp_path / "sub" / "typo"), "../not-json")
    assert "sub/typo/codemeta.json" in out
    assert "sub/not-json/codemeta.json" in out
    assert str(tmp_path) not in out
    assert ".." not in out


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks and POSIX file names as bytes")
def test_sarif_lint_locations_name_the_original_file(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / ".git").mkdir()
    (tmp_path / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (tmp_path / "corpus").mkdir()
    odd_name = os.fsdecode(b"name-\xff.json")
    _write_or_skip(tmp_path / odd_name, "{")
    (tmp_path / "valid.json").write_text(_codemeta(), encoding="utf-8")
    (tmp_path / "corpus" / "codemeta.json").symlink_to(tmp_path / "valid.json")
    monkeypatch.chdir(tmp_path)

    code, out, err = run("lint", "--format", "sarif", "corpus", odd_name)
    assert (code, err) == (1, "")
    results = json.loads(out)["runs"][0]["results"]
    assert {r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] for r in results} == {
        "corpus/codemeta.json",
        "name-%FF.json",
    }


@pytest.mark.parametrize(
    ("shown", "limit", "note"),
    [
        (100, 1000, ""),
        (1, 1000, "GitHub code scanning shows only the top 1 by severity"),
        (1, 2, "GitHub code scanning refuses a run with more than 2"),
    ],
    ids=["under", "over-shown", "over-limit"],
)
def test_sarif_says_when_github_would_drop_results(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, shown: int, limit: int, note: str
) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("citesync.cli._SARIF_SHOWN", shown)
    monkeypatch.setattr("citesync.cli._SARIF_LIMIT", limit)
    _, out, err = run("lint", "--format", "sarif")
    assert len(json.loads(out)["runs"][0]["results"]) > 2  # the corpus has more results than either cap
    assert note in err if note else err == ""


def test_lint_help_has_its_own_exit_codes(run: "Run", capsys: pytest.CaptureFixture[str]) -> None:
    with pytest.raises(SystemExit):
        run("lint", "--help")
    out = capsys.readouterr().out
    assert "--files-from list can't be read" in out
    assert "a bad config" not in out
    assert "--verbose" not in out


def test_an_unreadable_files_from_list_cannot_run(tmp_path: Path, run: "Run") -> None:
    code, _, err = run("lint", "--files-from", str(tmp_path / "nope"))
    assert code == 3
    assert "cannot read the list of paths" in err


def test_a_folder_named_like_a_metadata_file_is_walked_not_read(tmp_path: Path) -> None:
    from citesync.lint import _under  # noqa: PLC0415

    (tmp_path / "codemeta.json").mkdir()
    (tmp_path / "codemeta.json" / "CITATION.cff").write_text("cff-version: 1.2.0\n", encoding="utf-8")
    assert [path for path, _ in _under(str(tmp_path))] == [(tmp_path / "codemeta.json" / "CITATION.cff").as_posix()]


@pytest.mark.parametrize(
    "linked_marker",
    [False, pytest.param(True, marks=pytest.mark.skipif(os.name != "posix", reason="needs symlinks"))],
)
def test_venv_is_skipped_during_walk_but_explicit_files_still_work(
    tmp_path: Path, run: "Run", *, linked_marker: bool
) -> None:
    venv = tmp_path / "example-environment"
    venv.mkdir()
    marker = venv / "pyvenv.cfg"
    content = "include-system-site-packages = false\n"
    if linked_marker:
        target = tmp_path / "venv-settings.cfg"
        _write(target, content)
        marker.symlink_to(target)
    else:
        _write(marker, content)
    venv_file = venv / "lib" / "docs" / "DESCRIPTION"
    venv_file.parent.mkdir(parents=True)
    _write(venv_file, "not a description file")
    repo_file = tmp_path / "docs" / "DESCRIPTION"
    repo_file.parent.mkdir()
    _write(repo_file, "Package: lensgrind\n")
    for args, files in [([tmp_path], [repo_file]), ([venv_file], [venv_file])]:
        _, out, _ = run("lint", "--format", "jsonl", *(str(path) for path in args))
        assert [json.loads(line)["file"] for line in out.splitlines()] == [path.as_posix() for path in files]


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize("fmt", ["json", "jsonl", "text", "github", "sarif"])
def test_walked_symlink_explains_how_to_lint_it(tmp_path: Path, run: "Run", fmt: str) -> None:
    (tmp_path / "codemeta.json").symlink_to(tmp_path / "other.json")
    _, out, _ = run("lint", "--format", fmt, str(tmp_path))
    hint = "Name the symlink explicitly to lint it."
    if fmt in {"json", "jsonl"}:
        assert json.loads(out)["findings"][0]["help"] == hint
    else:
        assert hint in out


def test_jsonl_records_match_the_schema(tmp_path: Path, run: "Run") -> None:
    _, out, _ = run("lint", "--format", "jsonl", str(tmp_path / "missing.json"))
    record = json.loads(out)
    # The envelope's constraints do not apply to a JSONL record.
    validator = jsonschema.Draft202012Validator({"$defs": OUTPUT_SCHEMA["$defs"], "$ref": "#/$defs/jsonl_record"})
    validator.validate(record)
    assert not validator.is_valid({"file": record["file"]})
    assert not validator.is_valid({"file": record["file"], "findings": [{}]})


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_dotdot_keys_follow_directory_symlinks_but_keep_the_leaf(tmp_path: Path) -> None:
    (tmp_path / "actual" / "sub").mkdir(parents=True)
    (tmp_path / "actual" / "codemeta.json").symlink_to(tmp_path / "other.json")
    (tmp_path / "alias").symlink_to(tmp_path / "actual" / "sub", target_is_directory=True)
    assert Path(_key("alias/..", str(tmp_path))) == tmp_path / "actual"
    assert Path(_key("alias/../codemeta.json", str(tmp_path))) == tmp_path / "actual" / "codemeta.json"
