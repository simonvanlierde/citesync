"""Every fixture file reads into the record written by hand in its directory's record.json."""

import json
import os
from collections.abc import Callable
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from hypothesis import given
from hypothesis import strategies as st

from citesync.errors import CheckError, UnreadableError
from citesync.formats import (
    FORMAT_OF,
    Doc,
    Person,
    _list_keys,
    _off_range,
    _read_term,
    _term,
    _types,
    _walk,
    dangling_roles,
    format_of,
    given_family,
    load,
    locate,
    parse_data,
    person,
    read_doc,
    read_standalone_text,
    read_text,
)
from citesync.mapping import PEOPLE, Vocabulary, load_mapping

if TYPE_CHECKING:
    from tests.conftest import Run

FIXTURES = Path(__file__).parent / "fixtures"
CASES = [
    (repo.name, rel, expected)
    for repo in sorted(FIXTURES.glob("*/"))
    for rel, expected in json.loads((repo / "record.json").read_text(encoding="utf-8")).items()
]


def _person(person: Person) -> dict[str, str]:
    fields = {"name": person.name, "givenName": person.given, "familyName": person.family, "@id": person.orcid}
    return {key: value for key, value in fields.items() if value is not None}


def _plain(doc: Doc) -> dict[str, object]:
    record = {
        term: [_person(p) for p in value] if term in PEOPLE else list(value) if isinstance(value, tuple) else value
        for term, value in doc.record.items()
    }
    return {"format": doc.format, "version": doc.version, "release": doc.release, "record": record}


@pytest.mark.parametrize(("repo", "rel", "expected"), CASES, ids=[f"{r}/{p}" for r, p, _ in CASES])
def test_reads_fixture(repo: str, rel: str, expected: dict[str, object], update_expected: Callable[..., bool]) -> None:
    actual = _plain(read_doc(FIXTURES / repo, rel, load_mapping()))
    # Equal records stay as written, so a changed key order doesn't show up as a diff.
    if actual != expected and update_expected(FIXTURES / repo / "record.json", lambda d: d.__setitem__(rel, actual)):
        return
    assert actual == expected


def test_every_fixture_file_has_a_record() -> None:
    """record.json lists every metadata file in the fixture, so none goes unread."""
    names = {"CITATION.cff", "codemeta.json", ".zenodo.json", "pyproject.toml", "Cargo.toml", "package.json"}
    on_disk = {
        (repo.name, path.relative_to(repo).as_posix())
        for repo in FIXTURES.glob("*/")
        for path in repo.rglob("*")
        if path.name in names
    }
    assert on_disk == {(repo, rel) for repo, rel, _ in CASES}


@pytest.mark.parametrize("blank", ['doi: ""\n', "doi:\n"])
def test_a_blank_alternative_gives_way_to_the_next(blank: str, tmp_path: Path) -> None:
    ids = "identifiers:\n  - {type: doi, value: 10.5281/zenodo.1}\n"
    cff = "cff-version: 1.2.0\nmessage: m\ntitle: x\n" + blank + ids
    (tmp_path / "CITATION.cff").write_text(cff, encoding="utf-8")
    assert read_doc(tmp_path, "CITATION.cff", load_mapping()).record["identifier"] == "10.5281/zenodo.1"


def test_cargo_member_without_workspace_drops_inherited_keys(tmp_path: Path) -> None:
    (tmp_path / "Cargo.toml").write_text('[package]\nname = "x"\nversion.workspace = true\n', encoding="utf-8")
    assert read_doc(tmp_path, "Cargo.toml", load_mapping()).record == {"name": "x"}


def test_key_of_the_wrong_shape_is_unreadable(tmp_path: Path) -> None:
    (tmp_path / "Cargo.toml").write_text('package = "x"\n', encoding="utf-8")
    with pytest.raises(UnreadableError, match="unexpected shape"):
        read_doc(tmp_path, "Cargo.toml", load_mapping())


def test_npm_person_string_and_codemeta_single_author(tmp_path: Path) -> None:
    (tmp_path / "package.json").write_text(
        '{"author": "Ada Lovelace <ada@example.org> (https://example.org)", "repository": "git+https://h/x.git"}',
        encoding="utf-8",
    )
    record = read_doc(tmp_path, "package.json", load_mapping()).record
    assert record == {"author": (Person("Ada Lovelace"),), "codeRepository": "https://h/x"}
    (tmp_path / "codemeta.json").write_text(
        '{"@context": ["https://w3id.org/codemeta/3.1", "https://schema.org"],'
        ' "author": {"givenName": "Ada", "familyName": "Lovelace"}}',
        encoding="utf-8",
    )
    doc = read_doc(tmp_path, "codemeta.json", load_mapping())
    assert (doc.version, doc.record["author"]) == ("3.1", (Person("Ada Lovelace", "Ada", "Lovelace"),))


