"""The vendored mapping: provenance, schema, the runtime checks, and the path grammar."""

import copy
import hashlib
import json
from collections.abc import Callable
from importlib.resources import files
from pathlib import Path

import jsonschema
import pytest
from ruamel.yaml import YAML

from citesync.errors import CheckError
from citesync.formats import FORMAT_OF
from citesync.mapping import DATASETS, FORMATS, IMPORTED, check_mapping, load_mapping, relative, resolve, source_pin

PACKAGE = files("citesync")


def _json(name: str) -> dict:
    return json.loads(PACKAGE.joinpath(name).read_text(encoding="utf-8"))


def test_vendored_files_match_mapping_source() -> None:
    lines = PACKAGE.joinpath("MAPPING_SOURCE").read_text(encoding="utf-8").splitlines()
    pinned = {line.split()[2]: line.split()[1] for line in lines if line.startswith("sha256 ")}
    assert set(pinned) == {
        "mapping-local.json",
        "mapping-4.0.json",
        "mapping.schema.json",
        "mapping-vectors.json",
        "datacite-xml-write-4.7.json",
        "bibliography-write-1.json",
    }
    for name, digest in pinned.items():
        assert hashlib.sha256(PACKAGE.joinpath(name).read_bytes()).hexdigest() == digest, (
            f"{name} differs from MAPPING_SOURCE: after vendoring a new codemeta-drift tag, set the tag, commit and"
            f" the line's hash from `sha256sum src/citesync/{name}`"
        )


@pytest.mark.parametrize("name", ["mapping-local.json", "mapping-4.0.json"])
def test_vendored_mapping_validates(name: str) -> None:
    data = _json(name)
    jsonschema.validate(data, _json("mapping.schema.json"))
    assert len(check_mapping(data, name)) == len(data["rows"])


def test_loads() -> None:
    mapping = load_mapping()
    assert mapping["cff-1.2.0", "identifier"] == "doi | identifiers[type=doi].value"
    assert mapping["cargo", "identifier"] is None
    assert check_mapping(_json("mapping-local.json"), "mapping-local.json")["r-description", "codeRepository"] is None
    assert mapping["r-description", "codeRepository"] == "_repository"
    assert mapping["codemeta", "swhid"] == mapping["codemeta", "identifier"] == "identifier"


def test_formats_are_in_file_order() -> None:
    """Files other than the source are checked in FORMATS order, so blame never depends on config order."""
    assert tuple(dict.fromkeys(FORMAT_OF.values())) == FORMATS + IMPORTED + DATASETS


def _row(data: dict, fmt: str, term: str) -> dict:
    return next(r for r in data["rows"] if (r["format"], r["term"]) == (fmt, term))


@pytest.mark.parametrize(
    ("change", "message"),
    [
        (lambda d: d.update(schema_version="2.0"), "schema_version '2.0'"),
        (lambda d: d["rows"].pop(0), "no row for cff-1.2.0 name"),
        (lambda d: d["rows"].append(dict(d["rows"][0])), "two rows for cff-1.2.0 name"),
        (lambda d: d["rows"][0].update(path="title[0]"), "bad step 'title[0]'"),
        (lambda d: _row(d, "doap", "name").update(path="doap:name[0]"), "bad step 'doap:name[0]'"),
        (lambda d: _row(d, "julia", "author.@id").update(path="orcid"), "julia author.@id: mapping path 'orcid'"),
        (lambda d: d["rows"].remove(_row(d, "pkg-info", "name")), "no row for pkg-info name"),
        (lambda d: d["rows"].remove(_row(d, "cff-1.2.0", "author.@id")), "no row for cff-1.2.0 author.@id"),
        (lambda d: d["rows"].remove(_row(d, "codemeta", "publisher")), "no row for codemeta publisher"),
        (lambda d: d["rows"].remove(_row(d, "datacite", "publisher")), "no row for datacite publisher"),
        (lambda d: d["rows"].remove(_row(d, "datacite", "resourceType")), "no row for datacite resourceType"),
        (lambda d: d["rows"].remove(_row(d, "datacite", "author.@id")), "no row for datacite author.@id"),
        (
            lambda d: _row(d, "pep621", "author").update(path=None),
            "pep621 author.givenName has a path but pep621 author has none",
        ),
    ],
)
def test_mapping_refused(change: Callable[[dict], object], message: str) -> None:
    data = copy.deepcopy(_json("mapping-local.json"))
    change(data)
    with pytest.raises(CheckError, match=message.replace("[", r"\[")):
        check_mapping(data, "mapping-local.json")


