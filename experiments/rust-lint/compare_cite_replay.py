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

HERE = Path(__file__).resolve().parent
DOI = "10.12345/Data"


def _capture(root: Path, body: bytes) -> None:
    responses = []
    files = {}
    for index, (provider, url, status, content) in enumerate(
        (
            ("crossref", "https://api.crossref.org/works/10.12345%2FData", 404, b""),
            ("datacite", "https://api.datacite.org/dois/10.12345%2FData", 200, body),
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


def _compare(rust: Path, source: Path, error: bytes = b"") -> None:
    args = ["cite", DOI, "--format", "csl-json", "--replay", str(source)]
    expected, actual = (
        subprocess.run(  # noqa: S603 - two known local CLIs
            [*command, *args], capture_output=True, check=False, timeout=30
        )
        for command in ([sys.executable, "-m", "citesync"], [str(rust)])
    )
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


def _main(rust: Path) -> None:
    fixture = (HERE / "tests/fixtures/citation-export/datacite-response.json").read_bytes()
    for kind in ("Dataset", "Software", "JournalArticle", "ConferencePaper", "Preprint"):
        for variant in ("original", "invalid-date", "blank-date", "no-authors"):
            record = json.loads(fixture)
            attributes = record["data"]["attributes"]
            attributes["types"]["resourceTypeGeneral"] = kind
            if variant == "invalid-date":
                attributes["dates"][0]["date"] = "2025-02-29"
            elif variant == "blank-date":
                attributes["dates"][0]["date"] = ""
            elif variant == "no-authors":
                attributes["creators"] = []
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                _capture(root, json.dumps(record, ensure_ascii=False).encode())
                for source in (root, root / "capture.json", root / "report.json"):
                    _compare(rust, source)
    with tempfile.TemporaryDirectory() as temporary:
        _portable_edges(rust, fixture, Path(temporary))
    print("72 offline DataCite replay cases match Python output or the expected refusal")


if __name__ == "__main__":
    _main(Path(sys.argv[1]).resolve())
