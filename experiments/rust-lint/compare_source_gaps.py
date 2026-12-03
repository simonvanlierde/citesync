"""Compare read-only repository source gaps against Python."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

CFF = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lens gauge\n"
CODEMETA = {"@context": "https://w3id.org/codemeta/4.0", "name": "Lens gauge"}
DATASET = CODEMETA | {"@type": "https://schema.org/Dataset"}
ADA = {"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}
GRACE = {"@type": "Person", "givenName": "Grace", "familyName": "Hopper"}

CASES = (
    {
        "CITATION.cff": CFF + "version: ''\n",
        "codemeta.json": CODEMETA | {"version": "1.0.0"},
        ".zenodo.json": {"title": "Lens gauge", "version": "2.0.0"},
        "Cargo.toml": "[package]\nname = 'lens-gauge'\nversion = '1.0.0'\n",
        "citesync.toml": 'files = [".zenodo.json", "codemeta.json"]\nwrite-manifests = ["version"]\n',
    },
    {
        "CITATION.cff": CFF,
        "codemeta.json": CODEMETA | {"name": "Scale gauge"},
        "Cargo.toml": "[package]\nname = 'lens-gauge'\n",
        "citesync.toml": 'source = "Cargo.toml"\n',
    },
    {
        "CITATION.cff": CFF + "keywords: [gauge, lens]\n",
        "codemeta.json": CODEMETA | {"keywords": ["gauge", "mirror"]},
        "Cargo.toml": "[package]\nname = 'lens-gauge'\nkeywords = ['gauge']\n",
        "citesync.toml": 'source = "Cargo.toml"\n',
    },
    {
        "CITATION.cff": CFF + "authors:\n  - given-names: Grace\n    family-names: Hopper\n",
        "codemeta.json": CODEMETA | {"author": [{"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}]},
        ".zenodo.json": {"title": "Lens gauge"},
        "citesync.toml": 'source = ".zenodo.json"\n',
    },
    {
        "CITATION.cff": CFF,
        "codemeta.json": CODEMETA | {"license": "https://spdx.org/licenses/Apache-2.0"},
        ".zenodo.json": {"title": "Lens gauge", "license": "mit"},
        "dataset.codemeta.json": CODEMETA
        | {"@type": "https://schema.org/Dataset", "license": "https://spdx.org/licenses/CC0-1.0"},
        "citesync.toml": 'dataset-license = "CC0-1.0"\n',
    },
    {
        "CITATION.cff": CFF + "authors: []\nkeywords: null\n",
        "other/CITATION.cff": CFF + "authors:\n  - given-names: Grace\n    family-names: Hopper\nkeywords: [lens]\n",
        "codemeta.json": CODEMETA
        | {"author": [{"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}], "keywords": ["mirror"]},
        "citesync.toml": 'files = ["other/CITATION.cff", "codemeta.json"]\n',
    },
    {
        "CITATION.cff": CFF,
        "codemeta.json": CODEMETA | {"author": [ADA, GRACE]},
        "pyproject.toml": '[project]\nname = "lens-gauge"\nauthors = [{name = "Grace Hopper"}]\n',
        "package.json": {"name": "lens-gauge", "author": "Lovelace, Ada <ada@example.org>"},
        "citesync.toml": 'manifests = ["package.json", "pyproject.toml"]\nwrite-manifests = ["author"]\n',
    },
    {
        "CITATION.cff": CFF + "authors:\n  - given-names: Ada\n    family-names: Lovelace\n",
        "codemeta.json": CODEMETA | {"author": [GRACE]},
        "Cargo.toml": "[package]\nname = 'lens-gauge'\nauthors = []\n",
        "typst.toml": "[package]\nname = 'lens-gauge'\nauthors = ['Lovelace Ada <ada@example.org>']\n",
        "composer.json": {"name": "example/lens-gauge", "authors": [{"name": "Ada Lovelace"}]},
        "citesync.toml": 'source = "Cargo.toml"\n',
    },
    {
        "CITATION.cff": CFF,
        "codemeta.json": CODEMETA | {"version": "2.0.0", "license": "https://spdx.org/licenses/MIT"},
        "archive/data.json": DATASET | {"version": "1.0.0", "license": "https://spdx.org/licenses/CC0-1.0"},
        "citesync.toml": 'dataset-codemeta = "archive/data.json"\n',
    },
)


def _run(executable: Path, root: Path, files: dict[str, str | dict]) -> list[list[dict]]:
    root.mkdir()
    original = {name: text if isinstance(text, str) else json.dumps(text) for name, text in files.items()}
    for name, text in original.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode())
    reports = []
    for args, expected in ((("check", "--json"), 1), (("write", "--diff"), 0), (("write", "--json"), 1)):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, *args], cwd=root, capture_output=True, text=True, check=False, timeout=30
        )
        assert result.returncode == expected, (executable, args, result.stdout, result.stderr)
        if "--diff" in args:
            assert not result.stdout
            continue
        report = json.loads(result.stdout)
        if args[0] == "write":
            assert report["written_files"] == []
            assert report["fixed"] == 0
        findings = [finding for finding in report["findings"] if finding["severity"] == "error"]
        # The current Rust repository reader only attaches positions for CFF.
        reports.append([{k: v for k, v in finding.items() if k not in {"line", "column"}} for finding in findings])
    assert {name: (root / name).read_bytes() for name in original} == {
        name: text.encode() for name, text in original.items()
    }
    return reports


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        for index, files in enumerate(CASES):
            expected = _run(reference, Path(temp) / f"python-{index}", files)
            actual = _run(native, Path(temp) / f"rust-{index}", files)
            assert actual == expected, (index, actual, expected)
    print(f"{len(CASES)} source-gap cases match Python findings and leave the files unchanged")  # noqa: T201


if __name__ == "__main__":
    _main()