def _read(tmp_path: Path, name: str, text: str) -> dict:
    (tmp_path / name).write_text(text, encoding="utf-8")
    return read_doc(tmp_path, name, load_mapping()).record


CFF = "cff-version: 1.2.0\nmessage: m\ntitle: x\n"


def test_cff_name_particle_suffix_and_entity(tmp_path: Path) -> None:
    record = _read(
        tmp_path,
        "CITATION.cff",
        CFF + "authors:\n"
        "  - {given-names: Simon, name-particle: van, family-names: Lierde}\n"
        "  - {given-names: Martin, family-names: King, name-suffix: Jr.}\n"
        "  - {name: ACME Lab}\n",
    )
    assert [p.name for p in record["author"]] == ["Simon van Lierde", "Martin King Jr.", "ACME Lab"]
    zenodo = _read(tmp_path, ".zenodo.json", '{"creators": [{"name": "van Lierde, Simon"}, {"name": "ACME Lab"}]}')
    assert [p.name for p in zenodo["author"]] == ["Simon van Lierde", "ACME Lab"]


def test_cff_scalars_read_as_written(tmp_path: Path) -> None:
    record = _read(tmp_path, "CITATION.cff", CFF + 'version: 1.10\nabstract: "null"\n')
    assert (record["version"], record["description"]) == ("1.10", "null")


def test_cff_reads_simple_block_yaml_without_reference_reader(monkeypatch: pytest.MonkeyPatch) -> None:
    pytest.importorskip("yaml", exc_type=ImportError)
    from citesync import formats  # noqa: PLC0415 - observe the selected parser
    from citesync._yaml_read import CBaseLoader  # noqa: PLC0415 - optional on the playground

    if CBaseLoader is None:
        pytest.skip("LibYAML is not installed")

    def unexpected_yaml(*_args: object, **_kwargs: object) -> None:
        pytest.fail("ordinary CFF should use the C-backed reader")

    monkeypatch.setattr(formats, "YAML", unexpected_yaml)
    data = parse_data(
        CFF + 'version: 1.10\nabstract: "null"\nauthors:\n  - name: Example Group\n',
        Path("CITATION.cff"),
        "CITATION.cff",
    )
    assert data["version"] == "1.10"
    assert data["abstract"] == "null"
    assert data["authors"] == [{"name": "Example Group"}]


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("title: null\nversion: ~\n", {"title": None, "version": None}),
        ("&empty null: label\ntitle: *empty\n", {"null": "label", "title": None}),
        ("description: |-\n  Line one.\n  Line two.\n", {"description": "Line one.\nLine two."}),
        ("authors: [{family-names: 'Carberry'}]\n", {"authors": [{"family-names": "Carberry"}]}),
    ],
)
def test_cff_preserves_other_yaml_shapes(text: str, expected: object) -> None:
    assert parse_data(text, Path("CITATION.cff"), "CITATION.cff") == expected


@pytest.mark.parametrize(
    ("text", "message"),
    [
        ("title: First\ntitle: Second\n", 'found duplicate key "title" with value "Second" (original value: "First")'),
        ('title: "unfinished\n', "found unexpected end of stream"),
    ],
)
def test_cff_preserves_reference_yaml_diagnostics(text: str, message: str) -> None:
    with pytest.raises(UnreadableError) as err:
        parse_data(text, Path("CITATION.cff"), "CITATION.cff")
    assert err.value.message == message
    assert (err.value.line, err.value.column) == (2, 1)


@given(st.lists(st.text(alphabet="aBéø1. _-'#\u00a0", max_size=30), min_size=1, max_size=5))
def test_cff_c_reader_matches_reference_for_block_lists(names: list[str]) -> None:
    from citesync import _yaml_read  # noqa: PLC0415 - compare the two parsers

    if _yaml_read.CBaseLoader is None:
        pytest.skip("LibYAML is not installed")
    names = [name.replace("'", "''") for name in names]
    text = "authors:\n" + "".join(f"  - family-names: '{name}'\n" for name in names)
    ref = _read_reference_yaml(text)
    assert _yaml_read.read_block(text) == ref


def _read_reference_yaml(text: str) -> object:
    from ruamel.yaml import YAML  # noqa: PLC0415 - compare the two parsers

    from citesync.formats import _MetadataYAMLConstructor  # noqa: PLC0415 - same semantics as the reference reader

    yaml = YAML(typ="base", pure=True)
    yaml.Constructor = _MetadataYAMLConstructor
    return yaml.load(text)


def test_cff_reads_without_libyaml(monkeypatch: pytest.MonkeyPatch) -> None:
    from citesync import _yaml_read  # noqa: PLC0415 - simulate a platform without the extension

    monkeypatch.setattr(_yaml_read, "CBaseLoader", None)
    assert parse_data("title: Example\n", Path("CITATION.cff"), "CITATION.cff") == {"title": "Example"}