DOC = {
    "a": {"b": "plain"},
    "list": [{"type": "url", "v": 1}, {"type": "doi", "v": 2}, {"type": "doi", "v": 3}, "loose"],
    "@id": "at",
    "empty": [],
}


@pytest.mark.parametrize(
    ("path", "expected"),
    [
        ("a.b", ["plain"]),
        ("a", [{"b": "plain"}]),
        ("a.missing", []),
        ("list[]", DOC["list"]),
        ("list[].v", [1, 2, 3]),
        ("list[type=doi].v", [2, 3]),
        ("list[type=isbn].v", []),
        ("@id", ["at"]),
        ("missing | a.b", ["plain"]),
        ("a.b | @id", ["plain"]),
        ("empty[] | list[type=url].v", [1]),
        ("a.b.c", []),
    ],
)
def test_resolve(path: str, expected: list) -> None:
    assert resolve(DOC, path) == expected


def test_relative() -> None:
    assert relative("authors[].given-names", "authors[]") == "given-names"
    assert relative("package.authors[]", "package.authors[]") == ""
    with pytest.raises(CheckError):
        relative("other.name", "authors[]")
    assert relative("Author + Author-email", "Author + Author-email") == ""


def test_relative_pairs_alternatives_by_position() -> None:
    """A sub-term reads from the alternative its term resolved through, so an ORCID stays with its person."""
    path, parent = "doap:developer[].@id | doap:maintainer[].@id", "doap:developer[] | doap:maintainer[]"
    assert relative(path, parent) == "@id"
    assert relative("a[].given | b[].name", "a[] | b[]", 1) == "name"
    with pytest.raises(CheckError):
        relative("a[].x", "a[] | b[]")
    with pytest.raises(CheckError):
        relative("b[].x | a[].x", "a[] | b[]")


VECTORS = _json("mapping-vectors.json")["cases"]


@pytest.mark.parametrize("case", VECTORS, ids=lambda c: c["name"])
def test_resolve_vector(case: dict) -> None:
    assert resolve(case["document"], case["path"]) == case["expected"]


def test_a_plus_path_in_a_written_format_is_refused() -> None:
    data = _json("mapping-local.json")
    for row in data["rows"]:
        if (row["format"], row["term"]) == ("npm", "author"):
            row["path"] = "author + contributors[]"
    with pytest.raises(CheckError, match="npm author reads parts with \\+"):
        check_mapping(data, "mapping-local.json")


@pytest.mark.parametrize(
    ("license_field", "value", "replacement", "expected"),
    [
        ("license-url", "https://example.org/old", "https://example.org/new", "https://example.org/new"),
        ("license-url", "https://example.org/old", "MIT OR Apache-2.0", "https://example.org/old"),
        ("license", "MIT", "HTTPS://example.org/new", "MIT"),
        ("license", "MIT", "Apache-2.0", "Apache-2.0"),
    ],
)
def test_cff_license_write_keeps_the_field_type(
    tmp_path: Path, license_field: str, value: str, replacement: str, expected: str
) -> None:
    from citesync.config import Config  # noqa: PLC0415
    from citesync.formats import read_doc  # noqa: PLC0415
    from citesync.write import write  # noqa: PLC0415

    (tmp_path / "codemeta.json").write_text(
        json.dumps(
            {
                "@context": "https://w3id.org/codemeta/3.1",
                "name": "Example",
                "license": replacement,
                "keywords": ["after"],
            }
        ),
        encoding="utf-8",
    )
    cff = tmp_path / "CITATION.cff"
    cff.write_text(
        f"cff-version: 1.2.0\ntitle: Example\n{license_field}: {value}\nkeywords: [before]\n", encoding="utf-8"
    )
    mapping = load_mapping()
    assert read_doc(tmp_path, cff.name, mapping).record["license"] == value
    _, skipped, _, _ = write(tmp_path, Config(source="codemeta.json"), mapping)
    record = read_doc(tmp_path, cff.name, mapping).record
    assert record["license"] == expected
    assert record["keywords"] == ("after",)
    other_field = "license" if license_field == "license-url" else "license-url"
    data = YAML(typ="safe").load(cff)
    assert data[license_field] == expected
    assert other_field not in data
    if replacement != expected:
        assert skipped["CITATION.cff", "license"] == f"move the licence to {other_field}"
    else:
        assert ("CITATION.cff", "license") not in skipped


