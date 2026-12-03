"""Compare offline DataCite replay to the installed Python command."""

# ruff: noqa: INP001, S101, T201

import json
import subprocess
import sys
import tempfile
from base64 import b64encode
from codecs import BOM_UTF16_BE, BOM_UTF16_LE, BOM_UTF32_BE, BOM_UTF32_LE
from hashlib import sha256
from pathlib import Path
from urllib.parse import quote

HERE = Path(__file__).resolve().parent
DOI = "10.12345/Data"


def _capture(root: Path, body: bytes, identifier: str = DOI) -> None:
    responses = []
    files = {}
    for index, (provider, url, status, content) in enumerate(
        (
            ("crossref", f"https://api.crossref.org/works/{quote(identifier, safe='')}", 404, b""),
            ("datacite", f"https://api.datacite.org/dois/{quote(identifier, safe='')}", 200, body),
        ),
        1,
    ):
        name = f"response-{index}.bin"
        (root / name).write_bytes(content)
        files[name] = b64encode(content).decode("ascii")
        responses.append(
            {
                "provider": provider,
                "url": url,
                "status": status,
                "retrieved_at": "2026-01-01T00:00:00+00:00",
                "file": name,
                "sha256": sha256(content).hexdigest(),
            }
        )
    mapping = HERE.parent.parent / "src/citesync/mapping-local.json"
    manifest = {"schema_version": 1, "mapping_sha256": sha256(mapping.read_bytes()).hexdigest(), "responses": responses}
    (root / "responses.json").write_text(json.dumps(manifest), encoding="utf-8")
    capture = {"manifest": manifest, "files": files}
    (root / "capture.json").write_text(json.dumps(capture), encoding="utf-8")
    (root / "report.json").write_text(json.dumps({"capture": capture}), encoding="utf-8")


def _compare(
    rust: Path,
    source: Path,
    error: bytes = b"",
    *,
    fmt: str = "csl-json",
    identifier: str = DOI,
    fallback: bytes = b"",
) -> None:
    args = ["cite", identifier, "--format", fmt, "--replay", str(source)]
    expected, actual = (
        subprocess.run(  # noqa: S603 - two known local CLIs
            [*command, *args], capture_output=True, check=False, timeout=30
        )
        for command in ([sys.executable, "-m", "citesync"], [str(rust)])
    )
    if fallback:
        assert expected.returncode == 0, expected
        assert expected.stdout, expected
        assert actual.returncode == 3, actual
        assert not actual.stdout, actual
        assert fallback in actual.stderr, actual
        return
    assert expected.returncode == actual.returncode == (3 if error else 0), (actual, expected)
    assert actual.stdout == expected.stdout, (actual, expected)
    if error:
        assert error in expected.stderr, expected
        assert error in actual.stderr, actual
    else:
        assert actual.stderr == expected.stderr, (actual, expected)


def _portable_edges(rust: Path, fixture: bytes, root: Path) -> None:
    _capture(root, fixture)
    source = root / "capture.json"
    capture = json.loads(source.read_text(encoding="utf-8"))
    capture["files"]["extension"] = {"note": "💡 Órbita"}
    content = json.dumps(capture, ensure_ascii=False)
    for encoding, bom in (
        ("utf-16-le", BOM_UTF16_LE),
        ("utf-16-be", BOM_UTF16_BE),
        ("utf-32-le", BOM_UTF32_LE),
        ("utf-32-be", BOM_UTF32_BE),
    ):
        body = content.encode(encoding)
        for prefix in (b"", bom):
            source.write_bytes(prefix + body)
            _compare(rust, source)
    source.write_text(content, encoding="utf-8")
    _compare(rust, source)
    for invalid in (7, None, {"label": "not base64"}):
        capture["files"]["response-2.bin"] = invalid
        source.write_text(json.dumps(capture), encoding="utf-8")
        _compare(rust, source, b"response-2.bin: expected a base64 citation response up to 4 MB")