def test_cff_yaml_null_key_keeps_its_spelling(tmp_path: Path) -> None:
    cff = tmp_path / "CITATION.cff"
    cff.write_text(CFF + "&blank null: arbitrary\nabstract: *blank\n", encoding="utf-8")
    data = load(cff, cff.name)
    assert data["null"] == "arbitrary"
    assert data["abstract"] is None
    assert read_doc(tmp_path, cff.name, load_mapping()).record == {"name": "x"}


def test_quarto_yaml_null_and_literal_scalars(tmp_path: Path) -> None:
    record = _read(tmp_path, "_extension.yml", 'title: "null"\nversion: 1.10\nauthor: null\n')
    assert record == {"name": "null", "version": "1.10"}


def test_zenodo_repository_skips_a_doi_supplement(tmp_path: Path) -> None:
    related = [
        {"relation": "isSupplementTo", "identifier": "10.1/paper", "scheme": "doi"},
        {"relation": "isSupplementTo", "identifier": "https://github.com/o/r", "scheme": "url"},
    ]
    record = _read(tmp_path, ".zenodo.json", json.dumps({"related_identifiers": related}))
    assert record["codeRepository"] == "https://github.com/o/r"


def test_zenodo_repository_skips_a_swhid_supplement(tmp_path: Path) -> None:
    swhid = "swh:1:dir:d198bc9d7a6bcf6db04f476d29314f157507d505"
    related = [
        {"relation": "isSupplementTo", "identifier": swhid, "scheme": "swh"},
        {"relation": "isSupplementTo", "identifier": "https://github.com/o/r", "scheme": "url"},
    ]
    record = _read(tmp_path, ".zenodo.json", json.dumps({"related_identifiers": related}))
    assert (record["codeRepository"], record["swhid"]) == ("https://github.com/o/r", swhid)


def test_zenodo_swhid_needs_no_scheme(tmp_path: Path) -> None:
    """Zenodo detects the scheme itself, so a SWHID entry may leave it out; a DOI entry before it is not a SWHID."""
    swhid = "swh:1:dir:d198bc9d7a6bcf6db04f476d29314f157507d505"
    related = [
        {"relation": "isSupplementTo", "identifier": "10.1/paper"},
        {"relation": "isIdenticalTo", "identifier": swhid},
    ]
    record = _read(tmp_path, ".zenodo.json", json.dumps({"related_identifiers": related}))
    assert record["swhid"] == swhid


def test_codemeta_swhid_sits_beside_the_doi(tmp_path: Path) -> None:
    swhid = "swh:1:dir:d198bc9d7a6bcf6db04f476d29314f157507d505"
    identifier = ["https://doi.org/10.1/a", {"@type": "PropertyValue", "propertyID": "swhid", "value": swhid}]
    text = json.dumps({"@context": "https://w3id.org/codemeta/3.0", "identifier": identifier})
    record = _read(tmp_path, "codemeta.json", text)
    assert (record["identifier"], record["swhid"]) == ("10.1/a", swhid)


def test_codemeta_identifier_url_or_list(tmp_path: Path) -> None:
    head = '{"@context": "https://w3id.org/codemeta/3.0", '
    assert "identifier" not in _read(tmp_path, "codemeta.json", head + '"identifier": "https://github.com/o/r"}')
    listed = _read(tmp_path, "codemeta.json", head + '"identifier": ["https://github.com/o/r", "10.1/a"]}')
    assert listed["identifier"] == "10.1/a"
    assert (
        _read(tmp_path, "codemeta.json", head + '"license": ["MIT", "Apache-2.0"]}')["license"] == "MIT OR Apache-2.0"
    )


def test_pep621_url_labels_are_normalised(tmp_path: Path) -> None:
    for label in ("homepage", "Source Code", "source-code", "repository"):
        text = f'[project]\nname = "x"\n[project.urls]\n"{label}" = "https://github.com/o/r"\n'
        assert _read(tmp_path, "pyproject.toml", text)["codeRepository"] == "https://github.com/o/r", label


def test_npm_bare_repository_is_github(tmp_path: Path) -> None:
    assert _read(tmp_path, "package.json", '{"repository": "o/r"}')["codeRepository"] == "https://github.com/o/r"


def test_codemeta_person_with_blank_parts_reads_its_name(tmp_path: Path) -> None:
    person = {"@type": "Person", "givenName": "", "familyName": None, "name": "Grace Hopper"}
    record = _read(
        tmp_path,
        "codemeta.json",
        json.dumps({"@context": "https://w3id.org/codemeta/3.0", "author": [person], "contributor": [person]}),
    )
    assert [p.name for p in record["author"]] == [p.name for p in record["contributor"]] == ["Grace Hopper"]


