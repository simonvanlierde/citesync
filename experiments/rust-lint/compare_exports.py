"""Compare repository export checks, previews and writes with Python."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from citesync.repository import run as browser_repository

FIXTURE = Path(__file__).parent / "tests/fixtures/citation-export/datacite.codemeta.json"
ZENODO = FIXTURE.with_name("zenodo.json")
EXPORTS = (
    "citation.bib",
    "docs/citation.datacite.xml",
    "citation.csl.json",
    "citation.enw",
    "citation.ris",
    "citation.apa.txt",
    "schema.jsonld",
)


def _run(
    executable: Path, root: Path, *, merged: bool = False, zenodo: str | None = None
) -> tuple[list[dict], str, list[dict], dict[str, bytes]]:
    root.mkdir()
    source = FIXTURE.read_text(encoding="utf-8").replace(r"\u0000", "")
    metadata_file = "codemeta.json"
    if merged:
        metadata_file = "CITATION.cff"
        (root / metadata_file).write_text(
            """cff-version: 1.2.0
message: Cite this software.
title: Orbit gauge
version: '2.0.0' # Python and Rust must both leave the source alone
authors:
  - given-names: Ada
    family-names: Lovelace
""",
            encoding="utf-8",
        )
        data = json.loads(source)
        data.update({"name": "Old title", "version": "1.0.0"})
        data.pop("author")
        source = json.dumps(data, ensure_ascii=False, indent=2) + "\n"
    if zenodo:
        source = json.dumps(
            {
                "@context": "https://w3id.org/codemeta/4.0",
                "name": "Lens gauge",
                "publisher": {"@type": "Organization", "name": "Example University"},
            }
        )
        zenodo_source = json.loads(ZENODO.read_bytes())
        if zenodo == "malformed-first-repository":
            zenodo_source["related_identifiers"] = [
                {"identifier": {"name": "not a URL"}, "relation": "isSupplementTo"},
                {"identifier": "https://github.com/example/lens", "scheme": "url", "relation": "isSupplementTo"},
            ]
        zenodo_bytes = json.dumps(zenodo_source).encode()
        (root / ".zenodo.json").write_bytes(zenodo_bytes)
    (root / "codemeta.json").write_text(source, encoding="utf-8")
    (root / "citesync.toml").write_text(
        f'source = "{metadata_file}"\nexports = {json.dumps(EXPORTS)}\n', encoding="utf-8"
    )
    (root / "citation.ris").write_text("obsolete\n", encoding="utf-8")

    def invoke(*args: str, expected: int) -> subprocess.CompletedProcess[str]:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, *args], cwd=root, capture_output=True, text=True, check=False, timeout=30
        )
        assert result.returncode == expected, (executable, args, result.stdout, result.stderr)
        return result

    checked = json.loads(invoke("check", "--json", expected=1).stdout)
    findings = [f for f in checked["findings"] if f["rule"] == "export-stale"]
    assert len(findings) == len(EXPORTS)
    diff = invoke("write", "--diff", expected=1).stdout
    assert all(f"+++ b/{name}" in diff for name in EXPORTS)
    assert not (root / "docs").exists()
    written = json.loads(invoke("write", "--json", expected=0).stdout)
    assert written["written_files"] == sorted((*EXPORTS, "codemeta.json") if merged else EXPORTS)
    assert written["fixed"] == len(EXPORTS) + (2 if merged else 0)
    exported = {name: (root / name).read_bytes() for name in EXPORTS}
    if not merged and not zenodo:
        explicit = invoke("export", "--source", "codemeta.json", "--format", "jsonld", expected=0)
        assert explicit.stdout.encode() == exported["schema.jsonld"]
        browser = browser_repository(
            "export", {"files": {"codemeta.json": source}, "source": "codemeta.json", "format": "jsonld"}
        )
        assert explicit.stdout == browser["text"]
        assert explicit.stderr.splitlines() == browser["notes"]
    if zenodo:
        assert (root / ".zenodo.json").read_bytes() == zenodo_bytes
    if merged:
        updated = json.loads((root / "codemeta.json").read_text(encoding="utf-8"))
        assert updated["name"] == "Orbit gauge"
        assert updated["version"] == "2.0.0"
        assert "author" not in updated
        exported["codemeta.json"] = json.dumps(updated, sort_keys=True).encode()
    repeat = json.loads(invoke("write", "--json", expected=0).stdout)
    assert repeat["written_files"] == []
    return findings, diff, written["findings"], exported


def _repository_export(
    executable: Path, root: Path, *, configured: bool = False, unsupported: bool = False
) -> subprocess.CompletedProcess[str]:
    root.mkdir()
    files = {
        "CITATION.cff": "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Notebook compass\nversion: '1.0.0'\n",
        "codemeta.json": json.dumps(
            {
                "@context": "https://w3id.org/codemeta/4.0",
                "name": "Field compass",
                "description": "A made-up field notebook.",
                "contributor": [{"@type": "Role", "roleName": "Conceptualization"}],
            }
        ),
        "dataset.codemeta.json": json.dumps(
            {
                "@context": "https://w3id.org/codemeta/4.0",
                "@type": "https://schema.org/Dataset",
                "identifier": "https://doi.org/10.5555/data",
            }
        ),
    }
    if configured:
        files["citesync.toml"] = 'source = "codemeta.json"\n'
    if unsupported:
        files["package.json"] = '{"name": "field-compass", "license": "MIT", "author": ["not a single author"]}'
    for path, content in files.items():
        (root / path).write_text(content, encoding="utf-8")
    nested = root / "notes"
    nested.mkdir()
    result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
        [executable, "export", "--format", "jsonld"],
        cwd=nested,
        capture_output=True,
        text=True,
        check=False,
        timeout=30,
    )
    assert {path.name: path.read_text(encoding="utf-8") for path in root.iterdir() if path.is_file()} == files
    assert list(nested.iterdir()) == []
    return result


MANIFESTS = (
    (
        "package.json",
        (
            '{"name":"lens-gauge","version":"1.0.0","repository":{"url":"git+https://github.com/example/lens.git"},'
            '"author":"Riley van der Example <riley@example.org>","contributors":[{"name":"Field Lab"}],'
            '"license":"MIT","description":"  Optical   measurements ","keywords":["one","two"]}'
        ),
    ),
    (
        "pyproject.toml",
        (
            '[build-system]\n[project]\nname = "lens-gauge"\nversion = "1.0.0"\n'
            'authors = [{name = "Example, Riley, Jr."}]\nlicense = {text = "MIT"}\n'
            'description = "Optical measurements"\nkeywords = ["one", "two"]\n'
            '[project.urls]\n"Source-code" = "https://github.com/example/lens"\n'
        ),
    ),
    (
        "Cargo.toml",
        (
            '[workspace.package]\nversion = "1.0.0"\nlicense = "MIT"\n'
            '[package]\nname = "lens-gauge"\nversion.workspace = true\nlicense.workspace = true\n'
            'authors = ["Riley Example <riley@example.org>"]\nrepository = "https://github.com/example/lens"\n'
        ),
    ),
    (
        "typst.toml",
        '[package]\nname = "lens-gauge"\nversion = "1.0.0"\nauthors = ["Riley Example <@riley>"]\nlicense = "MIT"\n',
    ),
    (
        "DESCRIPTION",
        (
            "Package: lensgauge\nTitle: Lens gauge\nVersion: 1.0.0\nLicense: MIT\nDescription: Optical measurements.\n"
            'Authors@R: c(person("Riley", "Example", role = c("aut", "cre"),\n'
            '    comment = c(ORCID = "0000-0002-1825-0097")),\n'
            '    person("Val", "River", role = "ctb"))\n'
        ),
    ),
    (
        "Project.toml",
        (
            'name = "lens-gauge"\nversion = "1.0.0"\n'
            'authors = ["Riley Example <riley@example.org>", {given-names = "Val", family-names = "River", '
            'orcid = "0000-0002-1825-0097"}, {name = "Field Lab"}]\n'
        ),
    ),
    (
        "composer.json",
        (
            '{"name":"example/lens-gauge","version":"1.0.0","time":"2026-03-19 10:20:30",'
            '"source":{"url":"https://github.com/example/lens"},"authors":[{"name":"Riley Example"}],'
            '"license":"MIT or Apache-2.0","keywords":["one","two"]}'
        ),
    ),
    (
        "pom.xml",
        (
            "<project><modelVersion>4.0.0</modelVersion><groupId>example</groupId><artifactId>lens-gauge</artifactId>"
            "<name>Lens gauge</name><version>1.0.0</version><description>Optical measurements</description>"
            "<scm><url>https://github.com/example/lens</url></scm>"
            "<licenses><license><url>https://spdx.org/licenses/MIT</url></license></licenses>"
            "<developers><developer><name>Riley Example</name></developer></developers>"
            "<contributors><contributor><name>Val River</name></contributor></contributors></project>"
        ),
    ),
    ("_extension.yml", "title: Lens gauge\nversion: '1.0.0'\nauthor: Riley Example\n"),
    ("_extension.yaml", "maintainer: &person Riley Example\ntitle: Lens gauge\nversion: 1.0.0\nauthor: *person\n"),
    (
        "PKG-INFO",
        (
            "Metadata-Version: 2.4\nName: lens-gauge\nVersion: 1.0.0\nSummary: Optical measurements\n"
            "Author-email: Riley Example <riley@example.org>\nLicense-Expression: MIT\n"
            "Project-URL: Source Code, https://github.com/example/lens\nKeywords: one,two\n"
        ),
    ),
)


def _manifest_freshness(executable: Path, root: Path, filename: str, content: str) -> dict[str, bytes]:
    root.mkdir()
    manifest = root / filename
    manifest.write_bytes(content.encode())
    # Only the DOI, publisher and date come from this peer.
    (root / "codemeta.json").write_text(
        json.dumps(
            {
                "@context": "https://w3id.org/codemeta/4.0",
                "publisher": {"@type": "Organization", "name": "Field instruments"},
                "datePublished": "2026-03-19",
                "identifier": "https://doi.org/10.5555/software",
            }
        ),
        encoding="utf-8",
    )
    (root / "citesync.toml").write_text(f'source = "{filename}"\nexports = {json.dumps(EXPORTS)}\n', encoding="utf-8")

    def invoke(*args: str, expected: int) -> str:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, *args], cwd=root, capture_output=True, text=True, check=False, timeout=30
        )
        assert result.returncode == expected, (executable, filename, args, result.stdout, result.stderr)
        return result.stdout

    obsolete = b"obsolete\r\n"
    (root / "citation.ris").write_bytes(obsolete)
    checked = json.loads(invoke("check", "--json", expected=1))
    assert {f["file"] for f in checked["findings"] if f["rule"] == "export-stale"} == set(EXPORTS), checked
    preview = invoke("write", "--diff", expected=1)
    assert all(f"+++ b/{path}" in preview for path in EXPORTS), preview
    assert (root / "citation.ris").read_bytes() == obsolete
    assert not (root / "docs").exists()
    written = json.loads(invoke("write", "--json", expected=0))
    assert written["written_files"] == sorted(EXPORTS), written
    exported = {path: (root / path).read_bytes() for path in EXPORTS}
    assert json.loads(invoke("write", "--json", expected=0))["written_files"] == []
    if filename == "DESCRIPTION":
        for fmt, path in (("csl-json", "citation.csl.json"), ("jsonld", "schema.jsonld")):
            explicit = invoke("export", "--source", filename, "--format", fmt, expected=0)
            assert explicit.encode() == exported[path]
        assert json.loads(exported["schema.jsonld"])["name"] == "lensgauge: Lens gauge"
    assert manifest.read_bytes() == content.encode()
    return exported


def _write_import_author(executable: Path, root: Path, *, bom: bytes) -> bytes:
    root.mkdir()
    manifest = root / "DESCRIPTION"
    source = (
        b"Package: lensgauge\nVersion: 1.0.0\n"
        b'Authors@R: c(person("Riley", "Example", role = c("aut", "cre"),\n'
        b'  comment = c(ORCID = "0000-0002-1825-0097")),\n'
        b'  person("Val", "River", role = "ctb"))\n'
    )
    manifest.write_bytes(source)
    (root / "citesync.toml").write_text('source = "DESCRIPTION"\n', encoding="utf-8")
    target = root / "CITATION.cff"
    original = (
        b"cff-version: 1.2.0\r\nmessage: Cite this.\r\ntitle: lensgauge\r\nversion: '1.0.0'\r\n"
        b"authors:\r\n  - given-names: 'Robin'  # retained\r\n    family-names: Example\r\n"
        b"    orcid: https://orcid.org/0000-0002-1825-0097\r\n"
    )
    original = bom + original
    target.write_bytes(original)

    def invoke(*args: str, expected: int) -> dict:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, *args, "--json"], cwd=root, capture_output=True, text=True, check=False, timeout=30
        )
        assert result.returncode == expected, (executable, args, result.stdout, result.stderr)
        return json.loads(result.stdout)

    errors = [f for f in invoke("check", expected=1)["findings"] if f["severity"] == "error"]
    assert [f["rule"] for f in errors] == ["author-mismatch"], errors
    written = invoke("write", expected=0)
    assert written["written_files"] == ["CITATION.cff"], written
    assert invoke("write", expected=0)["written_files"] == []
    assert manifest.read_bytes() == source
    updated = target.read_bytes()
    assert updated == original.replace(b"Robin", b"Riley")
    return updated


def _r_author_fallback(executable: Path, root: Path, case: str, *, native: bool) -> None:
    root.mkdir()
    authors = {
        "reorder": ('c(person("Robin", "Example", role = "aut"), person("Riley", "Example", role = "aut"))'),
        "insert": ('c(person("Riley", "Example", role = "aut"), person("Robin", "Example", role = "aut"))'),
        "remove": 'person("Riley", "Example", role = "aut")',
        "rename-without-orcid": 'person("Robin", "Example", role = "aut")',
    }
    source = f"Package: lensgauge\nVersion: 1.0.0\nAuthors@R: {authors[case]}\n".encode()
    manifest = root / "DESCRIPTION"
    manifest.write_bytes(source)
    (root / "citesync.toml").write_text('source = "DESCRIPTION"\n', encoding="utf-8")
    target = root / "CITATION.cff"
    original = (
        b"cff-version: 1.2.0\nmessage: Cite this.\ntitle: lensgauge\nversion: 1.0.0\n"
        b"authors:\n  - given-names: Riley\n    family-names: Example\n"
    )
    if case in {"reorder", "remove"}:
        original += b"  # preserve next\n  - given-names: Robin\n    family-names: Example\n"
    target.write_bytes(original)
    result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
        [executable, "write", "--json"], cwd=root, capture_output=True, text=True, check=False, timeout=30
    )
    report = json.loads(result.stdout)
    assert result.returncode == int(native), (case, report)
    assert manifest.read_bytes() == source
    if native:
        assert report["written_files"] == []
        assert any("use the Python writer" in f["message"] for f in report["findings"])
        assert target.read_bytes() == original
    else:
        assert report["written_files"] == ["CITATION.cff"]
        assert target.read_bytes() != original


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        for merged in (False, True):
            expected = _run(reference, Path(temp) / f"python-{merged}", merged=merged)
            actual = _run(native, Path(temp) / f"rust-{merged}", merged=merged)
            assert actual[:3] == expected[:3], (actual[:3], expected[:3])
            assert actual[3] == expected[3], [name for name in actual[3] if actual[3][name] != expected[3][name]]
        for variant in ("software", "malformed-first-repository"):
            expected = _run(reference, Path(temp) / f"python-zenodo-{variant}", zenodo=variant)
            actual = _run(native, Path(temp) / f"rust-zenodo-{variant}", zenodo=variant)
            assert actual[:2] == expected[:2], (actual[:2], expected[:2])
            assert actual[3] == expected[3], [name for name in actual[3] if actual[3][name] != expected[3][name]]
        for configured in (False, True):
            expected = _repository_export(
                reference, Path(temp) / f"python-discovery-{configured}", configured=configured
            )
            actual = _repository_export(native, Path(temp) / f"rust-discovery-{configured}", configured=configured)
            assert (actual.returncode, actual.stdout, actual.stderr) == (
                expected.returncode,
                expected.stdout,
                expected.stderr,
            )
            assert actual.returncode == 0
            data = json.loads(actual.stdout)
            assert data["name"] == ("Field compass" if configured else "Notebook compass")
            assert data["version"] == "1.0.0"
            assert "identifier" not in data
            assert "leaving out roles" in actual.stderr
        for idx, (filename, content) in enumerate(MANIFESTS):
            expected_exports = _manifest_freshness(reference, Path(temp) / f"python-manifest-{idx}", filename, content)
            actual_exports = _manifest_freshness(native, Path(temp) / f"rust-manifest-{idx}", filename, content)
            assert actual_exports == expected_exports, {
                name: (actual_exports[name], expected_exports[name])
                for name in EXPORTS
                if actual_exports[name] != expected_exports[name]
            }
        expected = _repository_export(reference, Path(temp) / "python-unsupported", unsupported=True)
        actual = _repository_export(native, Path(temp) / "rust-unsupported", unsupported=True)
        assert expected.returncode == 0
        assert "license" not in json.loads(expected.stdout)
        assert actual.returncode == 3
        assert actual.stdout == ""
        assert "native export" in actual.stderr
        assert "package.json" in actual.stderr
        for idx, bom in enumerate((b"", b"\xef\xbb\xbf")):
            assert _write_import_author(native, Path(temp) / f"rust-r-author-{idx}", bom=bom) == _write_import_author(
                reference, Path(temp) / f"python-r-author-{idx}", bom=bom
            )
        for case in ("reorder", "insert", "remove", "rename-without-orcid"):
            _r_author_fallback(reference, Path(temp) / f"python-r-fallback-{case}", case, native=False)
            _r_author_fallback(native, Path(temp) / f"rust-r-fallback-{case}", case, native=True)
        _export_spellings(native, Path(temp) / "rust-spellings")
    print(  # noqa: T201
        f"{len(EXPORTS) * (4 + len(MANIFESTS))} configured exports and 9 repository exports match Python; "
        "one unsupported peer refuses an incomplete export"
    )


def _export_spellings(native: Path, root: Path) -> None:
    root.mkdir()
    source = json.dumps(
        {
            "@context": "https://w3id.org/codemeta/4.0",
            "@type": "SoftwareSourceCode",
            "name": "Field compass",
            "author": [
                {"@type": "Person", "givenName": "Mira", "name": "Linden Mira"},
                {"@type": "Person", "givenName": "Val", "name": "Val River"},
                {"@type": "Person", "familyName": "Stone", "name": "Stone Jan"},
                {"@type": "Person", "givenName": "Team", "name": "Field compass Team"},
            ],
            "codeRepository": "git+ssh://git@codeberg.org:2222/example/field-compass.git",
            "identifier": "https://doi.org/10.5555/software",
            "publisher": {"@type": "Organization", "name": "Field instruments"},
            "datePublished": "2026-03-19",
        }
    )
    (root / "codemeta.json").write_text(source, encoding="utf-8")
    for fmt in ("bibtex", "ris", "csl-json", "apa", "endnote", "datacite", "jsonld"):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [native, "export", "--source", "codemeta.json", "--format", fmt],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        reference = browser_repository(
            "export", {"files": {"codemeta.json": source}, "source": "codemeta.json", "format": fmt}
        )
        assert result.returncode == 0, (fmt, result.stderr)
        assert result.stdout == reference["text"], (fmt, result.stdout, reference["text"])
        assert result.stderr.splitlines() == reference["notes"], (fmt, result.stderr, reference["notes"])


if __name__ == "__main__":
    _main()
