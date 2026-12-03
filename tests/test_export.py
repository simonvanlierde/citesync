"""The exports: each format's text, the ``exports`` setting, and check and write keeping the files in step."""

import json
import shutil
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import TYPE_CHECKING

import pytest

from citesync.config import load_config
from citesync.errors import CheckError
from citesync.export import citations, key, render, tex
from citesync.formats import Person

if TYPE_CHECKING:
    from tests.conftest import Run

FIXTURES = Path(__file__).parent / "fixtures"
CURIE = Person("Marie Skłodowska-Curie", given="Marie", family="Skłodowska-Curie", orcid="0000-0002-1825-0097")
LEEUWENHOEK = Person("Antonie van Leeuwenhoek", given="Antonie", family="van Leeuwenhoek")
TU = Person("Tu Youyou", given="Youyou", family="Tu")
LAB = Person("Example Optics Institute", organization=True)


def _many(n: int) -> tuple[Person, ...]:
    return tuple(Person(f"G{i} Family{i}", given=f"G{i}", family=f"Family{i}") for i in range(n))


SPDX = "https://spdx.org/licenses/"
LENSGRIND = {
    "name": "lensgrind",
    "version": "1.4.0",
    "author": (CURIE, LEEUWENHOEK),
    "identifier": "10.5555/lensgrind",
    "codeRepository": "https://example.org/lensgrind",
    "datePublished": "2026-10-31",
    "license": "Apache-2.0",
    "keywords": ("optics", "microscopy"),
}


def test_bibtex_escapes_literal_metadata_and_keeps_organisation_together() -> None:
    assert tex("\\{}&%$#_~^") == (r"\textbackslash{}\{\}\&\%\$\#\_\textasciitilde{}\textasciicircum{}")
    files, notes = citations(
        {
            "name": "lensgrind {optics}",
            "author": (LAB,),
            "identifier": "10.5555/lensgrind",
            "datePublished": "2026-10-31",
        }
    )
    assert "author = {{Example Optics Institute}}" in files["citation.bib"]
    csl = json.loads(files["citation.csl.json"])[0]
    assert csl["issued"] == {"date-parts": [[2026, 10, 31]]}
    assert csl["DOI"] == "10.5555/lensgrind"
    assert csl["author"] == [{"literal": "Example Optics Institute"}]
    assert notes == []


def test_bibtex_is_readable_by_an_independent_parser() -> None:
    from pybtex.database import parse_string  # noqa: PLC0415

    bib = render("bibtex", {"name": "lensgrind {optics} & \\ calibration", "author": (LEEUWENHOEK, LAB)})[0]
    entry = parse_string(bib, "bibtex").entries["lensgrind-optics-calibration"]
    assert entry.type == "software"
    assert len(entry.persons["author"]) == 2
    assert entry.persons["author"][0].last_names == ["{van Leeuwenhoek}"]
    assert entry.persons["author"][0].first_names == ["{Antonie}"]
    assert entry.persons["author"][1].last_names == ["{Example Optics Institute}"]


@pytest.mark.parametrize(
    ("title", "expected"),
    [
        ("CRediT Matrix", "credit-matrix"),
        ("CRediT Matrix: drafting CRediT contribution statements", "credit-matrix"),
        ("lensgrind - optics", "lensgrind"),
        ("lensgrind \u2014 optics", "lensgrind"),
        ("Skłodowska tools", "sklodowska-tools"),
        ("屠呦呦", "software"),
    ],
)
def test_key_is_the_title_before_any_subtitle(title: str, expected: str) -> None:
    assert key({"name": title}) == expected


def test_apa_reference() -> None:
    assert render("apa", LENSGRIND)[0] == (
        "Skłodowska-Curie, M., & van Leeuwenhoek, A. (2026). lensgrind (Version 1.4.0) [Computer software]."
        " https://doi.org/10.5555/lensgrind\n"
    )


@pytest.mark.parametrize(
    ("people", "authors"),
    [
        ((TU,), "Tu, Y."),
        ((LAB,), "Example Optics Institute."),
        ((Person("Jean-Baptiste Lamarck", given="Jean-Baptiste", family="Lamarck"),), "Lamarck, J.-B."),
        ((TU, LAB, CURIE), "Tu, Y., Example Optics Institute, & Skłodowska-Curie, M."),
        (_many(20), ", ".join(f"Family{i}, G." for i in range(19)) + ", & Family19, G."),
        (_many(21), ", ".join(f"Family{i}, G." for i in range(19)) + ", . . . Family20, G."),
        (_many(22), ", ".join(f"Family{i}, G." for i in range(19)) + ", . . . Family21, G."),
    ],
)
def test_apa_author_lists(people: tuple[Person, ...], authors: str) -> None:
    text = render("apa", {"name": "lensgrind", "author": people, "datePublished": "2026-10-31"})[0]
    assert text == f"{authors} (2026). lensgrind [Computer software].\n"


def test_apa_without_author_date_or_doi() -> None:
    text, notes = render("apa", {"name": "lensgrind", "codeRepository": "https://example.org/lensgrind"})
    assert text == "lensgrind [Computer software]. (n.d.). https://example.org/lensgrind\n"
    assert notes == []
    assert render("apa", {"name": "lensgrind", "author": (TU,), "datePublished": "Oct 2026"})[1] == [
        (
            "BibTeX, CSL-JSON, APA, DataCite, RIS and EndNote: release date omitted because it is not a YYYY, YYYY-MM"
            " or YYYY-MM-DD date."
        )
    ]


def test_a_year_alone_is_a_release_date() -> None:
    rec = {"name": "lensgrind", "author": (TU,), "datePublished": "2026"}
    assert render("apa", rec) == ("Tu, Y. (2026). lensgrind [Computer software].\n", [])
    assert "  year = {2026},\n" in render("bibtex", rec)[0]
    assert json.loads(render("csl-json", rec | {"datePublished": "2026-10"})[0])[0]["issued"] == {
        "date-parts": [[2026, 10]]
    }
    assert render("apa", rec | {"datePublished": "2026-02-30"})[0].startswith("Tu, Y. (n.d.).")


def test_apa_initials_are_capitals() -> None:
    elise = Person("élise Dupont", given="élise", family="Dupont")
    assert render("apa", {"name": "x", "author": (elise,)})[0].startswith("Dupont, É. (n.d.).")