@pytest.mark.parametrize("scheme", ["http", "https", "ftp", "sftp"])
def test_cff_license_url_preserves_case_without_writing_a_zenodo_id(scheme: str):
    from citesync.playground import generate  # noqa: PLC0415

    text = "cff-version: 1.2.0\ntitle: Example\nauthors: [{family-names: Example}]\n"
    url = f"{scheme}://example.org/CustomLicence"
    result = generate({"filename": "CITATION.cff", "text": text + f"license-url: {url}\n"})
    assert json.loads(result["files"]["codemeta.json"])["license"] == url
    assert "license" not in json.loads(result["files"][".zenodo.json"])
    assert any("Zenodo takes one licence id" in note for note in result["notes"])


@pytest.mark.parametrize("scheme", ["http", "https", "ftp", "sftp"])
def test_export_cff_keeps_custom_license_url(tmp_path: Path, capsys: pytest.CaptureFixture[str], scheme: str):
    from citesync.cli import main  # noqa: PLC0415

    url = f"{scheme}://example.org/CustomLicence"
    (tmp_path / "CITATION.cff").write_text(
        f"cff-version: 1.2.0\nmessage: Cite this software.\ntitle: Example\n"
        f"authors: [{{family-names: Example}}]\nlicense-url: {url}\n",
        encoding="utf-8",
    )
    assert main(["export", "--format", "cff", "--root", str(tmp_path)]) == 0
    output = YAML(typ="safe").load(capsys.readouterr().out)
    assert output["license-url"] == url
    assert "license" not in output


def test_publisher_is_read_for_the_exports_only(tmp_path) -> None:  # noqa: ANN001
    from citesync.formats import read_doc  # noqa: PLC0415
    from citesync.mapping import EXPORT_TERMS, TERMS  # noqa: PLC0415

    assert EXPORT_TERMS == ("publisher",)
    assert not set(EXPORT_TERMS) & set(TERMS)
    doc = {"@context": "https://w3id.org/codemeta/3.0", "name": "x", "publisher": {"name": "Example Press"}}
    (tmp_path / "codemeta.json").write_text(json.dumps(doc), encoding="utf-8")
    assert read_doc(tmp_path, "codemeta.json", load_mapping()).record["publisher"] == "Example Press"


_RAW_FILES = {"ro-crate": "ro-crate-metadata.json", "croissant": "croissant.json"}


@pytest.mark.parametrize(
    "case", [c for c in VECTORS if c.get("raw_input", {}).get("format") in _RAW_FILES], ids=lambda c: c["name"]
)
def test_raw_input_vector_through_the_reader(case: dict, tmp_path: Path) -> None:
    """A dataset file as written, read and adapted as citesync reads it, resolves as the vector expects.

    The pkg-info vectors are left out: citesync's parser drops an Author-email's address, which the vectors keep.
    """
    from citesync.formats import _adapt, load  # noqa: PLC0415

    fmt = case["raw_input"]["format"]
    path = tmp_path / _RAW_FILES[fmt]
    path.write_text(case["raw_input"]["text"], encoding="utf-8")
    data = _adapt(fmt, load(path, path.name), tmp_path, path.name, load_mapping())
    assert resolve(data, case["path"]) == case["expected"]


def test_source_pin_names_the_vendored_tag_and_commit() -> None:
    pin = source_pin()
    assert set(pin) == {"tag", "commit"}
    assert pin["tag"].startswith("v")
    assert len(pin["commit"]) == 40