def test_lone_surrogate_in_codemeta_is_unreadable(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "CITATION.cff").write_text(
        "cff-version: 1.2.0\nmessage: Cite it.\ntitle: lens\nauthors:\n  - name: Lens Group\n", encoding="utf-8"
    )
    (tmp_path / "codemeta.json").write_text('{"name": "lens\\ud800"}', encoding="utf-8")
    code, out, _ = run("check", "--root", str(tmp_path), "--format", "json")
    findings = [f for f in json.loads(out)["findings"] if f["rule"] == "unreadable"]
    assert [(f["file"], f["message"]) for f in findings] == [("codemeta.json", "contains an invalid Unicode escape")]
    assert code == 1


@pytest.mark.parametrize(
    ("name", "header"),
    [("CITATION.cff", "cff-version: 1.2.0\n"), ("_extension.yml", ""), ("_extension.yaml", "")],
)
def test_yaml_sequence_keys_do_not_hide_mapped_fields(name: str, header: str, tmp_path: Path) -> None:
    assert _read(tmp_path, name, f"{header}title: Lens\n? [a, b]\n: thing\n") == {"name": "Lens"}


def test_lone_surrogate_in_a_yaml_complex_key_is_unreadable(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "CITATION.cff").write_text(
        'cff-version: 1.2.0\nmessage: Cite it.\ntitle: lens\nauthors:\n  - name: Lens Group\n? ["\\ud800"]\n: x\n',
        encoding="utf-8",
    )
    _, out, _ = run("check", "--root", str(tmp_path), "--format", "json")
    findings = [f for f in json.loads(out)["findings"] if f["rule"] == "unreadable"]
    assert [(f["file"], f["message"]) for f in findings] == [("CITATION.cff", "contains an invalid Unicode escape")]


def test_lone_surrogate_in_yaml_is_unreadable(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "CITATION.cff").write_text(
        'cff-version: 1.2.0\nmessage: Cite it.\ntitle: "lens \\ud800"\nauthors:\n  - name: Lens Group\n',
        encoding="utf-8",
    )
    code, out, _ = run("check", "--root", str(tmp_path), "--format", "json")
    findings = [f for f in json.loads(out)["findings"] if f["rule"] == "unreadable"]
    assert [(f["file"], f["message"]) for f in findings] == [("CITATION.cff", "contains an invalid Unicode escape")]
    assert code != 0


SWHID = "swh:1:dir:d198bc9d7a6bcf6db04f476d29314f157507d505"
ADA_ORCID = "https://orcid.org/0000-0002-1825-0097"


# file name, text: the record read_doc gives it
RECORDS = {
    "zenodo keeps no empty contributors unless asked": (".zenodo.json", '{"contributors": []}', {}),
    "pep621 dynamic field is skipped": (
        "pyproject.toml",
        '[project]\nname = "x"\nversion = "1.0"\ndynamic = ["version"]\n',
        {"name": "x"},
    ),
    "blank related identifier gives way to the next": (
        ".zenodo.json",
        json.dumps(
            {
                "related_identifiers": [
                    {"relation": "isSupplementTo", "identifier": ""},
                    {"relation": "isSupplementTo", "identifier": "https://github.com/o/r"},
                ]
            }
        ),
        {"codeRepository": "https://github.com/o/r"},
    ),
    "swhid with another scheme is not one": (
        ".zenodo.json",
        json.dumps({"related_identifiers": [{"relation": "isSupplementTo", "identifier": SWHID, "scheme": "url"}]}),
        {},
    ),
    "a bare licence string before an entity is passed over": (
        "croissant.json",
        json.dumps({"@context": {}, "license": ["Apache-2.0", {"@id": "https://spdx.org/licenses/MIT"}]}),
        {"license": "MIT"},
    ),
    "composer licence operators in any case": (
        "composer.json",
        '{"license": "MIT Or Apache-2.0"}',
        {"license": "MIT OR Apache-2.0"},
    ),
    "composer time keeps what follows its first space as written": (
        "composer.json",
        '{"time": "June 5 2024 noon"}',
        {"datePublished": "JuneT5 2024 noon"},
    ),
    "codemeta 2.0 by its DOI context": (
        "codemeta.json",
        '{"@context": "https://doi.org/10.5063/schema/codemeta-2.0", "name": "x"}',
        {"name": "x"},
    ),
}


@pytest.mark.parametrize(("name", "text", "record"), RECORDS.values(), ids=RECORDS.keys())
def test_read_doc_record(tmp_path: Path, name: str, text: str, record: dict[str, object]) -> None:
    assert _read(tmp_path, name, text) == record


def test_codemeta_rules_read_codemeta_only(tmp_path: Path) -> None:
    """A Role under a CFF key named like CodeMeta's is not a CodeMeta Role, so no role-dangling."""
    role = '  - {"@type": Role, "schema:author": "' + ADA_ORCID + '"}\n'
    (tmp_path / "CITATION.cff").write_text(CFF + "contributor:\n" + role, encoding="utf-8")
    assert read_doc(tmp_path, "CITATION.cff", load_mapping()).file_rules == ()