def test_bibtex_doi_and_url_stay_verbatim() -> None:
    from pybtex.database import parse_string  # noqa: PLC0415

    bib = render("bibtex", {"name": "x", "identifier": "10.5555/a_b", "codeRepository": "https://example.com/a%20b#x"})[
        0
    ]
    assert "  doi = {10.5555/a_b},\n" in bib
    assert "  url = {https://example.com/a%20b#x},\n" in bib
    braced = render("bibtex", {"name": "x", "codeRepository": "https://example.com/a{b}"})[0]
    assert parse_string(braced, "bibtex").entries["x"].fields["url"] == "https://example.com/a%7Bb%7D"


def test_csl_and_bibtex_carry_the_version() -> None:
    assert json.loads(render("csl-json", LENSGRIND)[0])[0]["version"] == "1.4.0"
    assert "  version = {1.4.0},\n" in render("bibtex", LENSGRIND)[0]


def test_a_bad_date_is_noted_once_and_kept_in_jsonld() -> None:
    files, notes = citations(LENSGRIND | {"datePublished": "Oct 2026"})
    assert len(notes) == 1
    assert json.loads(files["schema.jsonld"])["datePublished"] == "Oct 2026"
    assert render("jsonld", LENSGRIND | {"datePublished": "Oct 2026"})[1] == []
    assert "year" not in files["citation.bib"]


def test_jsonld_is_plain_schema_org() -> None:
    data = json.loads(render("jsonld", LENSGRIND | {"contributor": (LAB,)})[0])
    assert data == {
        "@context": "https://schema.org",
        "@type": "SoftwareSourceCode",
        "name": "lensgrind",
        "version": "1.4.0",
        "codeRepository": "https://example.org/lensgrind",
        "datePublished": "2026-10-31",
        "identifier": "https://doi.org/10.5555/lensgrind",
        "license": "https://spdx.org/licenses/Apache-2.0",
        "keywords": ["optics", "microscopy"],
        "author": [
            {
                "@type": "Person",
                "@id": "https://orcid.org/0000-0002-1825-0097",
                "givenName": "Marie",
                "familyName": "Skłodowska-Curie",
                "name": "Marie Skłodowska-Curie",
            },
            {
                "@type": "Person",
                "givenName": "Antonie",
                "familyName": "van Leeuwenhoek",
                "name": "Antonie van Leeuwenhoek",
            },
        ],
        "contributor": [{"@type": "Organization", "name": "Example Optics Institute"}],
    }


@pytest.mark.parametrize(
    ("licence", "expected"),
    [
        ("MIT", "https://spdx.org/licenses/MIT"),
        ("https://example.org/licence", "https://example.org/licence"),
        ("MIT OR Apache-2.0", [f"{SPDX}MIT", f"{SPDX}Apache-2.0"]),
        ("MIT OR MIT", f"{SPDX}MIT"),
        ("GPL-2.0-only OR GPL-3.0-or-later", [f"{SPDX}GPL-2.0-only", f"{SPDX}GPL-3.0-or-later"]),
        ("(MIT OR Apache-2.0)", [f"{SPDX}MIT", f"{SPDX}Apache-2.0"]),
        # an AND would read back as OR (license_decode), so only a pure disjunction is listed
        ("MIT AND Apache-2.0", None),
        ("(MIT AND (Apache-2.0 OR GPL-2.0+))", None),
        # SPDX operators are case-sensitive (Annex D.2)
        ("GPL-2.0 or later", None),
        ("mit or apache-2.0", None),
        ("MIT)OR(Apache-2.0", None),
        ("(MIT", None),
        ("MIT)", None),
        ("proprietary OR MIT", None),
        ("DocumentRef-a:LicenseRef-b", None),
        ("GPL-2.0 WITH Classpath-exception-2.0", None),
        ("MIT OR LicenseRef-lab-terms", None),
        ("LicenseRef-lab-terms", None),
        ("see LICENSE", None),
    ],
)
def test_jsonld_licence_is_a_real_url_or_left_out(licence: str, expected: str | None) -> None:
    assert json.loads(render("jsonld", {"name": "x", "license": licence})[0]).get("license") == expected


@pytest.mark.parametrize(
    ("source", "formats", "content"),
    [
        (
            "codemeta.json",
            ("jsonld", "bibtex", "datacite"),
            json.dumps(
                {
                    "@context": "https://w3id.org/codemeta/3.0",
                    "name": "jsonvet",
                    "author": [{"@type": "Person", "givenName": "Marie", "familyName": "Curie"}],
                    "publisher": {"@type": "Organization", "name": "Example Press"},
                    "identifier": "10.5555/jsonvet",
                    "datePublished": "2026-10-31",
                    "license": [f"{SPDX}MIT", f"{SPDX}Apache-2.0"],
                }
            ),
        ),
        (
            "CITATION.cff",
            ("jsonld", "bibtex"),  # DataCite also needs a publisher, which a CFF file has no field for
            (
                "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: jsonvet\nauthors:\n  - family-names: Curie\n"
                "doi: 10.5555/jsonvet\ndate-released: 2026-10-31\nlicense: [MIT, Apache-2.0]\n"
            ),
        ),
    ],
)
def test_every_export_keeps_both_licences_of_a_multi_licence_source(
    tmp_path: Path, run: "Run", source: str, formats: tuple[str, ...], content: str
) -> None:
    (tmp_path / source).write_text(content, encoding="utf-8")
    (tmp_path / "citesync.toml").write_text(f'source = "{source}"\n', encoding="utf-8")
    for fmt in formats:
        code, out, err = run("export", "--root", str(tmp_path), "--format", fmt)
        assert code == 0, err
        if fmt != "jsonld":
            assert "MIT" in out, fmt
            assert "Apache-2.0" in out, fmt
        else:
            assert json.loads(out)["license"] == [f"{SPDX}MIT", f"{SPDX}Apache-2.0"]


def test_credit_matrix_fixture_matches_its_about_page() -> None:
    """The APA reference credit-matrix's About page builds by hand (src/lib/citation.ts), for its CITATION.cff."""
    from citesync.check import read_docs  # noqa: PLC0415
    from citesync.config import Config  # noqa: PLC0415
    from citesync.export import record  # noqa: PLC0415
    from citesync.mapping import load_mapping  # noqa: PLC0415

    docs, _ = read_docs(FIXTURES / "credit-matrix", Config(manifests=()), load_mapping())
    rec = record(docs) | {"name": "CRediT Matrix"}  # the fixture predates the title fix
    assert render("apa", rec)[0] == (
        "van Lierde, S. (2026). CRediT Matrix (Version 0.8.1) [Computer software]."
        " https://doi.org/10.5281/zenodo.21213659\n"
    )


def test_exports_setting_drops_duplicates(tmp_path: Path) -> None:
    (tmp_path / "citesync.toml").write_text('exports = ["./citation.bib", "citation.bib"]\n', encoding="utf-8")
    assert load_config(tmp_path).exports == ("citation.bib",)