def _additional_evidence(rust: Path, fixture: bytes, root: Path) -> None:
    _capture(root, fixture)
    source = root / "capture.json"
    capture = json.loads(source.read_text(encoding="utf-8"))
    rows = capture["manifest"]["responses"]
    payload = b'{"id":"https://openalex.org/W1234"}'
    rows.append(
        {
            "provider": "openalex",
            "url": "https://api.openalex.org/works/W1234",
            "status": 200,
            "retrieved_at": "2026-01-01T00:00:00Z",
            "file": "response-3.bin",
            "sha256": sha256(payload).hexdigest(),
        }
    )
    capture["files"]["response-3.bin"] = b64encode(payload).decode("ascii")
    source.write_text(json.dumps(capture), encoding="utf-8")
    _compare(rust, source)
    rows.reverse()
    old_files = capture["files"]
    capture["files"] = {}
    for index, row in enumerate(rows, 1):
        previous = row["file"]
        row["file"] = f"response-{index}.bin"
        capture["files"][row["file"]] = old_files[previous]
    source.write_text(json.dumps(capture), encoding="utf-8")
    _compare(rust, source)
    capture["files"]["response-1.bin"] = b64encode(b"tampered").decode("ascii")
    source.write_text(json.dumps(capture), encoding="utf-8")
    _compare(rust, source, b"checksum differs for response-1.bin")


def _source_identifiers(rust: Path, root: Path) -> None:
    from tests.test_cite import provider_responses  # noqa: PLC0415 - reuse the Python provider fixtures

    original = provider_responses()
    atom = "https://export.arxiv.org/api/query?id_list=2510.01234v2"
    author_evidence = "https://api.datacite.org/dois/10.48550%2FarXiv.2510.01234"
    github = "https://api.github.com/repos/lens-methods/lens-calibration/commits?per_page=1"
    snapshot = f"https://raw.githubusercontent.com/lens-methods/lens-calibration/{'d' * 40}"
    enriched = original | {
        atom: (200, original[atom][1].replace(b"Ada Valence", b"Ada van Valence")),
        author_evidence: (
            200,
            json.dumps(
                {
                    "data": {
                        "attributes": {
                            "creators": [
                                {"name": "van Valence, Ada", "nameType": "Personal"},
                            ]
                        }
                    }
                }
            ).encode(),
        ),
    }
    codemeta_only = original | {
        f"{snapshot}/CITATION.cff": (404, b""),
        f"{snapshot}/codemeta.json": (
            200,
            json.dumps(
                {
                    "@context": "https://w3id.org/codemeta/4.0",
                    "@type": "schema:Dataset",
                    "name": "Lens calibration data",
                    "version": "2.0.0",
                    "author": [{"@type": "Person", "givenName": "Ada", "familyName": "Valence"}],
                    "identifier": "https://doi.org/10.12345/Data",
                }
            ).encode(),
        ),
    }
    paper = "https://api.crossref.org/works/10.12345%2FPaper"
    crossref = json.loads(original[paper][1])
    crossref["message"]["issue"] = 1e-8
    scientific_issue = original | {paper: (200, json.dumps(crossref).encode())}
    repository_record = json.loads(codemeta_only[f"{snapshot}/codemeta.json"][1])
    repository_record["name"] = "Lens A\u0301tlas"
    non_nfc = codemeta_only | {f"{snapshot}/codemeta.json": (200, json.dumps(repository_record).encode())}
    mapping = HERE.parent.parent / "src/citesync/mapping-local.json"
    manifest = {"schema_version": 1, "mapping_sha256": sha256(mapping.read_bytes()).hexdigest()}
    for identifier, formats, urls, fixtures in (
        (
            "https://openalex.org/W1234",
            ("csl-json",),
            ["https://api.openalex.org/works/W1234", "https://api.crossref.org/works/10.12345%2FPaper"],
            original,
        ),
        ("10.12345/Paper", ("csl-json",), [paper], scientific_issue),
        ("arXiv:2510.01234v2", ("csl-json",), [atom, author_evidence], original),
        ("arXiv:2510.01234v2", ("csl-json",), [atom, author_evidence], enriched),
        (
            "https://github.com/lens-methods/lens-calibration.git",
            ("csl-json", "bibtex", "ris"),
            [github, f"{snapshot}/CITATION.cff"],
            original,
        ),
        (
            "https://github.com/lens-methods/lens-calibration.git",
            ("csl-json", "bibtex", "ris"),
            [github, f"{snapshot}/CITATION.cff", f"{snapshot}/codemeta.json"],
            codemeta_only,
        ),
        (
            "https://github.com/lens-methods/lens-calibration.git",
            ("csl-json", "bibtex", "ris"),
            [github, f"{snapshot}/CITATION.cff", f"{snapshot}/codemeta.json"],
            non_nfc,
        ),
    ):
        rows, files = [], {}
        for index, url in enumerate(urls, 1):
            status, content = fixtures[url]
            provider = url.split(".")[1]
            provider = "github" if provider == "githubusercontent" else provider
            name = f"response-{index}.bin"
            files[name] = b64encode(content).decode("ascii")
            rows.append(
                {
                    "provider": provider,
                    "url": url,
                    "status": status,
                    "retrieved_at": "2026-01-01T00:00:00Z",
                    "file": name,
                    "sha256": sha256(content).hexdigest(),
                }
            )
        source = root / "captures.json"
        source.write_text(json.dumps({"manifest": manifest | {"responses": rows}, "files": files}), encoding="utf-8")
        for fmt in formats:
            fallback = b"repository citations with non-NFC text" if fixtures is non_nfc else b""
            _compare(rust, source, fmt=fmt, identifier=identifier, fallback=fallback)


