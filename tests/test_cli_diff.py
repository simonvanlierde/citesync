"""A preview leaves the project alone and describes edits a patch tool can apply."""

import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path
from typing import TYPE_CHECKING

import pytest

if TYPE_CHECKING:
    from tests.conftest import Run

CFF = "cff-version: 1.2.0\nmessage: cite\ntitle: Radium\nversion: 1.0.0\n"
CODEMETA = '{"@context":"https://w3id.org/codemeta/3.0","name":"Radium","version":"2.0.0"}\n'


def _snapshot(root: Path) -> dict[Path, bytes | Path]:
    return {
        p.relative_to(root): p.readlink() if p.is_symlink() else hashlib.sha256(p.read_bytes()).digest()
        for p in root.rglob("*")
        if p.is_symlink() or p.is_file()
    }


def _verify_preview(root: Path, run: "Run") -> None:
    before = _snapshot(root)
    code, out, _ = run("write", "--diff", "--root", str(root))
    assert code == 1
    assert _snapshot(root) == before

    patched = root.with_name("patched")
    shutil.copytree(root, patched, symlinks=True)
    git = shutil.which("git")
    assert git is not None
    result = subprocess.run(  # noqa: S603 - fixed git subcommand
        [git, "-c", "core.autocrlf=false", "apply"], cwd=patched, input=out.encode(), capture_output=True, check=False
    )
    assert result.returncode == 0, result.stderr
    assert run("write", "--root", str(root))[0] == 0
    assert _snapshot(patched) == _snapshot(root)


@pytest.mark.parametrize(
    "original",
    [
        '{"@context":"https://w3id.org/codemeta/3.0","name":"Radium","version":"2.0.0"}',
        '{"@context":"https://w3id.org/codemeta/3.0","name":"Radium","description":"a\u2028b","version":"2.0.0"}\n',
        '{\r\n  "@context": "https://w3id.org/codemeta/3.0",\r\n  "name": "Radium",\r\n  "version": "2.0.0"\r\n}\r\n',
    ],
    ids=["no-final-lf", "unicode-line-separator", "crlf"],
)
def test_preview_is_an_applicable_patch(tmp_path: Path, run: "Run", original: str) -> None:
    root = tmp_path / "repo"
    root.mkdir()
    (root / "CITATION.cff").write_bytes(CFF.encode())
    (root / "codemeta.json").write_bytes(original.encode())
    (root / "uv.lock").write_bytes(b"version = 1\n")
    _verify_preview(root, run)


@pytest.mark.skipif(os.name != "posix", reason="needs a tab in a file name")
@pytest.mark.parametrize(
    "name", ["notes\tpart.bib", 'préprint\t"part".bib', "back\\slash.bib", "préprint.bib", "notes part.bib"]
)
def test_preview_quotes_a_tab_in_a_file_name(tmp_path: Path, run: "Run", name: str) -> None:
    root = tmp_path / "repo"
    root.mkdir()
    (root / "CITATION.cff").write_bytes(CFF.encode())
    (root / "citesync.toml").write_text(f"exports = {json.dumps([name])}\n", encoding="utf-8")
    (root / name).write_bytes(b"stale\n")
    _verify_preview(root, run)


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize("target_state", ["existing", "missing", "missing-parent", "also-selected"])
def test_preview_patches_an_in_repo_symlink_target(tmp_path: Path, run: "Run", target_state: str) -> None:
    root = tmp_path / "repo"
    root.mkdir()
    if target_state != "missing-parent":
        (root / "actual").mkdir()
    (root / "CITATION.cff").write_bytes(CFF.encode())
    target = Path("actual/codemeta.json")
    files = ["codemeta.json", target.as_posix()] if target_state == "also-selected" else ["codemeta.json"]
    (root / "citesync.toml").write_text(f"files = {json.dumps(files)}\n", encoding="utf-8")
    (root / "codemeta.json").symlink_to(target)
    if target_state in {"existing", "also-selected"}:
        (root / target).write_bytes(CODEMETA.encode())
    _, patch, err = run("write", "--diff", "--root", str(root))
    patched = [line.removeprefix("+++ b/") for line in patch.splitlines() if line.startswith("+++ b/")]
    assert patched == [target.as_posix()]
    assert "in 1 file" in err
    reported = root.with_name("reported")
    shutil.copytree(root, reported, symlinks=True)
    _, out, err = run("write", "--json", "--root", str(reported))
    assert json.loads(out)["written_files"] == patched, err
    _verify_preview(root, run)
    assert (root / "codemeta.json").is_symlink()


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_preview_refuses_the_same_outside_target_as_write(tmp_path: Path, run: "Run") -> None:
    root = tmp_path / "repo"
    root.mkdir()
    (root / "CITATION.cff").write_bytes(CFF.encode())
    (root / "citesync.toml").write_bytes(b'files = ["codemeta.json"]\n')
    target = tmp_path / "outside.json"
    (root / "codemeta.json").symlink_to(target)
    before = _snapshot(root)
    preview = run("write", "--diff", "--root", str(root))
    assert preview == run("write", "--root", str(root))
    assert (preview[0], preview[1]) == (3, "")
    assert "resolves outside the repo root" in preview[2]
    assert _snapshot(root) == before
    assert not target.exists()


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
@pytest.mark.parametrize("flags", [[], ["--diff"]], ids=["write", "preview"])
def test_write_rejects_different_edits_to_one_target(tmp_path: Path, run: "Run", flags: list[str]) -> None:
    (tmp_path / "CITATION.cff").write_bytes(CFF.encode())
    (tmp_path / "codemeta.json").write_text(
        '{"@context":"https://w3id.org/codemeta/3.0","name":"Old name","title":"Old title","version":"2.0.0"}\n',
        encoding="utf-8",
    )
    (tmp_path / ".zenodo.json").symlink_to("codemeta.json")
    before = _snapshot(tmp_path)
    code, out, err = run("write", *flags, "--root", str(tmp_path))
    assert (code, out) == (3, "")
    assert "resolve to the same file with different edits" in err
    assert _snapshot(tmp_path) == before
