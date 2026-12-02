"""`citesync init`: a CITATION.cff from the files a repo already has."""

import json
import shutil
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from ruamel.yaml import YAML

if TYPE_CHECKING:
    from tests.conftest import Run

SYNTHETIC = Path(__file__).parent / "fixtures" / "synthetic-agree"
PYPROJECT = """\
[build-system]
requires = ["uv_build>=0.8,<0.9"]
build-backend = "uv_build"

[project]
name = "radium"
version = "0.4.0"
description = "Measures what glows."
authors = [{ name = "Marie Curie" }, { name = "Tu Youyou" }]
license = "MIT"
keywords = ["chemistry", "physics"]

[project.urls]
Source = "https://example.org/radium"
"""


def _cff(root: Path) -> dict:
    """The CITATION.cff, checked for the keys CFF 1.2.0 requires."""
    data = YAML(typ="safe").load((root / "CITATION.cff").read_text(encoding="utf-8"))
    assert {"cff-version", "message", "title", "authors"} <= data.keys()
    assert data["cff-version"] == "1.2.0"
    assert data["authors"]
    assert all("family-names" in a or "name" in a for a in data["authors"])
    return data


def test_init_from_every_file_passes_check(tmp_path: Path, run: "Run") -> None:
    root = tmp_path / "repo"
    shutil.copytree(SYNTHETIC, root)
    (root / "CITATION.cff").unlink()
    assert run("init", "--root", str(root)) == (0, "wrote CITATION.cff\n", "")
    data = _cff(root)
    assert data["title"] == "synthagree"
    assert data["doi"] == "10.5281/zenodo.1234567"
    assert data["identifiers"] == [{"type": "swh", "value": "swh:1:dir:d198bc9d7a6bcf6db04f476d29314f157507d505"}]
    assert data["authors"][0] == {
        "given-names": "Ada",
        "family-names": "Lovelace",
        "orcid": "https://orcid.org/0000-0002-1825-0097",
    }
    code, out, _ = run("check", "--root", str(root))
    assert code == 0, out


def test_init_writes_a_qualified_swhid_as_its_core(tmp_path: Path, run: "Run") -> None:
    root = tmp_path / "repo"
    shutil.copytree(SYNTHETIC, root)
    (root / "CITATION.cff").unlink()
    zenodo = root / ".zenodo.json"
    swhid = "swh:1:dir:d198bc9d7a6bcf6db04f476d29314f157507d505"
    zenodo.write_text(zenodo.read_text(encoding="utf-8").replace(swhid, swhid + ";origin=https://x.org/r"), "utf-8")
    assert run("init", "--root", str(root))[0] == 0
    assert _cff(root)["identifiers"] == [{"type": "swh", "value": swhid}]  # CFF 1.2.0 takes no qualifiers
    code, out, _ = run("check", "--root", str(root))
    assert code == 0, out


def test_init_says_to_check_a_split_name(tmp_path: Path, run: "Run") -> None:
    pyproject = PYPROJECT.replace('{ name = "Tu Youyou" }', '{ name = "Antonie van Leeuwenhoek" }')
    (tmp_path / "pyproject.toml").write_text(pyproject, encoding="utf-8")
    code, out, _ = run("init", "--root", str(tmp_path))
    assert code == 0
    assert out.splitlines()[1:] == [
        "check the name split: 'Marie Curie' became given 'Marie', family 'Curie'",
        "check the name split: 'Antonie van Leeuwenhoek' became given 'Antonie', family 'van Leeuwenhoek'",
    ]


def test_init_keeps_a_one_word_name_as_the_family_name(tmp_path: Path, run: "Run") -> None:
    """One word may be an unspaced CJK name, so it is listed for a check."""
    pyproject = PYPROJECT.replace('{ name = "Tu Youyou" }', '{ name = "华罗庚" }')
    (tmp_path / "pyproject.toml").write_text(pyproject, encoding="utf-8")
    code, out, _ = run("init", "--root", str(tmp_path))
    assert code == 0
    assert "check the name split: '华罗庚' became given '', family '华罗庚'" in out.splitlines()
    assert "family-names: 华罗庚\n" in (tmp_path / "CITATION.cff").read_text(encoding="utf-8")
    (tmp_path / "CITATION.cff").unlink()
    report = json.loads(run("init", "--json", "--root", str(tmp_path))[1])
    assert {"name": "华罗庚", "given": "", "family": "华罗庚"} in report["name_splits"]


