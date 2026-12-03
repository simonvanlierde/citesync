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


def _tagged_project(executable: Path, root: Path) -> tuple[list[dict], list[dict], dict[str, bytes]]:
    root.mkdir()
    for filename, content in FILES.items():
        (root / filename).write_text(content, encoding="utf-8")
    (root / "citesync.toml").write_text(
        FILES["citesync.toml"].replace('"pyproject.toml"]', '"pyproject.toml", "package.json"]'),
        encoding="utf-8",
    )
    (root / "package.json").write_text("{", encoding="utf-8")
    git = root / ".git"
    git.mkdir()
    (git / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (git / "packed-refs").write_text("a refs/tags/v2.2.0\n", encoding="utf-8")
    results = []
    for command in ("check", "write"):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, command, "--json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        assert result.returncode == 1, (executable, command, result.stdout, result.stderr)
        output = json.loads(result.stdout)
        results.append([f for f in output["findings"] if f["rule"] in {"unreadable", "version-behind-tag"}])
    return results[0], results[1], {name: (root / name).read_bytes() for name in (*FILES, "package.json")}


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
        tagged_rust = _tagged_project(native, Path(temp) / "tagged-rust")
        tagged_python = _tagged_project(reference, Path(temp) / "tagged-python")
    assert tagged_rust == tagged_python, (tagged_rust[:2], tagged_python[:2])
    assert actual == expected, [name for name in FILES if actual[name] != expected[name]]
    print("Configured Cargo, PEP 621 and CodeMeta writes, release tags and malformed package reports match Python")  # noqa: T201


if __name__ == "__main__":
    _main()
