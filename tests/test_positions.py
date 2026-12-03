"""Where a finding's key sits in each format, found only once a finding needs it."""

import tomllib
from pathlib import Path

import pytest

from citesync import positions
from citesync.check import Finding, check
from citesync.config import load_config
from citesync.formats import Doc
from citesync.mapping import load_mapping
from citesync.positions import key_positions, place

TOML = """\
# version = "0.0.0" in a comment
[build-system]
requires = []

[project]
name = "x"
description = '''
version = "not a key"
'''
"version" = "1.0"
keywords = [
  "alpha",
]

[project.urls]
"Source Code" = "https://example.org/x"

[[project.authors]]
name = "Marie Curie"
"""

YAML = """\
cff-version: 1.2.0
title: x
authors:
  - given-names: Tu
    family-names: Youyou
identifiers:
  - type: doi
    value: 10.5555/12345
"""

JSON = '{\n  "name": "x",\n  "author": [{"name": "Ada Lovelace"}],\n  "nested": {"key\\"q": 1}\n}\n'


# The root entity ("./") is not the first in @graph, so its keys are found by its id.
RO_CRATE = """\
{
  "@graph": [
    {"@id": "ro-crate-metadata.json", "version": "0"},
    {
      "@id": "./",
      "version": "1.0"
    }
  ]
}
"""


@pytest.mark.parametrize(
    ("name", "text", "key", "at"),
    [
        ("pyproject.toml", TOML, ("project", "version"), (10, 1)),
        ("pyproject.toml", TOML, ("project", "name"), (6, 1)),
        ("pyproject.toml", TOML, ("project", "keywords"), (11, 1)),
        ("pyproject.toml", TOML, ("project", "urls"), (15, 10)),
        ("pyproject.toml", TOML, ("project", "urls", "Source Code"), (16, 1)),
        ("pyproject.toml", TOML, ("project", "authors"), (18, 11)),
        ("CITATION.cff", YAML, ("title",), (2, 1)),
        ("CITATION.cff", YAML, ("identifiers",), (6, 1)),
        ("codemeta.json", JSON, ("name",), (2, 3)),
        ("codemeta.json", JSON, ("author",), (3, 3)),
        ("codemeta.json", JSON, ("nested", 'key"q'), (4, 14)),
        ("ro-crate-metadata.json", RO_CRATE, ("@graph", "version"), (6, 7)),
    ],
)
def test_key_positions(name: str, text: str, key: tuple[str, ...], at: tuple[int, int], tmp_path: Path) -> None:
    (tmp_path / name).write_text(text, encoding="utf-8")
    assert key_positions(tmp_path / name)[key] == at


@pytest.mark.parametrize("name", ["CITATION.cff", "_extension.yml", "_extension.yaml"])
def test_empty_yaml_mappings_still_have_key_positions(name: str, tmp_path: Path) -> None:
    path = tmp_path / name
    path.write_text("empty: {}\nversion: 1.0.0\n", encoding="utf-8")
    assert key_positions(path) == {("empty",): (1, 1), ("version",): (2, 1)}


def test_toml_keys_inside_a_multiline_string_or_a_comment_are_not_keys(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text(TOML, encoding="utf-8")
    keys = key_positions(tmp_path / "pyproject.toml")
    assert keys[("project", "version")] == (10, 1)
    assert ("version",) not in keys


def test_an_array_of_arrays_is_not_read_as_table_headers(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text('[project]\nmatrix = [\n  ["a"],\n  ["b"],\n]\nversion = "1.0"\n', "utf-8")
    keys = key_positions(tmp_path / "pyproject.toml")
    assert keys[("project", "version")] == (6, 1)
    assert ("a",) not in keys
    assert ("b",) not in keys


@pytest.mark.parametrize(
    "value",
    [
        '[\n  ["a"]\n]',  # the last inner array, with no comma, looks like a table header
        '[\n  { name = "a",\n    email = "b" },\n]',  # TOML 1.1 lets an inline table span lines
        '[\n  "[a]", # [b]\n  { name = "]" },\n]',  # brackets in strings and comments don't count
        "1 ]",  # a stray closing bracket doesn't stop the scan
        '["""x\n]\ny = 1\n"""]',  # a multi-line string in the array holds a bracket and a key
        "[\n  '''a\n  x = 1 ]\n  ''',\n]",
        '"""x \\""" y"""',  # an escaped quote before "" doesn't close the string
        '"""x\n\\""" ]\ny = 1\n"""',
    ],
)
def test_lines_inside_a_multiline_array_are_not_keys(value: str, tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text(f'[project]\nmatrix = {value}\nversion = "1.0"\n', "utf-8")
    keys = key_positions(tmp_path / "pyproject.toml")
    assert keys[("project", "version")] == (value.count("\n") + 3, 1)
    assert set(keys) == {("project",), ("project", "matrix"), ("project", "version")}


@pytest.mark.parametrize("quote", ['"', "'"])
@pytest.mark.parametrize("ending", [4, 5])
@pytest.mark.parametrize("newline", ["", "\n"])
def test_toml_array_string_ending_in_quotes(quote: str, ending: int, newline: str, tmp_path: Path) -> None:
    value = f"[{quote * 3}x{newline}{quote * ending}]"
    text = f'[project]\nmatrix = {value}\nversion = "1.0"\n'
    assert tomllib.loads(text)["project"]["matrix"] == [f"x{newline}{quote * (ending - 3)}"]
    path = tmp_path / "pyproject.toml"
    path.write_text(text, encoding="utf-8")
    keys = key_positions(path)
    assert keys.get(("project", "version")) == (3 + bool(newline), 1)


def test_cargo_dotted_and_workspace_keys(tmp_path: Path) -> None:
    (tmp_path / "Cargo.toml").write_text(
        '[workspace.package]\nlicense = "MIT"\n\n[package]\nname = "x"\nversion.workspace = true\n', "utf-8"
    )
    keys = key_positions(tmp_path / "Cargo.toml")
    assert keys[("package", "version")] == (6, 1)
    assert keys[("workspace", "package", "license")] == (2, 1)


def test_place_points_at_the_term_and_falls_back_to_its_table(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text(TOML, encoding="utf-8")
    doc = Doc("pyproject.toml", "pep621", {}, frozenset(), None, release=True)
    found = {
        Finding("pyproject.toml", "version", "version-mismatch", "m"),
        Finding("pyproject.toml", "codeRepository", "repository-mismatch", "m"),  # `Source Code` reads as Source
        Finding("pyproject.toml", "license", "license-mismatch", "m"),  # no such key
        Finding(None, "contributor", "not-checked", "m"),
    }
    placed = {f.rule: (f.line, f.column) for f in place(tmp_path, [doc], found, load_mapping())}
    assert placed == {
        "version-mismatch": (10, 1),
        "repository-mismatch": (16, 1),
        "license-mismatch": (5, 2),
        "not-checked": (None, None),
    }


def test_an_unparsable_file_gets_no_positions(tmp_path: Path) -> None:
    (tmp_path / "CITATION.cff").write_text("title: [x\n", encoding="utf-8")
    assert key_positions(tmp_path / "CITATION.cff") == {}


def test_a_check_with_nothing_to_point_at_reads_no_file_twice(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    (tmp_path / "CITATION.cff").write_text("cff-version: 1.2.0\nmessage: m\ntitle: x\n", encoding="utf-8")

    def fail(*_: object) -> None:
        raise AssertionError

    monkeypatch.setattr(positions, "place", fail)
    found, _, _ = check(tmp_path, load_config(tmp_path, None))
    assert found
    assert all(f.file is None for f in found)  # not-checked: a term, but no file
