"""Compare repository and keyword edits in an existing CFF file with Python."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

CODEMETA = {
    "@context": "https://w3id.org/codemeta/4.0",
    "@type": "SoftwareSourceCode",
    "name": "Lensgrind",
    "version": "1.0.0",
    "author": [{"@type": "Person", "givenName": "Riley", "familyName": "Example"}],
    "description": "A package for optics.",
    "license": "https://spdx.org/licenses/MIT",
    "codeRepository": "https://github.com/example/lensgrind",
    "keywords": ["Alpha", "old word", "new"],
}
CFF = (
    "cff-version: 1.2.0\n"
    "message: Cite this.\n"
    "title: Lensgrind\n"
    "version: 1.0.0\n"
    "authors:\n"
    "  - given-names: Riley\n"
    "    family-names: Example\n"
    "abstract: A package for optics.\n"
    "license: MIT\n"
    "repository-code: 'git+https://github.com/example/old.git' # a clone URL\n"
    "keywords:\n"
    "  - 'ALPHA' # retained\n"
    "  - 'old-word' # the old separators\n"
    "  - 'stale'\n"
)


def _run(executable: Path, root: Path) -> tuple[list[dict[str, str]], bytes]:
    root.mkdir()
    (root / "citesync.toml").write_text(
        'source = "codemeta.json"\nfiles = ["codemeta.json", "CITATION.cff"]\nmanifests = []\n',
        encoding="utf-8",
    )
    (root / "codemeta.json").write_text(json.dumps(CODEMETA, indent=2) + "\n", encoding="utf-8")
    target = root / "CITATION.cff"
    target.write_text(CFF, encoding="utf-8")

    def command(name: str, expected: int) -> list[dict[str, str]]:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, name, "--format", "json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        assert result.returncode == expected, (executable, name, result.stdout, result.stderr)
        return [
            finding
            for finding in json.loads(result.stdout)["findings"]
            if finding["rule"] in {"keywords-mismatch", "repository-mismatch"}
        ]

    findings = command("check", 1)
    command("write", 0)
    edited = target.read_bytes()
    command("write", 0)
    assert edited == target.read_bytes(), executable
    return findings, edited


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
    assert [finding["rule"] for finding in expected[0]] == ["keywords-mismatch", "repository-mismatch"], expected[0]
    assert actual == expected, (expected[0], actual[0])
    edited = CFF.replace("/old.git", "/lensgrind.git").replace("'old-word'", "'old word'").replace("'stale'", "'new'")
    assert actual[1] == edited.encode("utf-8")
    print("Repository and keyword findings, exit codes, CFF bytes and repeat write match Python")  # noqa: T201


if __name__ == "__main__":
    _main()