# file name, text: the UnreadableError's (message, line, column)
UNREADABLE = {
    "TOML error at a position": ("pyproject.toml", "[x]\n[x]\n", ("Cannot declare ('x',) twice", 2, 3)),
    "TOML error at the end": ("pyproject.toml", 'a = "', ("Unterminated string", None, None)),
    "YAML problem": ("CITATION.cff", "a: [\n", ("expected the node content, but found '<stream end>'", 2, 1)),
    "not a mapping": ("codemeta.json", "[]", ("the top level is not a mapping", None, None)),
    "NaN": ("codemeta.json", '{"version": NaN}', ("NaN is not valid JSON", None, None)),
    # Inside a mapping: where json.loads takes the depth (its limit follows the stack size), the term walk refuses it.
    "nested too deeply": (
        "codemeta.json",
        '{"@context": "https://w3id.org/codemeta/3.0", "keywords": ' + "[" * 99_999 + "]" * 99_999 + "}",
        ("metadata is nested too deeply", None, None),
    ),
    "nested too deeply in a crate": (
        "ro-crate-metadata.json",
        '{"@graph": [{"@id": "./", "author": ' + "[" * 5_000 + "]" * 5_000 + "}]}",
        ("metadata is nested too deeply", None, None),
    ),
    "no @context": ("codemeta.json", '{"name": "x"}', ("has no @context, so it isn't CodeMeta", None, None)),
    "another @context": (
        "codemeta.json",
        '{"@context": "https://schema.org"}',
        ("@context 'https://schema.org' is not CodeMeta 2.0, 3.0, 3.1, 4.0", None, None),
    ),
    "no root data entity": (
        "ro-crate-metadata.json",
        '{"@graph": []}',
        ("no root data entity (an @graph entry with @id ./), so citesync can't read it", None, None),
    ),
}


@pytest.mark.parametrize(("name", "text", "expected"), UNREADABLE.values(), ids=UNREADABLE.keys())
def test_unreadable_names_the_file_and_the_problem(
    tmp_path: Path, name: str, text: str, expected: tuple[str, int | None, int | None]
) -> None:
    (tmp_path / name).write_text(text, encoding="utf-8")
    with pytest.raises(UnreadableError) as raised:
        read_doc(tmp_path, name, load_mapping())
    assert (raised.value.path, raised.value.message, raised.value.line, raised.value.column) == (name, *expected)


def test_parse_data_refuses_a_byte_order_mark_by_name() -> None:
    with pytest.raises(UnreadableError) as raised:
        parse_data("\ufeff{}", Path("codemeta.json"), "sub/codemeta.json")
    assert raised.value.path == "sub/codemeta.json"


def test_read_text_names_a_path_with_a_nul_byte() -> None:
    with pytest.raises(UnreadableError) as raised:
        read_text(Path("code\0meta.json"), "codemeta.json")
    assert (raised.value.path, raised.value.message.startswith("cannot read: ")) == ("codemeta.json", True)


def test_load_names_a_missing_distribution_file(tmp_path: Path) -> None:
    with pytest.raises(UnreadableError) as raised:
        load(tmp_path / "PKG-INFO", "PKG-INFO")
    assert str(raised.value) == "PKG-INFO: cannot read: No such file or directory"


@pytest.mark.parametrize(("name", "size", "too_big"), [("PKG-INFO", 1_000_000, False), ("PKG-INFO", 1_000_001, True)])
def test_distribution_metadata_over_1_mb_is_refused(tmp_path: Path, name: str, size: int, *, too_big: bool) -> None:
    head = "Metadata-Version: 2.1\nName: x\nVersion: 1.0\n\n"
    (tmp_path / name).write_bytes((head + "d" * (size - len(head))).encode())
    if too_big:
        with pytest.raises(UnreadableError) as raised:
            load(tmp_path / name, name)
        assert str(raised.value) == f"{name}: use a metadata file smaller than 1 MB"
    else:
        assert load(tmp_path / name, name)["Name"] == "x"


def test_a_large_manifest_is_not_size_checked(tmp_path: Path) -> None:
    (tmp_path / "package.json").write_text('{"name": "x", "description": "' + "d" * 1_000_001 + '"}', encoding="utf-8")
    assert load(tmp_path / "package.json", "package.json")["name"] == "x"


# files: the record of the member crate at crates/a/Cargo.toml
CARGO_MEMBER = '[package]\nname = "a"\nversion.workspace = true\n'
WORKSPACES = {
    "workspace two levels up": ({"Cargo.toml": '[workspace.package]\nversion = "2.0.0"\n'}, {"version": "2.0.0"}),
    "workspace one level up": ({"crates/Cargo.toml": '[workspace.package]\nversion = "2.0.0"\n'}, {"version": "2.0.0"}),
    "workspace with no package table": ({"crates/Cargo.toml": "[workspace]\n"}, {}),
    "nearest manifest is no workspace": ({"crates/Cargo.toml": '[package]\nname = "c"\n'}, {}),
}


