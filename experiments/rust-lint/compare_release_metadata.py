"""Compare release artifact metadata checks with the Python CLI."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

METADATA = """Metadata-Version: 2.6
Name: lensgrind
Version: 1.4.0
Author: Josiah Carberry
Author-email: Josiah Carberry <josiah@example.org>
License-Expression: Apache-2.0
Project-URL: Source Code, https://example.org/lensgrind

The distribution description.
"""
CFF = """cff-version: 1.2.0
message: Cite this.
title: Lensgrind
version: 1.4.0
license: Apache-2.0
repository-code: https://example.org/lensgrind
authors:
  - given-names: Josiah
    family-names: Carberry
"""
CONFIG = """[required-fields]
"CITATION.cff" = ["name", "version", "author", "license"]
"METADATA" = ["name", "version", "author", "license"]
"PKG-INFO" = ["name", "version", "author", "license"]
"""


def _check(executable: Path, root: Path, source: str, expected: int) -> list[dict]:
    result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
        [executable, "check", "--source", source, "--json"],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
        timeout=30,
    )
    assert result.returncode == expected, (executable, source, result.stdout, result.stderr)
    return [item for item in json.loads(result.stdout)["findings"] if item["severity"] == "error"]


def _run(executable: Path, root: Path) -> list[list[dict]]:
    root.mkdir()
    (root / "citesync.toml").write_text(CONFIG, encoding="utf-8")
    (root / "METADATA").write_text(METADATA, encoding="utf-8")
    pkg = METADATA.replace("\n", "\r\n").encode()
    (root / "PKG-INFO").write_bytes(pkg)
    target = root / "CITATION.cff"

    reports = []
    for source in ("METADATA", "PKG-INFO"):
        for content, expected in (
            (CFF, 0),
            (CFF.replace("1.4.0", "0.6.0"), 1),
            (CFF.replace("Apache-2.0", "MIT"), 1),
            (CFF.replace("/lensgrind", "/other"), 1),
            (CFF.replace("family-names: Carberry", "family-names: Example"), 1),
            (CFF, 0),
        ):
            target.write_text(content, encoding="utf-8")
            reports.append(_check(executable, root, source, expected))
        assert target.read_text(encoding="utf-8") == CFF
        assert (root / "METADATA").read_text(encoding="utf-8") == METADATA
        assert (root / "PKG-INFO").read_bytes() == pkg
    return reports


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
    assert actual == expected, (expected, actual)
    print("Release metadata checks and CFF drift match Python for METADATA and PKG-INFO")  # noqa: T201


if __name__ == "__main__":
    _main()
