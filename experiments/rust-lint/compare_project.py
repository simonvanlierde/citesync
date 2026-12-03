"""Compare a real configured write, including manifest version spellings, to Python."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

FILES = {
    "CITATION.cff": (
        'cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lensgrind\nversion: "2.1rc2"\nlicense: MIT\n'
        "authors:\n  - given-names: Ada\n    family-names: Lovelace\n"
    ),
    "codemeta.json": json.dumps(
        {
            "@context": "https://w3id.org/codemeta/3.0",
            "name": "Lensgrind",
            "version": "0.1.0",
            "license": "https://spdx.org/licenses/MIT",
            "author": [{"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}],
        },
        indent=2,
    )
    + "\n",
    "Cargo.toml": '[package]\nname = "lensgrind"\nversion = "0.1.0" # keep\nlicense = "MIT"\n',
    "pyproject.toml": '[project]\nname = "lensgrind"\nversion = "0.1.0" # keep\nlicense = "MIT"\n',
    "citesync.toml": (
        'files = ["codemeta.json"]\nmanifests = ["Cargo.toml", "pyproject.toml"]\nwrite-manifests = ["version"]\n'
    ),
}


def _run(executable: Path, root: Path) -> dict[str, bytes]:
    root.mkdir()
    for filename, content in FILES.items():
        (root / filename).write_text(content, encoding="utf-8")
    for command, expected in (("check", 1), ("write", 0), ("check", 0)):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, command, "--format", "json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        assert result.returncode == expected, (executable, command, result.stdout, result.stderr)
    return {name: (root / name).read_bytes() for name in FILES}


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
    assert actual == expected, [name for name in FILES if actual[name] != expected[name]]
    print("Configured Cargo, PEP 621 and CodeMeta writes match Python byte for byte")  # noqa: T201


if __name__ == "__main__":
    _main()
