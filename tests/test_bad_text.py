"""Every file reader and command meets the same bad text: a lone surrogate escape and undecodable bytes.

A fix for one of these used to cover the file it was reported on and miss its siblings, so this test runs every
reader under every command instead of one case per bug.
"""

from pathlib import Path
from typing import TYPE_CHECKING

import pytest

if TYPE_CHECKING:
    from tests.conftest import Run

CFF = "cff-version: 1.2.0\nmessage: Cite it.\ntitle: lens\nversion: 1.0.0\nauthors:\n  - name: Lens Group\n"
SURROGATE = {
    "CITATION.cff": CFF.replace("title: lens", 'title: "lens \\ud800"'),
    "codemeta.json": '{"@context": "https://w3id.org/codemeta/3.0", "name": "lens\\ud800"}',
    ".zenodo.json": '{"title": "lens\\ud800"}',
    "package.json": '{"name": "lens", "version": "1.0.0", "description": "\\ud800"}',
    "_extension.yml": 'title: "lens \\ud800"\nversion: 1.0.0\n',
    "composer.json": '{"name": "lens/lens", "description": "\\ud800"}',
    "ro-crate-metadata.json": '{"@graph": [{"@id": "./", "name": "\\ud800"}]}',
    "croissant.json": '{"name": "\\ud800"}',
}
UNDECODABLE = [
    *SURROGATE,
    "pyproject.toml",
    "Cargo.toml",
    "typst.toml",
    "PKG-INFO",
    "DESCRIPTION",
    "Project.toml",
    "pom.xml",
    "citesync.toml",
]
COMMANDS = [("check",), ("write", "--diff"), ("export", "--format", "bibtex"), ("init", "--diff")]


def _run_all(tmp_path: Path, run: "Run") -> None:
    for command in COMMANDS:
        code, _, err = run(*command, "--root", str(tmp_path))
        assert isinstance(code, int), command
        assert "unexpected error" not in err, (command, err)


@pytest.mark.parametrize("name", SURROGATE)
def test_a_lone_surrogate_never_crashes(tmp_path: Path, run: "Run", name: str) -> None:
    if name != "CITATION.cff":
        (tmp_path / "CITATION.cff").write_text(CFF, encoding="utf-8")
    (tmp_path / name).write_text(SURROGATE[name], encoding="utf-8")
    _run_all(tmp_path, run)


@pytest.mark.parametrize("name", UNDECODABLE)
def test_undecodable_bytes_never_crash(tmp_path: Path, run: "Run", name: str) -> None:
    if name != "CITATION.cff":
        (tmp_path / "CITATION.cff").write_text(CFF, encoding="utf-8")
    (tmp_path / name).write_bytes(b"name = \xff\xfe\n")
    _run_all(tmp_path, run)
