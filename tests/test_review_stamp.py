"""The release review stamp hashes the tree the review saw, whatever the git config."""

import os
import shutil
import subprocess
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / ".github" / "scripts" / "review-stamp.sh"


def _git(repo: Path, *args: str) -> str:
    git = shutil.which("git")
    assert git is not None
    return subprocess.run([git, "-C", str(repo), *args], capture_output=True, text=True, check=True).stdout  # noqa: S603


def _stamp(repo: Path, *config: str) -> str:
    bash = shutil.which("bash")
    if bash is None:
        pytest.skip("bash is needed for the release script")
    env = {"PATH": os.environ["PATH"], "HOME": str(repo), "GIT_CONFIG_NOSYSTEM": "1"}
    for i, pair in enumerate(config):
        key, value = pair.split("=")
        env |= {"GIT_CONFIG_COUNT": str(len(config)), f"GIT_CONFIG_KEY_{i}": key, f"GIT_CONFIG_VALUE_{i}": value}
    return subprocess.run([bash, str(SCRIPT)], cwd=repo, env=env, capture_output=True, text=True, check=True).stdout  # noqa: S603


def test_the_stamp_covers_every_file_but_itself(tmp_path: Path) -> None:
    repo = tmp_path / "repo"
    repo.mkdir()
    _git(repo, "init", "-q")
    _git(repo, "config", "user.name", "Josiah Carberry")
    _git(repo, "config", "user.email", "josiah@example.org")
    (repo / "café data.txt").write_text("a\n", encoding="utf-8")
    _git(repo, "add", ".")
    _git(repo, "commit", "-qm", "first")
    stamp = _stamp(repo)
    assert _stamp(repo, "core.quotePath=false") == stamp

    (repo / ".github").mkdir()
    (repo / ".github" / "release-review").write_text(stamp, encoding="utf-8")
    _git(repo, "add", ".")
    _git(repo, "commit", "-qm", "stamp")
    assert _stamp(repo) == stamp

    (repo / "café data.txt").write_text("b\n", encoding="utf-8")
    _git(repo, "commit", "-qam", "change")
    assert _stamp(repo) != stamp
