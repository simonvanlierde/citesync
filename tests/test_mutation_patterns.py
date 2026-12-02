"""just/mutation_patterns.py: which mutmut patterns a diff or a shard selects."""

import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "just" / "mutation_patterns.py"

MODULE = """\
def plain(a):
    return a + 1


def stub():
    pass


@property
def decorated():
    return 2


def below():
    return 3


class Duck:
    def quack(self):
        return "quack" * 2
"""

pytestmark = pytest.mark.skipif(shutil.which("git") is None, reason="needs git")


def _git(repo: Path, *args: str) -> None:
    git = ["git", "-c", "user.name=Ada", "-c", "user.email=ada@example.org", *args]
    subprocess.run(git, cwd=repo, check=True)  # noqa: S603  # fixed arguments, git from PATH


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    """A git repo with one committed module under src/, mutated as pkg.mod."""
    (tmp_path / "pyproject.toml").write_text('[tool.mutmut]\nsource_paths = ["src"]\n', encoding="utf-8")
    (tmp_path / "src" / "pkg").mkdir(parents=True)
    (tmp_path / "src" / "pkg" / "mod.py").write_text(MODULE, encoding="utf-8")
    _git(tmp_path, "init", "-q")
    _git(tmp_path, "add", ".")
    _git(tmp_path, "commit", "-qm", "base", "--no-verify")
    return tmp_path


def _patterns(repo: Path, edit: str, new: str) -> list[str]:
    mod = repo / "src" / "pkg" / "mod.py"
    text = mod.read_text(encoding="utf-8")
    assert edit in text
    mod.write_text(text.replace(edit, new), encoding="utf-8")
    run = subprocess.run(  # noqa: S603  # fixed arguments
        [sys.executable, str(SCRIPT), "--since", "HEAD"],
        cwd=repo,
        check=True,
        capture_output=True,
        encoding="utf-8",
        env={**os.environ, "PYTHONIOENCODING": "utf-8"},
    )
    return run.stdout.split()


def test_a_changed_function_selects_its_mutants(repo: Path) -> None:
    assert _patterns(repo, "a + 1", "a + 2") == ["pkg.mod.x_plain__mutmut_*"]


def test_a_changed_method_selects_its_mutants(repo: Path) -> None:
    assert _patterns(repo, '"quack" * 2', '"quack" * 3') == ["pkg.mod.xǁDuckǁquack__mutmut_*"]


def test_a_function_without_mutants_selects_nothing(repo: Path) -> None:
    # Given only such a pattern, mutmut run stops with "nothing matches".
    assert _patterns(repo, "    pass\n", "    ...\n") == []
    assert _patterns(repo, "return 2", "return 4") == []


def test_deleting_a_decorator_selects_the_function_below(repo: Path) -> None:
    assert _patterns(repo, "@property\n", "") == ["pkg.mod.x_decorated__mutmut_*"]


def _run(repo: Path, *args: str) -> list[str]:
    run = subprocess.run(  # noqa: S603  # fixed arguments
        [sys.executable, str(SCRIPT), *args],
        cwd=repo,
        check=True,
        capture_output=True,
        encoding="utf-8",
        env={**os.environ, "PYTHONIOENCODING": "utf-8"},
    )
    return run.stdout.split()


def test_the_shards_cover_every_function_once(repo: Path) -> None:
    """Without --since every function with mutants is selected, and N shards split them without overlap."""
    every = _run(repo)
    assert sorted(every) == [
        "pkg.mod.x_below__mutmut_*",
        "pkg.mod.x_plain__mutmut_*",
        "pkg.mod.xǁDuckǁquack__mutmut_*",
    ]
    shards = [_run(repo, "--shard", f"{k}/2") for k in (1, 2)]
    assert sorted(shards[0] + shards[1]) == sorted(every)
    assert all(shards)  # balanced: neither group is empty


@pytest.mark.parametrize("shard", ["0/2", "3/2", "1", "a/b"])
def test_a_bad_shard_is_a_usage_error(repo: Path, shard: str) -> None:
    run = subprocess.run(  # noqa: S603  # fixed arguments
        [sys.executable, str(SCRIPT), "--shard", shard], cwd=repo, capture_output=True, encoding="utf-8", check=False
    )
    assert (run.returncode, "--shard must be K/N" in run.stderr) == (2, True)


def test_orphans_are_listed_mutants_no_function_matches(repo: Path) -> None:
    (repo / "baseline.txt").write_text(
        "# comment\n\npkg.mod.x_plain__mutmut_1  kept\npkg.mod.x_gone__mutmut_3  renamed away\n", encoding="utf-8"
    )
    assert _run(repo, "--orphans", "baseline.txt") == ["pkg.mod.x_gone__mutmut_3"]
