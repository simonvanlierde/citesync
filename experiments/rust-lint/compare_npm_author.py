"""Compare existing npm author edits and refusals with the Python CLI."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

CFF = """cff-version: 1.2.0
message: Cite this.
title: Lens gauge
authors:
  - given-names: Josiah
    family-names: Carberry
  - given-names: Riley
    family-names: Example
"""
PACKAGE = '{{\n\t"author" : {author},\n "name": "lens-gauge", "extra" : 42\n}}\n'
CASES = (
    ('"Jess Example"', '"Josiah Carberry"', True, 1, 0),
    ('{ "name": "Jess Example" }', '{ "name": "Josiah Carberry" }', True, 1, 0),
    ('"Carberry, Josiah"', '"Carberry, Josiah"', True, 0, 0),
    ('"Jess Example <jess@example.org>"', '"Jess Example <jess@example.org>"', True, 1, 1),
    (
        '{ "name": "Jess Example", "email": "jess@example.org" }',
        '{ "name": "Jess Example", "email": "jess@example.org" }',
        True,
        1,
        1,
    ),
    ('"Jess Example"', '"Jess Example"', False, 1, 1),
)


def _run(executable: Path, root: Path) -> list[list[dict]]:
    root.mkdir()
    (root / "CITATION.cff").write_text(CFF, encoding="utf-8")
    config = root / "citesync.toml"
    package = root / "package.json"
    reports = []
    for before, after, opt_in, check_status, write_status in CASES:
        config.write_text('write-manifests = ["author"]\n' if opt_in else "", encoding="utf-8")
        original = PACKAGE.format(author=before).encode()
        expected = PACKAGE.format(author=after).encode()
        package.write_bytes(original)
        preview = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, "write", "--diff"], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert preview.returncode == int(expected != original), (executable, before, preview)
        assert bool(preview.stdout) == (expected != original)
        assert package.read_bytes() == original
        for operation, status, content in (
            ("check", check_status, original),
            ("write", write_status, expected),
            ("write", write_status, expected),
        ):
            result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
                [executable, operation, "--json"],
                cwd=root,
                capture_output=True,
                text=True,
                check=False,
                timeout=30,
            )
            assert result.returncode == status, (executable, before, operation, result.stdout, result.stderr)
            assert package.read_bytes() == content, (before, operation, package.read_bytes(), content)
            errors = [item for item in json.loads(result.stdout)["findings"] if item["severity"] == "error"]
            if operation == "write":
                # The native writer still emits generic manual-edit guidance on refusals.
                for item in errors:
                    item["message"] = item["message"].partition(" (edit it by hand")[0]
            for item in errors:
                # Native package readers do not yet annotate JSON paths with locations.
                item.pop("line")
                item.pop("column")
            reports.append(errors)
    assert (root / "CITATION.cff").read_text(encoding="utf-8") == CFF
    return reports


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
    assert actual == expected, (expected, actual)
    print("Existing npm author writes, refusals, and repeat behaviour match Python")  # noqa: T201


if __name__ == "__main__":
    _main()