def test_init_from_pyproject_alone_passes_check(tmp_path: Path, run: "Run") -> None:
    root = tmp_path
    (root / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
    assert run("init", "--root", str(root))[0] == 0
    data = _cff(root)
    assert data["title"] == "radium"
    assert data["abstract"] == "Measures what glows."
    assert data["version"] == "0.4.0"
    assert data["license"] == "MIT"
    assert data["repository-code"] == "https://example.org/radium"
    assert data["keywords"] == ["chemistry", "physics"]
    assert data["authors"] == [
        {"given-names": "Marie", "family-names": "Curie"},
        {"given-names": "Tu", "family-names": "Youyou"},
    ]
    code, out, _ = run("check", "--root", str(root))
    assert code == 0, out


def test_init_refuses_an_existing_citation_file(tmp_path: Path, run: "Run") -> None:
    root = tmp_path / "repo"
    shutil.copytree(SYNTHETIC, root)
    before = (root / "CITATION.cff").read_bytes()
    code, out, err = run("init", "--root", str(root))
    assert (code, out) == (3, "")
    assert "CITATION.cff already exists" in err
    assert (root / "CITATION.cff").read_bytes() == before


def test_init_diff_writes_nothing(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
    code, out, _ = run("init", "--diff", "--root", str(tmp_path))
    assert code == 0
    assert out.startswith("--- /dev/null\n+++ b/CITATION.cff\n")
    assert "+title: radium\n" in out
    assert not (tmp_path / "CITATION.cff").exists()


def test_init_diff_names_split_names_and_left_out_fields_on_stderr(tmp_path: Path, run: "Run") -> None:
    pyproject = PYPROJECT.replace('"MIT"', '"MIT AND Apache-2.0"')
    (tmp_path / "pyproject.toml").write_text(pyproject, encoding="utf-8")
    code, out, err = run("init", "--diff", "--root", str(tmp_path))
    assert code == 0
    assert out.startswith("--- /dev/null\n")
    assert err.splitlines() == [
        "leaving out license: a licence list can only say OR, not AND or WITH",
        "check the name split: 'Marie Curie' became given 'Marie', family 'Curie'",
        "check the name split: 'Tu Youyou' became given 'Tu', family 'Youyou'",
    ]


@pytest.mark.parametrize(
    ("pyproject", "message"),
    [
        (None, "no codemeta.json, .zenodo.json or package manifest"),
        ('[project]\nname = "radium"\n', "no authors"),
        ('[project]\nauthors = [{ name = "Tu Youyou" }]\n', "no title"),
    ],
)
def test_init_refuses_without_a_title_or_authors(
    pyproject: str | None, message: str, tmp_path: Path, run: "Run"
) -> None:
    if pyproject:
        (tmp_path / "pyproject.toml").write_text(pyproject, encoding="utf-8")
    code, _, err = run("init", "--root", str(tmp_path))
    assert code == 3
    assert message in err
    assert not (tmp_path / "CITATION.cff").exists()


def test_init_names_a_field_it_left_out(tmp_path: Path, run: "Run") -> None:
    pyproject = PYPROJECT.replace('"MIT"', '"MIT AND Apache-2.0"')
    (tmp_path / "pyproject.toml").write_text(pyproject, encoding="utf-8")
    code, out, _ = run("init", "--root", str(tmp_path))
    assert (code, out.splitlines()[0]) == (
        0,
        "wrote CITATION.cff, leaving out license: a licence list can only say OR, not AND or WITH",
    )
    assert "license" not in _cff(tmp_path)


LONG = "Measures what glows, and how long it keeps glowing, in a description longer than a YAML line wraps at."
WRITTEN = f"""\
cff-version: 1.2.0
message: If you use this software, please cite it as below.
type: software
title: radium
abstract: {LONG}
version: 0.4.0
authors:
  - given-names: Marie
    family-names: Curie
  - given-names: Tu
    family-names: Youyou
repository-code: https://example.org/radium
license: MIT
keywords:
  - chemistry
  - physics
"""


def test_init_writes_this_text(tmp_path: Path, run: "Run") -> None:
    """The keys in CFF's order, sequences indented under their key, and no line wrapped."""
    (tmp_path / "pyproject.toml").write_text(PYPROJECT.replace("Measures what glows.", LONG), encoding="utf-8")
    assert run("init", "--root", str(tmp_path))[0] == 0
    assert (tmp_path / "CITATION.cff").read_text(encoding="utf-8") == WRITTEN


def test_init_takes_each_field_from_the_first_file_that_has_it(tmp_path: Path, run: "Run") -> None:
    codemeta = {
        "@context": "https://w3id.org/codemeta/3.0",
        "name": "radium",
        "datePublished": "1898-12-26",
        "author": [{"@type": "Person", "givenName": "Marie", "familyName": "Curie"}],
    }
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    (tmp_path / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
    assert run("init", "--root", str(tmp_path))[0] == 0
    text = (tmp_path / "CITATION.cff").read_text(encoding="utf-8")
    assert "title: radium\nabstract: Measures what glows.\nversion: 0.4.0\ndate-released: 1898-12-26\n" in text
    assert "authors:\n  - given-names: Marie\n    family-names: Curie\nrepository-code:" in text


@pytest.mark.parametrize("zenodo_path", [".zenodo.json", "release/.zenodo.json"])
@pytest.mark.parametrize("command", [("init", "--diff"), ("export", "--format", "cff")])
@pytest.mark.parametrize("explicit_source", [False, True])
def test_cff_generation_uses_selected_files(
    tmp_path: Path, run: "Run", zenodo_path: str, command: tuple[str, ...], *, explicit_source: bool
) -> None:
    codemeta = {
        "@context": "https://w3id.org/codemeta/3.0",
        "name": "CodeMeta title",
        "datePublished": "2024-01-01",
        "author": [{"@type": "Person", "givenName": "Josiah", "familyName": "Carberry"}],
    }
    zenodo = {"title": "Zenodo title", "creators": [{"name": "Carberry, Josiah"}]}
    selected = tmp_path / zenodo_path
    selected.parent.mkdir(exist_ok=True)
    selected.write_text(json.dumps(zenodo), encoding="utf-8")
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    (tmp_path / "citesync.toml").write_text(f'files = ["{zenodo_path}"]\n', encoding="utf-8")
    flags = ("--source", "codemeta.json") if explicit_source else ()
    code, out, err = run(*command, "--root", str(tmp_path), *flags)
    assert code == 0, err
    assert ("title: CodeMeta title" if explicit_source else "title: Zenodo title") in out
    assert ("date-released: 2024-01-01" in out) == explicit_source
    assert not (tmp_path / "CITATION.cff").exists()


def test_selected_citation_files_merge_by_format_then_path(tmp_path: Path, run: "Run") -> None:
    for folder, version in (("a", "1.0.0"), ("z", "2.0.0")):
        path = tmp_path / folder / "codemeta.json"
        path.parent.mkdir()
        path.write_text(
            json.dumps(
                {
                    "@context": "https://w3id.org/codemeta/3.0",
                    "name": f"CodeMeta {folder}",
                    "version": version,
                    "author": [{"@type": "Person", "name": "Josiah Carberry"}],
                }
            ),
            encoding="utf-8",
        )
    (tmp_path / ".zenodo.json").write_text(
        '{"title": "Zenodo title", "creators": [{"name": "Carberry, Josiah"}]}', encoding="utf-8"
    )
    (tmp_path / "citesync.toml").write_text(
        'files = ["z/codemeta.json", ".zenodo.json", "a/codemeta.json"]\n', encoding="utf-8"
    )
    root = ("--root", str(tmp_path))
    code, out, err = run("init", "--diff", *root)
    assert code == 0, err
    assert "+title: CodeMeta a\n" in out

    code, out, err = run("export", "--format", "codemeta", "--source", ".zenodo.json", *root)
    assert code == 0, err
    assert json.loads(out)["version"] == "1.0.0"  # the selected source has no version


def test_init_merges_listed_manifests_of_the_same_format_by_path(tmp_path: Path, run: "Run") -> None:
    for folder in ("a", "z"):
        path = tmp_path / folder / "package.json"
        path.parent.mkdir()
        path.write_text(json.dumps({"name": f"package-{folder}", "author": "Josiah Carberry"}), encoding="utf-8")
    (tmp_path / "citesync.toml").write_text('manifests = ["z/package.json", "a/package.json"]\n', encoding="utf-8")
    code, out, err = run("init", "--diff", "--root", str(tmp_path))
    assert code == 0, err
    assert "+title: package-a\n" in out


def test_init_refuses_a_dangling_citation_file_link(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
    (tmp_path / "CITATION.cff").symlink_to(tmp_path / "elsewhere.cff")
    code, _, err = run("init", "--root", str(tmp_path))
    assert (code, err) == (
        3,
        "citesync: CITATION.cff already exists; `citesync write` makes it agree with another file\n",
    )
    assert not (tmp_path / "elsewhere.cff").exists()


def test_init_refuses_when_a_file_cannot_be_read(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
    (tmp_path / "codemeta.json").write_text("{", encoding="utf-8")
    code, _, err = run("init", "--root", str(tmp_path))
    assert code == 3
    assert err.startswith("citesync: codemeta.json:1:2: ")
    assert not (tmp_path / "CITATION.cff").exists()


def test_init_names_every_file_it_read_for_a_missing_title(tmp_path: Path, run: "Run") -> None:
    pyproject = '[build-system]\nbuild-backend = "uv_build"\n\n[project]\nauthors = [{ name = "Tu Youyou" }]\n'
    (tmp_path / "pyproject.toml").write_text(pyproject, encoding="utf-8")
    (tmp_path / "package.json").write_text('{"author": "Tu Youyou"}\n', encoding="utf-8")
    code, _, err = run("init", "--root", str(tmp_path))
    assert (code, err) == (3, "citesync: no title in pyproject.toml, package.json, and CITATION.cff needs one\n")


CARGO = """\
[package]
name = "radium"
version = "0.4.0"
description = "Measures what glows."
authors = ["Marie Curie <marie@example.org>"]
license = "MIT OR Apache-2.0"
repository = "https://example.org/radium"
keywords = ["chemistry"]
"""
PACKAGE = {
    "name": "radium",
    "version": "0.4.0",
    "description": "Measures what glows.",
    "author": "Marie Curie <marie@example.org> (https://example.org)",
    "license": "MIT",
    "keywords": ["chemistry"],
}


@pytest.mark.parametrize("command", [("init", "--diff"), ("export", "--format", "cff")])
@pytest.mark.parametrize("selection", ["automatic", "private-only", "explicit-source", "listed-manifests"])
def test_cff_generation_skips_an_implicit_unreleased_manifest(
    tmp_path: Path, run: "Run", command: tuple[str, ...], selection: str
) -> None:
    private = '[project]\nname = "private-example"\nauthors = [{name = "Private Author"}]\n'
    (tmp_path / "pyproject.toml").write_text(private, encoding="utf-8")
    if selection != "private-only":
        (tmp_path / "Cargo.toml").write_text(CARGO, encoding="utf-8")
    if selection == "listed-manifests":
        (tmp_path / "citesync.toml").write_text('manifests = ["Cargo.toml", "pyproject.toml"]\n', encoding="utf-8")
    flags = ("--source", "pyproject.toml") if selection == "explicit-source" else ()

    code, out, err = run(*command, "--root", str(tmp_path), *flags)
    assert code == 0, err
    expected_title = "radium" if selection == "automatic" else "private-example"
    assert f"title: {expected_title}\n" in out
    assert ("pyproject.toml: skipped" in err) == (selection == "automatic")


@pytest.mark.parametrize("command", [("init", "--diff"), ("export", "--format", "cff")])
def test_cff_generation_requires_an_explicit_source_to_use_a_dataset_copy(
    tmp_path: Path, run: "Run", command: tuple[str, ...]
) -> None:
    dataset = {
        "@type": "sc:Dataset",
        "name": "Dataset example",
        "creator": [{"@type": "Person", "name": "Josiah Carberry"}],
    }
    (tmp_path / "croissant.json").write_text(json.dumps(dataset), encoding="utf-8")
    (tmp_path / "citesync.toml").write_text('manifests = ["croissant.json"]\n', encoding="utf-8")
    args = (*command, "--root", str(tmp_path))

    code, out, err = run(*args)
    assert (code, out) == (3, "")
    assert "no codemeta.json, .zenodo.json or package manifest" in err
    code, out, err = run(*args, "--source", "croissant.json")
    assert code == 0, err
    assert "title: Dataset example\n" in out


@pytest.mark.parametrize(
    ("files", "left"),
    [
        (
            {
                "pyproject.toml": PYPROJECT.replace('["chemistry", "physics"]', '["lca"]'),
                "package.json": json.dumps({**PACKAGE, "keywords": ["cli"]}),
            },
            "",
        ),
        (
            {"Cargo.toml": CARGO},
            ", leaving out license: a list: with no .zenodo.json, Zenodo reads one licence and refuses the release",
        ),
        (
            {
                "Cargo.toml": CARGO,
                ".zenodo.json": json.dumps({"title": "radium", "creators": [{"name": "Curie, Marie"}]}),
            },
            "",
        ),
        ({"package.json": json.dumps(PACKAGE)}, ""),
    ],
    ids=["keywords-from-two-manifests", "cargo-dual-licence", "dual-licence-with-zenodo", "package-json"],
)
def test_init_then_check_passes(files: dict[str, str], left: str, tmp_path: Path, run: "Run") -> None:
    for name, text in files.items():
        (tmp_path / name).write_text(text, encoding="utf-8")
    code, out, _ = run("init", "--root", str(tmp_path))
    assert (code, out.startswith(f"wrote CITATION.cff{left}\n")) == (0, True), out
    code, out, _ = run("check", "--root", str(tmp_path))
    assert code == 0, out


def test_init_keeps_a_licence_list_when_zenodo_license_list_is_ignored(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "Cargo.toml").write_text(CARGO, encoding="utf-8")
    (tmp_path / "citesync.toml").write_text('ignore = ["zenodo-license-list"]\n', encoding="utf-8")
    code, out, _ = run("init", "--root", str(tmp_path))
    assert (code, out.splitlines()[0]) == (0, "wrote CITATION.cff")
    assert _cff(tmp_path)["license"] == ["MIT", "Apache-2.0"]
    code, out, _ = run("check", "--root", str(tmp_path))
    assert code == 0, out


def test_init_reads_a_quarto_extension_listed_under_manifests(tmp_path: Path, run: "Run") -> None:
    ext = tmp_path / "_extensions" / "lensgrind"
    ext.mkdir(parents=True)
    (ext / "_extension.yml").write_text("title: Lens Grind\nauthor: Grace Hopper\nversion: 1.3.0\n", encoding="utf-8")
    (tmp_path / ".citesync.toml").write_text('manifests = ["_extensions/lensgrind/_extension.yml"]\n', encoding="utf-8")
    code, _, err = run("init", "--root", str(tmp_path))
    assert code == 0, err
    data = _cff(tmp_path)
    assert (data["title"], data["version"]) == ("Lens Grind", "1.3.0")
    assert data["authors"] == [{"given-names": "Grace", "family-names": "Hopper"}]


def test_init_names_a_manifest_it_skipped(tmp_path: Path, run: "Run") -> None:
    """A private package.json is no release, so init leaves it out as check does, and says so."""
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "name": "radium", "author": [{"name": "Tu Youyou"}]}
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    package = {"name": "radium-docs", "private": True, "license": "UNLICENSED", "keywords": ["site"]}
    (tmp_path / "package.json").write_text(json.dumps(package), encoding="utf-8")
    code, out, _ = run("init", "--root", str(tmp_path))
    assert code == 0
    assert 'package.json: skipped, "private": true, so it is never published; list it under manifests to read it' in out
    assert "license" not in _cff(tmp_path)
    (tmp_path / "CITATION.cff").unlink()
    _, _, err = run("init", "--diff", "--root", str(tmp_path))
    assert "package.json: skipped" in err
    _, _, err = run("export", "--format", "cff", "--root", str(tmp_path))
    assert "package.json: skipped" in err


HUA = {"@type": "Person", "name": "Hua Luogeng", "givenName": "Luogeng"}


def test_a_family_first_name_keeps_its_given_name(tmp_path: Path, run: "Run") -> None:
    """A CodeMeta ``name`` that ends with its ``givenName`` puts the family name first, in every file made from it."""
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "@type": "SoftwareSourceCode", "name": "demo"}
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta | {"author": [HUA]}), encoding="utf-8")

    code, out, _ = run("init", "--root", str(tmp_path))
    assert code == 0
    assert "check the name split: 'Hua Luogeng' became given 'Luogeng', family 'Hua'" in out
    cff = tmp_path / "CITATION.cff"
    assert "  - given-names: Luogeng\n    family-names: Hua\n" in cff.read_text(encoding="utf-8")
    assert run("check", "-q", "--root", str(tmp_path), "--source", "codemeta.json") == (0, "", "")

    _, apa, _ = run("export", "--format", "apa", "--root", str(tmp_path), "--source", "codemeta.json")
    assert apa.startswith("Hua, L. ")

    text = cff.read_text(encoding="utf-8")
    swapped = text.replace("given-names: Luogeng\n    family-names: Hua", "given-names: Hua\n    family-names: Luogeng")
    cff.write_text(swapped, encoding="utf-8")
    code, out, _ = run("check", "--root", str(tmp_path), "--source", "codemeta.json")
    assert code == 1
    assert "codemeta.json has 'Hua Luogeng (given name Luogeng)'" in out


@pytest.mark.parametrize("part", [{"givenName": "A."}, {"familyName": "L."}])
def test_init_keeps_the_whole_name_when_the_known_part_cannot_be_aligned(
    part: dict[str, str], tmp_path: Path, run: "Run"
) -> None:
    author = {"@type": "Person", "name": "Ada Lovelace", **part}
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "name": "Demo", "author": [author]}
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")

    assert run("init", "--root", str(tmp_path))[0] == 0
    assert "family-names: Ada Lovelace" in (tmp_path / "CITATION.cff").read_text(encoding="utf-8")
    assert run("check", "-q", "--root", str(tmp_path), "--source", "codemeta.json") == (0, "", "")

    code, text, err = run("export", "--format", "zenodo", "--source", "codemeta.json", "--root", str(tmp_path))
    assert (code, err) == (0, "")
    assert json.loads(text)["creators"] == [{"name": "Ada Lovelace"}]


@pytest.mark.parametrize(
    "author",
    [HUA, {"@type": "Person", "name": "Ada Lovelace", "givenName": "A."}, {"@type": "Person", "givenName": "Ada"}],
)
def test_codemeta_export_does_not_replace_a_partial_name(author: dict, tmp_path: Path, run: "Run") -> None:
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "name": "Demo", "author": [author]}
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    code, text, err = run("export", "--format", "codemeta", "--source", "codemeta.json", "--root", str(tmp_path))
    assert (code, err) == (0, "")
    assert json.loads(text)["author"] == [author]


def test_init_reads_an_alternative_licence_with_mixed_case_and_spacing(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[project]\nname = "demo"\nauthors = [{name = "Ada Lovelace"}]\nlicense = "MIT  Or  Apache-2.0"\n',
        encoding="utf-8",
    )
    (tmp_path / "citesync.toml").write_text('ignore = ["zenodo-license-list"]\n', encoding="utf-8")
    code, text, err = run("export", "--format", "cff", "--root", str(tmp_path))
    assert (code, err) == (0, "")
    assert "license:\n  - MIT\n  - Apache-2.0" in text
