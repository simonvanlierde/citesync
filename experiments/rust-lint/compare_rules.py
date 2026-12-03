"""Compare the Rust rule commands with Python over the entire registry."""

# ruff: noqa: INP001, S101

import json
import os
import subprocess
import sys
from pathlib import Path


def _run(executable: Path, args: tuple[str, ...]) -> tuple[int, str, str]:
    result = subprocess.run(  # noqa: S603 - explicit local executables and fixtures
        [executable, *args],
        check=False,
        text=True,
        encoding="utf-8",
        capture_output=True,
        timeout=15,
        env={**os.environ, "COLUMNS": "80"},
    )
    return result.returncode, result.stdout, result.stderr


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).with_name("citesync").absolute()
    _, catalog, _ = _run(reference, ("rules", "--json"))
    cases = [
        ("rules",),
        ("rules", "--format", "text"),
        ("rules", "--json"),
        ("rules", "--format=json"),
        ("rules", "--format", "json"),
        ("rules", "--json", "--format=text"),
        ("rules", "--format=text", "--json"),
        ("rules", "--help"),
        ("rules", "--not-an-option"),
        ("rules", "--json", "--not-an-option"),
        ("rules", "--json", "--format=sarif"),
        ("rules", "--format"),
        ("rules", "--json=invalid"),
        ("explain", "--help"),
        ("explain", "nope"),
        ("explain", "--json", "nope"),
        ("explain", "--json", "version-mismatc"),
        ("explain", "version-mismatc"),
        ("explain", "--json"),
        ("explain", "unreadable", "extra", "--json"),
        ("explain", "--", "--unknown"),
    ]
    for row in json.loads(catalog)["rules"]:
        cases.append(("explain", row["rule"]))
        cases.append(("explain", row["rule"], "--json"))
    for args in cases:
        expected = _run(reference, args)
        actual = _run(native, args)
        assert actual == expected, (args, expected, actual)
    print(f"{len(cases)} rules and explain comparisons passed")  # noqa: T201 - test summary


if __name__ == "__main__":
    _main()
