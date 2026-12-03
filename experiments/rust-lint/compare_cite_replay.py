"""Compare offline DataCite replay to the installed Python command."""

# ruff: noqa: INP001, S101, T201

import json
import subprocess
import sys
import tempfile
from hashlib import sha256
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOI = "10.12345/Data"


def _capture(root: Path, body: bytes) -> None:
    responses = []
    for index, (provider, url, status, content) in enumerate(
        (
            ("crossref", "https://api.crossref.org/works/10.12345%2FData", 404, b""),
            ("datacite", "https://api.datacite.org/dois/10.12345%2FData", 200, body),
        ),
        1,
    ):
        name = f"response-{index}.bin"
        (root / name).write_bytes(content)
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
                args = ["cite", DOI, "--format", "csl-json", "--replay", str(root)]
                expected, actual = (
                    subprocess.run(  # noqa: S603 - two known local CLIs
                        [*command, *args], capture_output=True, check=False, timeout=30
                    )
                    for command in ([sys.executable, "-m", "citesync"], [str(rust)])
                )
                assert expected.returncode == 0, (kind, variant, expected.stderr)
                assert (actual.returncode, actual.stdout, actual.stderr) == (
                    expected.returncode,
                    expected.stdout,
                    expected.stderr,
                ), (kind, variant, actual, expected)
    print("20 offline DataCite replay cases match Python exit code, stdout, and stderr")


if __name__ == "__main__":
    _main(Path(sys.argv[1]).resolve())