def _main(rust: Path) -> None:
    fixture = (HERE / "tests/fixtures/citation-export/datacite-response.json").read_bytes()
    for kind in ("Dataset", "Software", "JournalArticle", "ConferencePaper", "Preprint"):
        for variant in ("original", "invalid-date", "blank-date", "no-authors", "personal-single-name"):
            record = json.loads(fixture)
            attributes = record["data"]["attributes"]
            attributes["types"]["resourceTypeGeneral"] = kind
            if variant == "invalid-date":
                attributes["dates"][0]["date"] = "2025-02-29"
            elif variant == "blank-date":
                attributes["dates"][0]["date"] = ""
            elif variant == "no-authors":
                attributes["creators"] = []
            elif variant == "personal-single-name":
                attributes["creators"] = [{"name": "Valence", "nameType": "Personal"}]
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                _capture(root, json.dumps(record, ensure_ascii=False).encode())
                for source in (root, root / "capture.json", root / "report.json"):
                    for fmt in ("csl-json", "bibtex", "ris"):
                        _compare(rust, source, fmt=fmt)
    with tempfile.TemporaryDirectory() as temporary:
        _portable_edges(rust, fixture, Path(temporary))
    with tempfile.TemporaryDirectory() as temporary:
        _additional_evidence(rust, fixture, Path(temporary))
    with tempfile.TemporaryDirectory() as temporary:
        _source_identifiers(rust, Path(temporary))
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        identifier = "10.12345/Linsé"
        data = json.loads(fixture)
        data["data"]["attributes"]["doi"] = identifier
        _capture(root, json.dumps(data).encode(), identifier)
        for fmt in ("csl-json", "bibtex", "ris"):
            _compare(
                rust, root / "capture.json", fmt=fmt, identifier=identifier, fallback=b"use the Python citesync command"
            )
    print("256 offline citation replay cases match Python output or the expected refusal")


if __name__ == "__main__":
    _main(Path(sys.argv[1]).resolve())
