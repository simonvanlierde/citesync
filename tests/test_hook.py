"""The hook in .pre-commit-hooks.yaml runs when any file citesync reads or exports may change, and only then."""

import re
from pathlib import Path
from unittest.mock import MagicMock, Mock

import pytest
from ruamel.yaml import YAML

from citesync import _hook, cli
from citesync.export import DEFAULT_NAMES
from citesync.formats import CITATION_FILES, IMPORTS, MANIFESTS

HOOK = YAML(typ="safe").load(Path(__file__).parent.parent / ".pre-commit-hooks.yaml")[0]
# an export may have any name with its suffix, such as docs/lensgrind.bib
NAMES = [
    *CITATION_FILES,
    *MANIFESTS,
    *IMPORTS,
    "citesync.toml",
    ".citesync.toml",
    *DEFAULT_NAMES.values(),
    "lensgrind.bib",
    "dataset.codemeta.json",
]


@pytest.mark.parametrize("name", NAMES)
@pytest.mark.parametrize("folder", ["", "src/core/"])
def test_files_pattern_matches_at_any_depth(name: str, folder: str) -> None:
    assert re.search(HOOK["files"], folder + name)


@pytest.mark.parametrize("path", ["README.md", "xCITATION.cff", "package.json.bak", "uv.lock", "citation.bib.bak"])
def test_files_pattern_skips_other_files(path: str) -> None:
    assert not re.search(HOOK["files"], path)


def test_write_hook_runs_only_when_asked() -> None:
    check, write = YAML(typ="safe").load(Path(__file__).parent.parent / ".pre-commit-hooks.yaml")
    assert check["entry"] == "citesync-hook check"
    assert (write["entry"], write["stages"], write["files"]) == ("citesync-hook write", ["manual"], check["files"])


def test_hook_runs_its_own_release_and_propagates_exit(monkeypatch: pytest.MonkeyPatch) -> None:
    process = MagicMock()
    process.wait.return_value = 3
    probe = Mock(return_value=process)
    monkeypatch.delenv("CITESYNC_ENGINE", raising=False)
    monkeypatch.setattr(_hook.shutil, "which", lambda _name: "/bin/uv")
    monkeypatch.setattr(_hook, "version", lambda _name: "0.11.0")
    monkeypatch.setattr(_hook.sys, "argv", ["citesync-hook", "write"])
    monkeypatch.setattr(_hook.subprocess, "Popen", probe)
    with pytest.raises(SystemExit) as failure:
        _hook.entry()
    assert failure.value.code == 3
    probe.assert_called_once_with(["/bin/uv", "tool", "run", "--from", "citesync==0.11.0", "citesync", "write"])


@pytest.mark.parametrize(("engine", "available"), [("python", "/bin/uv"), ("rust", None), ("rust", "/broken/uv")])
def test_hook_can_keep_running_the_git_installed_python(
    monkeypatch: pytest.MonkeyPatch, engine: str, available: str | None
) -> None:
    probe = Mock(side_effect=SystemExit(2))
    monkeypatch.setenv("CITESYNC_ENGINE", engine)
    monkeypatch.setattr(_hook.shutil, "which", lambda _name: available)
    spawn = Mock(side_effect=OSError("could not start uv"))
    monkeypatch.setattr(_hook.subprocess, "Popen", spawn)
    monkeypatch.setattr(cli, "entry", probe)
    with pytest.raises(SystemExit) as failure:
        _hook.entry()
    assert failure.value.code == 2
    probe.assert_called_once_with()
    assert spawn.called == (available == "/broken/uv")