@pytest.mark.parametrize(
    ("value", "message"),
    [
        ('["citation.txt"]', "must end in one of .csl.json, .apa.txt, .bib, .jsonld"),
        ('[".bib"]', "must end in one of"),
        ('["../citation.bib"]', "must be relative to the repo root"),
        ('["/tmp/citation.bib"]', "must be relative to the repo root"),
        ('"citation.bib"', "exports must be a list of paths"),
    ],
)
def test_exports_setting_is_validated(tmp_path: Path, value: str, message: str) -> None:
    (tmp_path / "citesync.toml").write_text(f"exports = {value}\n", encoding="utf-8")
    with pytest.raises(CheckError, match=message):
        load_config(tmp_path)


EXPORTS = ["citation.bib", "citation.csl.json", "docs/citation.apa.txt", "schema.jsonld"]


def _repo(tmp_path: Path) -> Path:
    root = tmp_path / "repo"
    shutil.copytree(FIXTURES / "synthetic-agree", root)
    (root / "citesync.toml").write_text(f"exports = {json.dumps(EXPORTS)}\n", encoding="utf-8")
    return root


def test_check_reports_and_write_makes_each_export(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    code, out, _ = run("check", "--root", str(root))
    assert code == 1
    assert out.count("error[export-stale] missing") == len(EXPORTS)
    code, out, _ = run("write", "--root", str(root))
    assert code == 0, out
    assert f"{len(EXPORTS)} fixed" in out
    for path in EXPORTS:
        assert f"wrote {path}" in out
        expected = run("export", "--root", str(root), "--format", _FORMAT[Path(path).name])[1]
        assert (root / path).read_text(encoding="utf-8") == expected
    before = {path: (root / path).read_bytes() for path in EXPORTS}
    assert run("write", "--root", str(root))[0] == 0
    assert {path: (root / path).read_bytes() for path in EXPORTS} == before
    assert run("check", "--root", str(root))[0] == 0


@pytest.mark.parametrize(
    ("fmt", "filename"),
    [("jsonld", "schema.jsonld"), ("codemeta", "codemeta.json"), ("zenodo", ".zenodo.json")],
)
@pytest.mark.parametrize("dataset_file", ["dataset.codemeta.json", "ro-crate-metadata.json", "croissant.json"])
def test_cli_exports_keep_dataset_licence_out_of_software_citations(
    tmp_path: Path, run: "Run", fmt: str, filename: str, dataset_file: str
) -> None:
    (tmp_path / "CITATION.cff").write_text(
        "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: Tidepool\nauthors:\n  - family-names: Curie\n",
        encoding="utf-8",
    )
    (tmp_path / "citesync.toml").write_text(
        'dataset-license = "CC0-1.0"\nfiles = ["codemeta.json", ".zenodo.json"]\nexports = ["schema.jsonld"]\n',
        encoding="utf-8",
    )
    if dataset_file != "dataset.codemeta.json":
        dataset = {"@type": "Dataset", "name": "Tidepool", "license": "https://spdx.org/licenses/CC0-1.0"}
        if dataset_file == "ro-crate-metadata.json":
            dataset = {
                "@context": "https://w3id.org/ro/crate/1.3/context",
                "@graph": [{"@id": "./", **dataset}],
            }
        (tmp_path / dataset_file).write_text(json.dumps(dataset), encoding="utf-8")
    assert run("write", "--root", str(tmp_path), "-q")[0] == 0
    assert run("check", "--root", str(tmp_path), "-q")[0] == 0
    written = json.loads((tmp_path / filename).read_text(encoding="utf-8"))
    assert "license" not in written
    code, out, _ = run("export", "--root", str(tmp_path), "--format", fmt)
    assert code == 0
    assert json.loads(out) == written


@pytest.mark.parametrize("source", ["ro-crate-metadata.json", "croissant.json"])
def test_an_explicit_dataset_source_still_supplies_export_values(tmp_path: Path, run: "Run", source: str) -> None:
    dataset = {"@type": "Dataset", "name": "Tidepool", "license": "https://spdx.org/licenses/CC0-1.0"}
    if source == "ro-crate-metadata.json":
        dataset = {"@context": "https://w3id.org/ro/crate/1.3/context", "@graph": [{"@id": "./", **dataset}]}
    (tmp_path / source).write_text(json.dumps(dataset), encoding="utf-8")
    (tmp_path / "citesync.toml").write_text(f'source = "{source}"\nexports = ["schema.jsonld"]\n', encoding="utf-8")
    assert run("write", "--root", str(tmp_path), "-q")[0] == 0
    written = json.loads((tmp_path / "schema.jsonld").read_text(encoding="utf-8"))
    code, out, _ = run("export", "--root", str(tmp_path), "--format", "jsonld")
    assert code == 0
    assert json.loads(out) == written
    assert written["license"] == "https://spdx.org/licenses/CC0-1.0"


def test_an_edited_export_is_stale_and_write_puts_it_back(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    run("write", "--root", str(root))
    made = (root / "citation.bib").read_text(encoding="utf-8")
    (root / "citation.bib").write_text(made.replace("year", "yeer"), encoding="utf-8")
    (root / "schema.jsonld").write_bytes((root / "schema.jsonld").read_bytes().replace(b"\n", b"\r\n"))
    code, out, _ = run("check", "--root", str(root))
    assert code == 1
    assert "citation.bib: error[export-stale] differs from what the source gives" in out
    assert "schema.jsonld" not in out  # CRLF line ends alone don't make an export stale
    run("write", "--root", str(root))
    assert (root / "citation.bib").read_text(encoding="utf-8") == made


def test_export_follows_a_source_change(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    run("write", "--root", str(root))
    cff = root / "CITATION.cff"
    cff.write_text(cff.read_text(encoding="utf-8").replace('version: "1.2.3"', 'version: "1.3.0"'), encoding="utf-8")
    assert "(Version 1.3.0)" in run("export", "--root", str(root), "--format", "apa")[1]
    assert "docs/citation.apa.txt: error[export-stale]" in run("check", "--root", str(root))[1]


def test_ignored_export_stale_is_never_written(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / "citesync.toml").write_text('exports = ["citation.bib"]\nignore = ["export-stale"]\n', encoding="utf-8")
    assert run("check", "--root", str(root))[0] == 0
    run("write", "--root", str(root))
    assert not (root / "citation.bib").exists()


def test_no_title_is_a_finding_not_a_crash(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "codemeta.json").write_text('{"@context": "https://w3id.org/codemeta/3.0"}', encoding="utf-8")
    (tmp_path / "citesync.toml").write_text('source = "codemeta.json"\nexports = ["citation.bib"]\n', encoding="utf-8")
    code, out, _ = run("check", "--root", str(tmp_path))
    assert code == 1
    assert "citation.bib: error[export-stale] can't be made: no file gives a title" in out
    assert run("write", "--root", str(tmp_path))[0] == 1
    assert not (tmp_path / "citation.bib").exists()
    code, _, err = run("export", "--root", str(tmp_path), "--format", "bibtex")
    assert (code, err) == (3, "citesync: no file gives a title, which a citation needs\n")


def test_an_export_outside_the_root_or_a_directory_is_never_read_or_written(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    (elsewhere / "citation.apa.txt").write_text("hi\n", encoding="utf-8")
    (root / "out").symlink_to(elsewhere)
    (root / "dir.jsonld").mkdir()
    exports = '["citation.bib", "out/citation.apa.txt", "dir.jsonld"]'
    (root / "citesync.toml").write_text(f"exports = {exports}\n", encoding="utf-8")
    code, out, _ = run("check", "--root", str(root))
    assert code == 1
    for path in ("out/citation.apa.txt", "dir.jsonld"):
        assert f"{path}: error[export-stale] can't be written: a link, a folder, or under a file" in out
    code, out, err = run("write", "--diff", "--root", str(root))
    assert "+++ b/citation.bib" in out
    assert "out/citation.apa.txt" not in out
    assert "unexpected error" not in err
    code, out, err = run("write", "--root", str(root))
    assert code == 1
    assert "unexpected error" not in err
    assert "under a file (edit it by hand)" in out  # an export that can't be made gets "set the missing field"
    assert (root / "citation.bib").is_file()
    assert (elsewhere / "citation.apa.txt").read_text(encoding="utf-8") == "hi\n"


@pytest.mark.parametrize("path", ["citation.bib", "pyproject.toml/c.bib"])
def test_a_link_or_a_path_under_a_file_is_never_written(tmp_path: Path, run: "Run", path: str) -> None:
    root = _repo(tmp_path)
    if path == "citation.bib":
        (root / path).symlink_to("CITATION.cff")  # write would put BibTeX over the source
    (root / "citesync.toml").write_text(f'exports = ["{path}", "citation.apa.txt"]\n', encoding="utf-8")
    cff = (root / "CITATION.cff").read_bytes()
    assert f"{path}: error[export-stale] can't be written" in run("check", "--root", str(root))[1]
    code, _, err = run("write", "--root", str(root))
    assert (code, "unexpected error" in err) == (1, False)
    assert (root / "CITATION.cff").read_bytes() == cff
    assert (root / "citation.apa.txt").is_file()


def test_jsonld_can_sit_in_a_script_tag() -> None:
    text = render("jsonld", {"name": "x</script><script>alert(1)</script>"})[0]
    assert "<" not in text
    assert json.loads(text)["name"] == "x</script><script>alert(1)</script>"


def test_cli_offers_every_export_format() -> None:
    from citesync.export import SUFFIXES  # noqa: PLC0415
    from citesync.repository import EXPORT_FORMATS  # noqa: PLC0415

    assert set(EXPORT_FORMATS) == set(SUFFIXES.values())


def test_a_term_the_source_lacks_comes_from_a_readable_file(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    cff = root / "CITATION.cff"
    cff.write_text(cff.read_text(encoding="utf-8").replace('version: "1.2.3"\n', ""), encoding="utf-8")
    (root / ".zenodo.json").write_text('{"title": ', encoding="utf-8")  # broken: it must give nothing
    code, out, err = run("export", "--root", str(root), "--format", "apa")
    assert (code, err) == (0, "")
    assert "(Version 1.2.3)" in out  # from codemeta.json


def test_export_notes_go_to_stderr(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    cff = root / "CITATION.cff"
    cff.write_text(
        cff.read_text(encoding="utf-8").replace("date-released: 2026-01-15", 'date-released: "Jan 2026"'),
        encoding="utf-8",
    )
    code, out, err = run("export", "--root", str(root), "--format", "bibtex")
    assert code == 0
    assert out.startswith("@software{synthagree,")
    assert "release date omitted" in err


def test_no_export_finding_while_the_source_is_unreadable(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / "CITATION.cff").write_text("cff-version: [\n", encoding="utf-8")
    assert "export-stale" not in run("check", "--root", str(root))[1]


def test_export_findings_keep_the_other_findings(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / ".zenodo.json").write_text('{"title": ', encoding="utf-8")
    out = run("check", "--root", str(root))[1]
    assert "error[export-stale]" in out
    assert ".zenodo.json:1:11: error[unreadable]" in out


def test_export_command_needs_a_readable_source(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "CITATION.cff").write_text("cff-version: [\n", encoding="utf-8")
    code, out, err = run("export", "--root", str(tmp_path), "--format", "apa")
    assert (code, out) == (3, "")
    assert err.startswith("citesync: CITATION.cff")


@pytest.mark.parametrize(
    ("fmt", "name", "source"),
    [("cff", "CITATION.cff", "codemeta.json"), ("codemeta", "codemeta.json", None), ("zenodo", ".zenodo.json", None)],
)
def test_export_prints_a_citation_file_that_check_accepts(
    tmp_path: Path, run: "Run", fmt: str, name: str, source: str | None
) -> None:
    root = tmp_path / "repo"
    root.mkdir()
    start = source or "CITATION.cff"
    shutil.copy(FIXTURES / "synthetic-agree" / start, root / start)
    if source:
        (root / "citesync.toml").write_text(f'source = "{source}"\n', encoding="utf-8")
    before = sorted(p.name for p in root.iterdir())
    code, out, err = run("export", "--root", str(root), "--format", fmt)
    assert code == 0, err
    assert sorted(p.name for p in root.iterdir()) == before  # it writes nothing
    (root / name).write_text(out, encoding="utf-8")
    code, report, _ = run("check", "--root", str(root))
    assert code == 0, report


def test_export_follows_the_citation_file_settings(tmp_path: Path, run: "Run") -> None:
    root = tmp_path / "repo"
    shutil.copytree(FIXTURES / "synthetic-agree", root)
    (root / "citesync.toml").write_text(
        'codemeta-version = "2.0"\nzenodo-contributor-type = "Researcher"\n', encoding="utf-8"
    )
    codemeta = json.loads(run("export", "--root", str(root), "--format", "codemeta")[1])
    assert codemeta["@context"] == "https://w3id.org/codemeta/2.0"
    zenodo = json.loads(run("export", "--root", str(root), "--format", "zenodo")[1])
    assert zenodo["contributors"]
    assert {c["type"] for c in zenodo["contributors"]} == {"Researcher"}


PYPROJECT = """\
[project]
name = "lensgrind"
version = "1.0.0"
description = "Grinds lenses."
keywords = ["alpha"]
authors = [{name = "Antonie van Leeuwenhoek"}]
"""


def test_export_cff_is_the_file_init_writes(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "pyproject.toml").write_text(
        PYPROJECT + '\n[build-system]\nrequires = ["uv_build"]\nbuild-backend = "uv_build"\n', encoding="utf-8"
    )
    package = {"name": "lensgrind", "version": "1.0.0", "keywords": ["beta"], "author": "Antonie van Leeuwenhoek"}
    (tmp_path / "package.json").write_text(json.dumps(package), encoding="utf-8")
    code, out, err = run("export", "--root", str(tmp_path), "--format", "cff")  # no CITATION.cff, no config
    assert code == 0, err
    assert "  - alpha\n  - beta\n" in out
    (tmp_path / "CITATION.cff").write_text(out, encoding="utf-8")
    code, report, _ = run("check", "--root", str(tmp_path))
    assert code == 0, report


@pytest.mark.parametrize("fmt", ["cff", "zenodo"])
def test_export_keeps_every_author_when_npm_is_the_source(tmp_path: Path, run: "Run", fmt: str) -> None:
    (tmp_path / "package.json").write_text('{"name": "lensgrind", "version": "1.0.0"}', encoding="utf-8")
    people = [{"@type": "Person", "givenName": g, "familyName": f} for g, f in (("Tu", "Youyou"), ("Alan", "Turing"))]
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "name": "lensgrind", "author": people}
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    (tmp_path / "citesync.toml").write_text('source = "package.json"\n', encoding="utf-8")
    code, out, err = run("export", "--root", str(tmp_path), "--format", fmt)
    assert code == 0, err
    assert "Turing" in out


def test_export_says_what_a_citation_file_leaves_out(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "codemeta.json").write_text(
        json.dumps(
            {
                "@context": "https://w3id.org/codemeta/3.0",
                "name": "lensgrind",
                "author": [{"@type": "Person", "givenName": "Marie", "familyName": "Skłodowska-Curie"}],
                "license": "MIT AND Apache-2.0",
            }
        ),
        encoding="utf-8",
    )
    (tmp_path / "citesync.toml").write_text('source = "codemeta.json"\n', encoding="utf-8")
    code, out, err = run("export", "--root", str(tmp_path), "--format", "cff")
    assert code == 0
    assert "title: lensgrind" in out
    assert "license" not in out
    assert err.startswith("leaving out license: ")


@pytest.mark.parametrize(
    ("fmt", "terms", "needs"),
    [
        ("cff", '"name": "x"', "no authors in codemeta.json, and CITATION.cff needs one"),
        (
            "codemeta",
            '"author": [{"@type": "Person", "name": "Ada Lovelace"}]',
            "no file gives a title, which the codemeta file needs",
        ),
    ],
)
def test_export_says_what_a_citation_file_needs(tmp_path: Path, run: "Run", fmt: str, terms: str, needs: str) -> None:
    (tmp_path / "codemeta.json").write_text(
        f'{{"@context": "https://w3id.org/codemeta/3.0", {terms}}}', encoding="utf-8"
    )
    (tmp_path / "citesync.toml").write_text('source = "codemeta.json"\n', encoding="utf-8")
    assert run("export", "--root", str(tmp_path), "--format", fmt) == (3, "", f"citesync: {needs}\n")


def test_export_preserves_an_explicit_unreleased_manifest_source(tmp_path: Path, run: "Run") -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[project]\nname = "private-example"\nauthors = [{name = "Josiah Carberry"}]\n', encoding="utf-8"
    )
    (tmp_path / "package.json").write_text(
        '{"name": "released-example", "author": "Josiah Carberry"}', encoding="utf-8"
    )
    code, out, err = run("export", "--format", "csl-json", "--source", "pyproject.toml", "--root", str(tmp_path))
    assert code == 0, err
    assert json.loads(out)[0]["title"] == "private-example"


_FORMAT = {
    "citation.bib": "bibtex",
    "citation.csl.json": "csl-json",
    "citation.apa.txt": "apa",
    "schema.jsonld": "jsonld",
}


def test_bibtex_is_a_biblatex_software_entry_named_by_the_rows() -> None:
    from pybtex.database import parse_string  # noqa: PLC0415

    from citesync.mapping import load_mapping  # noqa: PLC0415

    rec = LENSGRIND | {"description": "Grinds lenses.", "swhid": "swh:1:dir:" + "0" * 40}
    bib = render("bibtex", rec)[0]
    assert bib.startswith("@software{lensgrind,\n")
    fields = parse_string(bib, "bibtex").entries["lensgrind"].fields
    mapping = load_mapping()
    for term in ("name", "version", "license", "identifier", "swhid", "codeRepository", "description", "keywords"):
        assert set(str(mapping["bibtex", term]).split(" | ")) <= fields.keys(), term
    assert (fields["date"], fields["year"]) == ("2026-10-31", "2026")  # biblatex reads date, plain BibTeX year
    assert fields["url"] == "https://example.org/lensgrind"  # plain BibTeX styles print url, not repository
    assert (fields["keywords"], fields["license"]) == ("optics, microscopy", "Apache-2.0")
    assert "note" not in fields


@pytest.mark.parametrize("command", [["export", "--format", "cff"], ["init", "--diff"]])
def test_a_named_source_that_is_missing_is_an_error(tmp_path: Path, run: "Run", command: list[str]) -> None:
    root = _repo(tmp_path)
    (root / "codemeta.json").unlink()
    if command[0] == "init":  # init makes a CITATION.cff only where there is none
        (root / "CITATION.cff").unlink()
    code, out, err = run(*command, "--root", str(root), "--source", "codemeta.json")
    assert (code, out) == (3, "")
    assert err.startswith("citesync: codemeta.json: the source file is missing")


# DataCite XML
DATACITE_XSD = Path(__file__).parent / "datacite-4.7" / "metadata.xsd"
NS = {"d": "http://datacite.org/schema/kernel-4"}
ORCID_URL = "https://orcid.org/0000-0002-1825-0097"
REPO = "https://example.org/lensgrind"
PUBLISHER_MISSING = "no file gives a publisher: set `publisher` in codemeta.json"
FULL = LENSGRIND | {
    "publisher": "Example Press",
    "description": "Grinds <lenses> & more.",
    "contributor": (TU,),
    "swhid": "swh:1:rel:" + "0" * 40,
}


def _valid(xml: str) -> ET.Element:
    """Validate against the official 4.7 XSD in tests/datacite-4.7 (schema.datacite.org, whitespace trimmed)."""
    import xmlschema  # noqa: PLC0415

    xmlschema.XMLSchema(str(DATACITE_XSD)).validate(xml)
    return ET.fromstring(xml)  # noqa: S314 - our own output


@pytest.mark.parametrize(
    "rec",
    [
        FULL,
        {"name": "x", "author": (LAB,), "identifier": "10.5555/x", "publisher": "P", "datePublished": "2026"},
        {"name": "x", "author": (TU,), "identifier": "10.5555/x", "publisher": "P", "datePublished": "2026-10"},
        {"name": "t</title> & \x00 “q”", "author": (LAB,), "identifier": "10.5/x", "publisher": "P&Q",
         "datePublished": "2026-10-31", "license": "LicenseRef-x y"},
    ],
    ids=["full", "year-only-organisation", "year-month", "markup-and-control-characters"],
)  # fmt: skip
def test_datacite_validates_against_the_official_schema(rec: dict) -> None:
    root = _valid(render("datacite", rec)[0])
    assert root.findtext("d:titles/d:title", namespaces=NS) == " ".join(rec["name"].replace("\x00", "").split())


@pytest.mark.parametrize(
    ("term", "xpath", "expected"),
    [
        ("name", "d:titles/d:title", "lensgrind"),
        ("version", "d:version", "1.4.0"),
        ("author", "d:creators/d:creator/d:creatorName", "Skłodowska-Curie, Marie"),
        ("author.givenName", "d:creators/d:creator/d:givenName", "Marie"),
        ("author.familyName", "d:creators/d:creator/d:familyName", "Skłodowska-Curie"),
        ("author.@id", "d:creators/d:creator/d:nameIdentifier[@nameIdentifierScheme='ORCID']", ORCID_URL),
        ("contributor", "d:contributors/d:contributor/d:contributorName", "Tu, Youyou"),
        ("contributor.givenName", "d:contributors/d:contributor/d:givenName", "Youyou"),
        ("contributor.familyName", "d:contributors/d:contributor/d:familyName", "Tu"),
        ("license", "d:rightsList/d:rights[@rightsURI]", None),
        ("identifier", "d:identifier[@identifierType='DOI']", "10.5555/lensgrind"),
        ("codeRepository", "d:relatedIdentifiers/d:relatedIdentifier[@relationType='IsSupplementTo']", REPO),
        ("description", "d:descriptions/d:description[@descriptionType='Abstract']", "Grinds <lenses> & more."),
        ("keywords", "d:subjects/d:subject", "optics"),
        ("datePublished", "d:dates/d:date[@dateType='Issued']", "2026-10-31"),
        ("datePublished", "d:publicationYear", "2026"),
        ("publisher", "d:publisher", "Example Press"),
        ("resourceType", "d:resourceType[@resourceTypeGeneral='Software']", "Software"),
    ],
)  # fmt: skip
def test_datacite_carries_the_field_each_row_names(term: str, xpath: str, expected: str | None) -> None:
    from citesync.export import datacite_slots  # noqa: PLC0415
    from citesync.mapping import load_mapping  # noqa: PLC0415

    assert load_mapping()["datacite", term]  # the row exists; the xpath is what the row's path gives
    root = ET.fromstring(render("datacite", FULL)[0])  # noqa: S314
    node = root.find(xpath, NS)
    assert node is not None, f"{term}: nothing at {xpath}"
    if expected is not None:
        assert node.text == expected
    slots = datacite_slots(str(load_mapping()["datacite", term]))
    assert any(f"d:{names[-1]}" in xpath for names, _, _ in slots)


@pytest.mark.parametrize(
    ("path", "slots"),
    [
        ("titles[].title", [(["titles", "title"], {}, None)]),
        ("creators[]", [(["creators", "creator"], {}, None)]),
        (
            "creators[].nameIdentifiers[nameIdentifierScheme=ORCID].nameIdentifier",
            [(["creators", "creator", "nameIdentifier"], {"nameIdentifierScheme": "ORCID"}, None)],
        ),
        ("rightsList[].rightsUri", [(["rightsList", "rights"], {}, "rightsURI")]),
        ("doi", [(["identifier"], {"identifierType": "DOI"}, None)]),
        ("publisher.name | publisher", [(["publisher"], {}, None)]),
        ("types.resourceTypeGeneral", [(["resourceType"], {}, "resourceTypeGeneral")]),
        (
            "dates[dateType=Issued].date | publicationYear",
            [(["dates", "date"], {"dateType": "Issued"}, None), (["publicationYear"], {}, None)],
        ),
    ],
)  # fmt: skip
def test_a_row_path_becomes_its_xml_slot(path: str, slots: list) -> None:
    from citesync.export import datacite_slots  # noqa: PLC0415

    assert datacite_slots(path) == slots


@pytest.mark.parametrize(
    ("drop", "message"),
    [
        ("identifier", "no file gives a DOI: set `doi` in CITATION.cff or `identifier` in codemeta.json"),
        ("publisher", "no file gives a publisher: set `publisher` in codemeta.json, which DataCite requires"),
        ("author", "no file gives an author, which DataCite requires"),
        ("datePublished", "no release year: set `date-released`"),
    ],
)
def test_datacite_refuses_what_the_schema_requires(drop: str, message: str) -> None:
    with pytest.raises(CheckError, match=message):
        render("datacite", {k: v for k, v in FULL.items() if k != drop})
    with pytest.raises(CheckError, match="can't be used"):
        render("datacite", FULL | {"datePublished": "Jan 2026"})


def _add_publisher(root: Path, value: str) -> None:
    meta = root / "codemeta.json"
    text = meta.read_text(encoding="utf-8").replace('"datePublished"', f'"publisher": {value}, "datePublished"')
    meta.write_text(text, encoding="utf-8")


def test_datacite_is_made_from_a_codemeta_publisher(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    code, _, err = run("export", "--root", str(root), "--format", "datacite")
    assert (code, err) == (3, f"citesync: {PUBLISHER_MISSING}, which DataCite requires\n")
    _add_publisher(root, '{"@type": "Organization", "name": "Example Press"}')
    code, out, err = run("export", "--root", str(root), "--format", "datacite")
    assert (code, err) == (0, "")
    assert _valid(out).findtext("d:publisher", namespaces=NS) == "Example Press"


def test_datacite_export_is_checked_and_written(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / "citesync.toml").write_text('exports = ["citation.datacite.xml"]\n', encoding="utf-8")
    code, out, _ = run("check", "--root", str(root))
    assert code == 1
    assert "citation.datacite.xml: error[export-stale] can't be made: no file gives a publisher" in out
    assert run("write", "--root", str(root))[0] == 1
    assert not (root / "citation.datacite.xml").exists()
    _add_publisher(root, '"Example Press"')
    assert run("write", "--root", str(root))[0] == 0
    assert run("check", "--root", str(root))[0] == 0
    _valid((root / "citation.datacite.xml").read_text(encoding="utf-8"))
    (root / "citation.datacite.xml").unlink()
    (root / "citation.datacite.xml").symlink_to(root / "CITATION.cff")
    assert "can't be written" in run("check", "--root", str(root))[1]
    assert run("write", "--root", str(root))[0] == 1
    assert (root / "CITATION.cff").read_text(encoding="utf-8").count("cff-version") == 1


def test_datacite_note_for_a_swhid_it_cannot_place() -> None:
    assert "swh:1:rel" not in render("datacite", FULL)[0]


def _creator(rec: dict) -> ET.Element:
    root = _valid(render("datacite", rec)[0])
    creator = root.find("d:creators/d:creator", NS)
    assert creator is not None
    return creator


def test_a_person_read_from_pyproject_is_personal(tmp_path: Path) -> None:
    from citesync.formats import read_doc  # noqa: PLC0415
    from citesync.mapping import load_mapping  # noqa: PLC0415

    (tmp_path / "pyproject.toml").write_text(
        '[project]\nname = "x"\nversion = "1"\nauthors = [{name = "Marie Curie"}]\n', encoding="utf-8"
    )
    authors = read_doc(tmp_path, "pyproject.toml", load_mapping()).record["author"]
    name = _creator(FULL | {"author": authors}).find("d:creatorName", NS)
    assert name is not None
    assert (name.get("nameType"), name.text) == ("Personal", "Curie, Marie")  # split as init splits it for CFF


def test_family_given_needs_both_parts() -> None:
    only_family = Person("Plato", family="Plato")
    name = _creator(FULL | {"author": (only_family,)}).find("d:creatorName", NS)
    assert name is not None
    assert (name.get("nameType"), name.text) == ("Personal", "Plato")


@pytest.mark.parametrize(
    ("licence", "attrs", "text"),
    [
        (
            "MIT",
            {
                "rightsURI": f"{SPDX}MIT.html",
                "rightsIdentifier": "MIT",
                "rightsIdentifierScheme": "SPDX",
                "schemeURI": SPDX,
            },
            None,
        ),
        ("https://example.org/terms", {"rightsURI": "https://example.org/terms"}, None),
        ("MIT OR Apache-2.0", {}, "MIT OR Apache-2.0"),
        ("LicenseRef-lab-terms", {}, "LicenseRef-lab-terms"),
    ],
)
def test_datacite_rights(licence: str, attrs: dict[str, str], text: str | None) -> None:
    root = _valid(render("datacite", FULL | {"license": licence})[0])
    rights = root.find("d:rightsList/d:rights", NS)
    assert rights is not None
    assert (rights.attrib, rights.text) == (attrs, text)


def test_an_export_with_crlf_line_ends_is_not_stale(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / "citesync.toml").write_text('exports = ["citation.datacite.xml"]\n', encoding="utf-8")
    _add_publisher(root, '"Example Press"')
    cff = root / "CITATION.cff"
    abstract = "A made-up package whose metadata files all agree."
    cff.write_text(cff.read_text(encoding="utf-8").replace(abstract, "a\\r\\nb\\n\\nc"), encoding="utf-8")
    assert run("write", "--root", str(root))[0] == 0
    made = root / "citation.datacite.xml"
    assert "a b c" in made.read_text(encoding="utf-8")
    made.write_bytes(made.read_bytes().replace(b"\n", b"\r\n"))
    assert run("check", "--root", str(root))[0] == 0
    assert run("write", "--root", str(root))[0] == 0


def test_the_publication_year_has_four_digits() -> None:
    root = _valid(render("datacite", FULL | {"datePublished": "0999"})[0])
    assert root.findtext("d:publicationYear", namespaces=NS) == "0999"


@pytest.mark.parametrize("term", ["publisher", "name", "identifier"])
def test_a_required_value_of_control_characters_is_missing(term: str) -> None:
    with pytest.raises(CheckError, match="no file gives"):
        render("datacite", FULL | {term: "\x00\x01 "})
    with pytest.raises(CheckError, match="no file gives an author"):
        render("datacite", FULL | {"author": (Person("\x00"),)})


def test_datacite_keywords_skip_blanks_and_repeats() -> None:
    rec = FULL | {"keywords": ("optics", "\x00", "optics\n ", "lens  grind")}
    root = _valid(render("datacite", rec)[0])
    assert [e.text for e in root.findall("d:subjects/d:subject", NS)] == ["optics", "lens grind"]


def _datacite_repo(tmp_path: Path, publisher: str = '"Example Press"') -> Path:
    root = _repo(tmp_path)
    _add_publisher(root, publisher)
    return root


def test_a_publisher_that_cannot_be_decoded_names_its_file_and_field(tmp_path: Path, run: "Run") -> None:
    root = _datacite_repo(tmp_path, '{"@type": "Organization", "name": ["a"]}')
    code, _, err = run("export", "--root", str(root), "--format", "datacite")
    assert code == 3
    assert err == (
        "citesync: codemeta.json: publisher can't be used: give a name, or an Organization with a name,"
        " which DataCite requires\n"
    )


def test_a_list_of_organisations_gives_the_first_name(tmp_path: Path, run: "Run") -> None:
    orgs = '[{"@type": "Organization", "name": "One"}, {"@type": "Organization", "name": "Two"}]'
    out = run("export", "--root", str(_datacite_repo(tmp_path, orgs)), "--format", "datacite")[1]
    assert _valid(out).findtext("d:publisher", namespaces=NS) == "One"
    mixed = '[{"@type": "Organization", "name": "One"}, "Two"]'
    root = _datacite_repo(tmp_path / "b", mixed)
    assert "publisher can't be used" in run("export", "--root", str(root), "--format", "datacite")[2]


def test_a_date_that_cannot_be_used_names_its_file_and_field(tmp_path: Path, run: "Run") -> None:
    root = _datacite_repo(tmp_path)
    cff = root / "CITATION.cff"
    cff.write_text(
        cff.read_text(encoding="utf-8").replace("date-released: 2026-01-15", 'date-released: "Jan 2026"'),
        encoding="utf-8",
    )
    err = run("export", "--root", str(root), "--format", "datacite")[2]
    assert err.startswith("citesync: CITATION.cff: date-released ('Jan 2026') can't be used: write YYYY")


def test_a_stale_export_that_cannot_be_made_says_to_set_the_field(tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / "citesync.toml").write_text('exports = ["citation.datacite.xml"]\n', encoding="utf-8")
    out = run("write", "--root", str(root))[1]
    assert "no file gives a publisher: set `publisher` in codemeta.json, which DataCite requires" in out
    assert "(set the missing field in the source)" in out
    assert "edit it by hand" not in out
    assert "set the missing field in the source" in run("explain", "export-stale")[1]


TAGGED = LENSGRIND | {
    "author": (CURIE, LEEUWENHOEK, LAB),
    "description": "Grinds lenses\nby hand.",
    "publisher": "Example Optics Institute",
}


def test_ris_is_a_computer_program_record() -> None:
    assert render("ris", TAGGED)[0] == (
        "TY  - COMP\n"
        "TI  - lensgrind\n"
        "ET  - 1.4.0\n"
        "AU  - Skłodowska-Curie, Marie\n"
        "AU  - van Leeuwenhoek, Antonie\n"
        "AU  - Example Optics Institute\n"
        "DO  - 10.5555/lensgrind\n"
        "UR  - https://example.org/lensgrind\n"
        "AB  - Grinds lenses by hand.\n"
        "KW  - optics\n"
        "KW  - microscopy\n"
        "PY  - 2026\n"
        "PB  - Example Optics Institute\n"
        "ER  -\n"
    )


def test_endnote_is_a_computer_program_record() -> None:
    assert render("endnote", TAGGED)[0] == (
        "%0 Computer Program\n"
        "%T lensgrind\n"
        "%7 1.4.0\n"
        "%A Skłodowska-Curie, Marie\n"
        "%A van Leeuwenhoek, Antonie\n"
        "%A Example Optics Institute\n"
        "%R 10.5555/lensgrind\n"
        "%U https://example.org/lensgrind\n"
        "%X Grinds lenses by hand.\n"
        "%K optics\n"
        "%K microscopy\n"
        "%D 2026\n"
        "%I Example Optics Institute\n"
    )


def test_tagged_exports_write_odd_authors_and_values_on_one_line() -> None:
    rec = {
        "name": "x",
        "version": "  ",
        "author": (Person("Madonna"), Person("Marie", given="Marie"), LAB),
        "description": "One.\n\nTwo.",
        "datePublished": "2026-13",
    }
    out, notes = render("ris", rec)
    assert out == (
        "TY  - COMP\nTI  - x\nAU  - Madonna\nAU  - Marie\nAU  - Example Optics Institute\nAB  - One. Two.\nER  -\n"
    )
    assert notes
    assert render("endnote", rec)[0].splitlines()[2:4] == ["%A Madonna", "%A Marie"]


def test_tagged_exports_leave_out_what_the_record_lacks() -> None:
    assert render("ris", {"name": "x"})[0] == "TY  - COMP\nTI  - x\nER  -\n"
    assert render("endnote", {"name": "x"})[0] == "%0 Computer Program\n%T x\n"


@pytest.mark.parametrize(("path", "first"), [("citation.ris", "TY  - COMP"), ("citation.enw", "%0 Computer Program")])
def test_tagged_exports_are_kept_in_step(path: str, first: str, tmp_path: Path, run: "Run") -> None:
    root = _repo(tmp_path)
    (root / "citesync.toml").write_text(f'exports = ["{path}"]\n', encoding="utf-8")
    assert run("check", "--root", str(root))[0] == 1
    assert run("write", "--root", str(root))[0] == 0
    assert (root / path).read_text(encoding="utf-8").startswith(first + "\n")
    code, out, _ = run("check", "--root", str(root))
    assert code == 0, out


def test_export_splits_a_one_string_author_as_init_does(tmp_path: Path, run: "Run") -> None:
    """Cargo and npm keep each author as one string; citation styles want the family name first."""
    (tmp_path / "Cargo.toml").write_text(
        '[package]\nname = "x"\nversion = "1.0.0"\nauthors = ["Ada Lovelace", "Alan Turing <alan@example.org>"]\n',
        encoding="utf-8",
    )
    _, apa, _ = run("export", "--format", "apa", "--root", str(tmp_path), "--source", "Cargo.toml")
    assert apa.startswith("Lovelace, A., & Turing, A. (n.d.).")
    _, bib, _ = run("export", "--format", "bibtex", "--root", str(tmp_path), "--source", "Cargo.toml")
    assert "author = {{Lovelace}, {Ada} and {Turing}, {Alan}}" in bib


@pytest.mark.parametrize(
    ("person", "author"),
    [
        (Person("Lovelace Ada King", given="Ada"), "{Lovelace Ada King}"),  # a given name not at the end: kept whole
        (Person("Example Lab", organization=True), "{Example Lab}"),
    ],
)
def test_bibtex_keeps_a_name_it_cannot_split_whole(person: Person, author: str) -> None:
    assert f"author = {{{author}}}," in render("bibtex", FULL | {"author": (person,)})[0]


def test_bibtex_url_braces_are_escaped() -> None:
    """An article's own url, which the repository URL would otherwise fill."""
    rec = {k: v for k, v in FULL.items() if k != "codeRepository"} | {"url": "https://example.org/a{b}"}
    text = render("bibtex", rec, kind="article")[0]
    assert "url = {https://example.org/a%7Bb%7D}," in text


def test_jsonld_retains_the_parts_the_source_actually_gives() -> None:
    partial = Person("Hua Luogeng", given="Luogeng")
    text, _ = render("jsonld", {"name": "Demo", "author": (partial,), "contributor": (partial,)})
    data = json.loads(text)
    assert data["author"] == data["contributor"] == [{"@type": "Person", "name": "Hua Luogeng", "givenName": "Luogeng"}]


@pytest.mark.parametrize(
    ("fmt", "author"),
    [
        ("apa", "The Rust Project Developers. (n.d.)."),
        ("bibtex", "author = {{The Rust Project Developers}},"),
        ("ris", "AU  - The Rust Project Developers"),
    ],
)
def test_export_keeps_a_group_author_whole(fmt: str, author: str, tmp_path: Path, run: "Run") -> None:
    """A one-string author that reads as a group is not split into a given and family name."""
    (tmp_path / "Cargo.toml").write_text(
        '[package]\nname = "x"\nversion = "1.0.0"\nauthors = ["The Rust Project Developers"]\n', encoding="utf-8"
    )
    assert author in run("export", "--format", fmt, "--root", str(tmp_path), "--source", "Cargo.toml")[1]