@pytest.mark.parametrize(("files", "inherited"), WORKSPACES.values(), ids=WORKSPACES.keys())
def test_cargo_member_inherits_from_its_workspace(
    tmp_path: Path, files: dict[str, str], inherited: dict[str, str]
) -> None:
    for rel, text in {**files, "crates/a/Cargo.toml": CARGO_MEMBER}.items():
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text(text, encoding="utf-8")
    assert read_doc(tmp_path, "crates/a/Cargo.toml", load_mapping()).record == {"name": "a", **inherited}


def test_cargo_workspace_with_no_package_table_inherits_nothing(tmp_path: Path) -> None:
    text = '[workspace]\n[package]\nname = "x"\nversion.workspace = true\n'
    assert _read(tmp_path, "Cargo.toml", text) == {"name": "x"}


def test_an_unreadable_workspace_is_named(tmp_path: Path) -> None:
    (tmp_path / "Cargo.toml").write_text("[workspace\n", encoding="utf-8")
    (tmp_path / "a").mkdir()
    (tmp_path / "a" / "Cargo.toml").write_text(CARGO_MEMBER, encoding="utf-8")
    with pytest.raises(UnreadableError) as raised:
        read_doc(tmp_path, "a/Cargo.toml", load_mapping())
    assert raised.value.path == "Cargo.toml"


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_a_workspace_outside_the_root_is_not_read(tmp_path: Path) -> None:
    outside, root = tmp_path / "outside", tmp_path / "repo"
    outside.mkdir()
    (outside / "Cargo.toml").write_text('[workspace.package]\nversion = "6.6.6"\n', encoding="utf-8")
    (root / "a").mkdir(parents=True)
    (root / "Cargo.toml").symlink_to(outside / "Cargo.toml")
    (root / "a" / "Cargo.toml").write_text(CARGO_MEMBER, encoding="utf-8")
    assert read_doc(root, "a/Cargo.toml", load_mapping()).record == {"name": "a"}


def test_locate_in_a_manifest_with_no_package_or_workspace() -> None:
    assert locate("cargo", "version", {"dependencies": {}}, str(load_mapping()["cargo", "version"])) is None


# format, entry: the Person read from it
PEOPLE_CASES = {
    "cff given names and a name": (
        "cff-1.2.0",
        {"given-names": "Ada", "name": "Lovelace Lab"},
        Person("Ada", "Ada", None),
        False,
    ),
    "cff malformed orcid kept to report": (
        "cff-1.2.0",
        {"given-names": "Ada", "family-names": "Lovelace", "orcid": "https://orcid.org/0000-0002-1825-009"},
        Person("Ada Lovelace", "Ada", "Lovelace", "0000-0002-1825-009"),
        False,
    ),
    "preferred citation particle": (
        "cff-preferred",
        {"given-names": "Simon", "name-particle": "van", "family-names": "Lierde"},
        Person("Simon van Lierde", "Simon", "van Lierde"),
        False,
    ),
    "preferred citation entity": ("cff-preferred", {"name": "ACME Lab"}, Person("ACME Lab", None, "ACME Lab"), True),
    "codemeta name and given name": (
        "codemeta",
        {"name": "Ada Lovelace", "givenName": "Ada"},
        Person("Ada Lovelace", "Ada", "Lovelace"),
        False,
    ),
    "codemeta name and family name": (
        "codemeta",
        {"name": "Ada Lovelace", "familyName": "Lovelace"},
        Person("Ada Lovelace", "Ada", "Lovelace"),
        False,
    ),
    "codemeta organization": (
        "codemeta",
        {"@type": "Organization", "name": "ACME Lab"},
        Person("ACME Lab", None, "ACME Lab"),
        True,
    ),
    "maven name with an email": (
        "maven",
        {"name": "Ada Lovelace <ada@example.org>"},
        Person("Ada Lovelace <ada@example.org>"),
        False,
    ),
    "datacite personal name split": (
        "datacite",
        {"nameType": "Personal", "name": "Lovelace, Ada"},
        Person("Ada Lovelace", "Ada", "Lovelace"),
        False,
    ),
    "datacite family name is kept as written": (
        "datacite",
        {"nameType": "Personal", "familyName": "Lovelace, Ada"},
        Person("Lovelace, Ada", None, "Lovelace, Ada"),
        False,
    ),
    "codemeta @id wins over id when both are ORCIDs": (
        "codemeta",
        {"name": "Ada Lovelace", "@id": ADA_ORCID, "id": "https://orcid.org/0000-0001-5109-3700"},
        Person("Ada Lovelace", None, "Ada Lovelace", "0000-0002-1825-0097"),
        False,
    ),
    "codemeta parts beside a different name": (
        "codemeta",
        {"name": "A. L.", "givenName": "Ada", "familyName": "Lovelace"},
        Person("Ada Lovelace", "Ada", "Lovelace"),
        False,
    ),
    "cff-preferred given name beside a name": (
        "cff-preferred",
        {"given-names": "Ada", "name": "Lovelace Lab"},
        Person("Ada", "Ada", None),
        False,
    ),
    "datacite personal name with no comma": (
        "datacite",
        {"nameType": "Personal", "name": "Lovelace"},
        Person("Lovelace"),
        False,
    ),
}


