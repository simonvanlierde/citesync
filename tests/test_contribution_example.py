"""The documented contribution example: source edits fail check, lost fields stay lost, recorded hashes are true."""

import hashlib
import importlib.metadata
import json
import re
import subprocess
import sys
from pathlib import Path

from tests.test_contribution_contract import CONTRACT, cli, contribution_repo, snapshot  # noqa: F401 - pytest fixture

ROOT = Path(__file__).resolve().parents[1]
ROLE = "https://credit.niso.org/contributor-roles/software/"


def export(root: Path, fmt: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(  # noqa: S603 - fixed interpreter and test-owned arguments
        [sys.executable, "-m", "citesync", "export", "--format", fmt, "--root", str(root)],
        capture_output=True,
        text=True,
        check=False,
    )


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def test_changing_the_source_fails_check_until_write_copies_it(contribution_repo: Path) -> None:  # noqa: F811
    root = contribution_repo
    assert cli(root, "write").returncode == 0
    assert cli(root, "check").returncode == 0
    path = root / "codemeta.json"
    path.write_text(path.read_text(encoding="utf-8").replace('"1.0.0"', '"1.0.1"'), encoding="utf-8")
    failed = cli(root, "check")
    assert failed.returncode == 1
    assert {f["file"] for f in json.loads(failed.stdout)["findings"] if f["severity"] == "error"} == {
        "CITATION.cff",
        ".zenodo.json",
    }
    assert cli(root, "write").returncode == 0
    assert cli(root, "check").returncode == 0
    before = snapshot(root)
    assert cli(root, "write").returncode == 0
    assert snapshot(root) == before


def test_formats_without_a_slot_lose_roles_and_contributors_without_conversion(contribution_repo: Path) -> None:  # noqa: F811
    root = contribution_repo
    assert cli(root, "write").returncode == 0
    for name in ("CITATION.cff", ".zenodo.json"):
        assert ROLE not in (root / name).read_text(encoding="utf-8")
    assert "Johnson" not in (root / "CITATION.cff").read_text(encoding="utf-8")
    zenodo = json.loads((root / ".zenodo.json").read_text(encoding="utf-8"))
    assert zenodo["contributors"][0]["type"] == "DataManager"  # hand-set type kept, none derived from the role
    # Exports are made whole from the source, so they show what each format drops.
    zenodo_export = export(root, "zenodo")
    assert "leaving out contributor: Zenodo needs a type" in zenodo_export.stderr
    for fmt in ("jsonld", "bibtex", "ris"):
        out = export(root, fmt).stdout
        assert ROLE not in out
        assert "Example Lab" not in out
    assert "Johnson" not in export(root, "bibtex").stdout


def test_recorded_versions_and_hashes_match_the_files() -> None:
    docs = (ROOT / "docs" / "contributions.md").read_text(encoding="utf-8")
    assert f"| citesync | {importlib.metadata.version('citesync')} |" in docs
    source = (ROOT / "src" / "citesync" / "MAPPING_SOURCE").read_text(encoding="utf-8")
    for token in re.findall(r"^(?:tag|commit) (\S+)|^sha256 (\S+)", source, re.MULTILINE):
        assert next(t for t in token if t) in docs
    for name in ("codemeta.json", "matrix-roster.json", "matrix-attribution.json"):
        assert sha256(CONTRACT / name) in docs