@pytest.mark.parametrize(("fmt", "entry", "expected", "organization"), PEOPLE_CASES.values(), ids=PEOPLE_CASES.keys())
def test_person(fmt: str, entry: dict[str, str], expected: Person, *, organization: bool) -> None:
    mapping = load_mapping()
    found = person(fmt, entry, str(mapping[fmt, "author"]), mapping, "author")
    assert (found, found and found.organization) == (expected, organization)


def test_a_person_reads_the_name_paths_of_its_own_alternative() -> None:
    mapping = load_mapping()
    parent = str(mapping["dublin-core", "author"])
    # The second alternative, dc:creator, holds the whole name in one string.
    assert person("dublin-core", "Ada Lovelace", parent, mapping, "author", 1) == Person("Ada Lovelace")


def test_an_unsupported_file_lists_the_supported_names() -> None:
    with pytest.raises(CheckError) as raised:
        format_of("docs/setup.cfg")
    assert str(raised.value) == f"docs/setup.cfg: not one of {', '.join(FORMAT_OF)}"


def test_a_person_with_a_given_name_path_and_no_family_name_path() -> None:
    mapping = {**load_mapping(), ("codemeta", "author.familyName"): None}
    found = person("codemeta", {"givenName": "Ada"}, "author[]", mapping, "author")
    assert found == Person("Ada", "Ada", None)


def test_read_term_reads_people_from_the_alternative_that_has_them() -> None:
    mapping = load_mapping()
    path = str(mapping["dublin-core", "author"])
    assert _read_term("dublin-core", "author", {"dc:creator": ["Ada Lovelace"]}, path, mapping) == (
        Person("Ada Lovelace"),
    )


def test_read_text_has_no_size_limit_unless_asked(tmp_path: Path) -> None:
    (tmp_path / "x.txt").write_text("d" * 1_000_001, encoding="utf-8")
    assert len(read_text(tmp_path / "x.txt", "x.txt")) == 1_000_001


def test_read_standalone_text_keeps_no_empty_contributors() -> None:
    doc = read_standalone_text('{"contributors": []}', ".zenodo.json", "release metadata", load_mapping(), fmt="zenodo")
    assert doc.path == "release metadata"
    assert doc.record == {}


def test_list_keys_reads_every_alternative_of_every_path() -> None:
    mapping = {
        ("ro-crate", "a"): "@graph[@id=./].x[].y | z[] | w b[]",
        ("ro-crate", "b"): None,
        ("croissant", "c"): "q[]",
    }
    assert _list_keys("ro-crate", mapping) == {"x", "z", "w b"}


POM_YEAR = (
    '<project xmlns="http://maven.apache.org/POM/4.0.0"><name>x</name><inceptionYear>1999</inceptionYear></project>'
)


def test_maven_reads_the_mapping_it_is_given(tmp_path: Path) -> None:
    (tmp_path / "pom.xml").write_text(POM_YEAR, encoding="utf-8")
    mapping = {**load_mapping(), ("maven", "description"): "inceptionYear"}
    assert read_doc(tmp_path, "pom.xml", mapping).record["description"] == "1999"
    assert load(tmp_path / "pom.xml", "pom.xml", mapping=mapping)["inceptionYear"] == "1999"
    assert load(tmp_path / "pom.xml", "pom.xml")["name"] == "x"


STUB = Vocabulary(
    terms=frozenset({"author"}),
    types=frozenset({"Person"}),
    ranges={},
    ancestors={"Person": frozenset({"Person"}), "ex:Foo": frozenset({"ex:Foo"})},
)
ONLY_PERSON = Vocabulary(terms=frozenset(), types=frozenset(), ranges={}, ancestors={"Person": frozenset({"Person"})})
# value, the term's range: the finding of _off_range
OFF_RANGE = {
    "no finding for text where the range has text": ("x", ("Text",), None),
    "integer where the range is Integer": (1, ("Integer",), None),
    "float where the range is Float": (1.5, ("Float",), None),
    "prefixed type beside a local one passes": ({"@type": ["Person", "ex:Foo"]}, ("Organization",), None),
}


@pytest.mark.parametrize(("value", "kinds", "expected"), OFF_RANGE.values(), ids=OFF_RANGE.keys())
def test_off_range(value: object, kinds: tuple[str, ...], expected: tuple[str, str] | None) -> None:
    assert _off_range(value, kinds, STUB, "3.0") == expected


def test_walk_looks_inside_an_object_whose_types_are_all_the_vocabulary() -> None:
    node = {"@type": "Person", "bogus": 1}
    found = list(_walk(node, "author.", "3.0", STUB, frozenset(), foreign=False, schema=False))
    assert [path for path, _ in found] == ["author.bogus"]


def test_locate_splits_alternatives_on_their_separator_only() -> None:
    assert locate("zenodo", "name", {"a b": "v"}, "a b | c") == ({"a b": "v"}, "a b")


def test_off_range_checks_a_class_that_is_the_whole_vocabulary() -> None:
    found = _off_range({"@type": "Person"}, ("Organization",), ONLY_PERSON, "3.0")
    assert found == ("wrong-type", "Person, CodeMeta 3.0 expects Organization")


@pytest.mark.parametrize(
    ("person", "parts"),
    [
        (Person("Hua Luogeng", given="Luogeng"), ("Luogeng", "Hua")),
        (Person("Ouyang Xiu Yong", given="Yong"), ("Yong", "Ouyang Xiu")),  # every word before the given name
        (Person("Luogeng Hua", given="Luogeng", family="Hua"), ("Luogeng", "Hua")),
        (Person("Luogeng", given="Luogeng"), ("Luogeng", "")),  # nothing before it
        (Person("Hua Luogeng Jr", given="Luogeng"), ("Luogeng", "")),  # not at the end
        (Person("Ada Lovelace"), ("Ada", "Lovelace")),
    ],
)
def test_given_family_takes_the_words_before_a_trailing_given_name(person: Person, parts: tuple) -> None:
    assert given_family(person) == parts


@pytest.mark.parametrize(
    ("name", "text", "needs_scan", "invalid"),
    [
        ("codemeta.json", '{"name":"Example"}', False, False),
        ("codemeta.json", '{"name":"Josiah é"}', True, False),
        ("codemeta.json", r'{"name":"\ud83d\ude00"}', True, False),
        ("codemeta.json", r'{"name":"\ud800"}', True, True),
        ("codemeta.json", r'{"\udc00":"Example"}', True, True),
        ("Cargo.toml", 'name = "Example"', False, False),
    ],
)
def test_surrogate_scan_only_runs_when_needed(
    name: str, text: str, monkeypatch: pytest.MonkeyPatch, *, needs_scan: bool, invalid: bool
) -> None:

    from citesync import formats  # noqa: PLC0415 - the parser is exercised directly here

    checked = []
    real_scan = formats._refuse_surrogates  # noqa: SLF001 - spy on the costly validation pass

    def scan(value: object) -> None:
        checked.append(value)
        real_scan(value)

    monkeypatch.setattr(formats, "_refuse_surrogates", scan)
    if invalid:
        with pytest.raises(formats.UnreadableError, match="invalid Unicode escape"):
            formats.parse_data(text, Path(name), name)
    else:
        assert formats.parse_data(text, Path(name), name)
    assert bool(checked) is needs_scan


def test_off_range_does_not_unwrap_a_scalar_string(monkeypatch: pytest.MonkeyPatch) -> None:
    from citesync import formats  # noqa: PLC0415 - spy on the object/list traversal

    def unexpected_items(_value: object) -> None:
        pytest.fail("a scalar string does not need unwrapping")

    monkeypatch.setattr(formats, "_items", unexpected_items)
    assert _off_range("Example", ("Person",), STUB, "3.0") == ("text-not-object", "text, CodeMeta 3.0 expects Person")


def test_term_does_not_visit_a_leaf_twice(monkeypatch: pytest.MonkeyPatch) -> None:
    from citesync import formats  # noqa: PLC0415 - spy on the recursive walk

    def unexpected_walk(*_args: object, **_kwargs: object) -> None:
        pytest.fail("the term walk must not recurse into a scalar")

    monkeypatch.setattr(formats, "_walk", unexpected_walk)
    assert list(_term("name", "name", "Example", "", "3.0", STUB, frozenset(), foreign=False, schema=False)) == []


def test_role_validation_does_not_decode_ids_when_there_are_no_roles(monkeypatch: pytest.MonkeyPatch) -> None:
    from citesync import formats  # noqa: PLC0415 - spy on identifier decoding

    def unexpected_decode(_value: object) -> None:
        pytest.fail("identifiers are not needed without roles")

    monkeypatch.setattr(formats, "codemeta_orcid", unexpected_decode)
    assert dangling_roles({"author": [{"@type": "Person", "@id": "https://example.org/person"}]}) == ()


@pytest.mark.parametrize(
    ("node", "types"),
    [
        ({"@type": "Person", "type": "Organization"}, {"Person"}),
        ({"type": "Organization"}, {"Organization"}),
        ({"@type": ["Person", "Person", 42, None]}, {"Person"}),
        ({"@type": None, "type": "Organization"}, set()),
        ({"@type": 42}, set()),
        ({}, set()),
    ],
)
def test_types_respects_alias_precedence_and_only_reads_strings(node: dict[str, object], types: set[str]) -> None:
    assert _types(node) == types
