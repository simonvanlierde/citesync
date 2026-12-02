"""Contracts for JSON, code-scanning paths and terminal colour."""

import json
import os
from pathlib import Path
from typing import TYPE_CHECKING

import jsonschema
import pytest

from citesync.cli import _colour
from tests.conftest import OUTPUT_SCHEMA

if TYPE_CHECKING:
    from tests.conftest import Run


def test_write_json_names_changed_files_even_when_quiet(tmp_path: Path, run: "Run") -> None:
    cff = 'cff-version: 1.2.0\nmessage: cite\ntitle: example\nversion: "1.0"\n'
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "name": "example", "version": "2.0"}
    (tmp_path / "CITATION.cff").write_text(cff, encoding="utf-8")
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    expected = [(["codemeta.json"], 1), ([], 0)]
    for changed, fixed in expected:
        code, out, err = run("write", "--json", "--quiet", "--root", str(tmp_path))
        report = json.loads(out)
        jsonschema.validate(report, OUTPUT_SCHEMA)
        assert (code, err, report["schema_version"], report["written_files"], report["fixed"]) == (
            0,
            "",
            1,
            changed,
            fixed,
        )
        assert "written" not in report  # init has a separate string field


def test_lint_uses_distinct_path_escaping_for_code_scanning(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, run: "Run"
) -> None:
    root = tmp_path / "repo"
    subdir = root / "metadata #1"
    subdir.mkdir(parents=True)
    (root / ".git").mkdir()
    (root / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    name = "naïve%23.json"
    external = tmp_path / "outside #1.json"
    (subdir / name).write_text("{", encoding="utf-8")
    external.write_text("{", encoding="utf-8")
    monkeypatch.chdir(subdir)

    code, out, _ = run("lint", "--format", "sarif", name, "../../outside #1.json")
    results = json.loads(out)["runs"][0]["results"]
    assert code == 1
    assert {r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] for r in results} == {
        "metadata%20%231/na%C3%AFve%2523.json",
        external.as_uri(),
    }

    code, out, _ = run("lint", "--format", "github", name)
    assert code == 1
    assert out.startswith("::error file=metadata #1/naïve%2523.json,")


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_sarif_follows_a_symlinked_directory_before_dotdot(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, run: "Run"
) -> None:
    """``link/../bad.json`` is ``actual/bad.json`` when ``link`` points at ``actual/sub``, as the OS opens it."""
    root = tmp_path / "repo"
    (root / "actual" / "sub").mkdir(parents=True)
    (root / ".git").mkdir()
    (root / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (root / "actual" / "bad.json").write_text("{", encoding="utf-8")
    (root / "link").symlink_to(root / "actual" / "sub")
    monkeypatch.chdir(root)
    code, out, _ = run("lint", "--format", "sarif", "link/../bad.json")
    result = json.loads(out)["runs"][0]["results"][0]
    assert code == 1
    assert result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] == "actual/bad.json"


@pytest.mark.parametrize(
    ("tty", "env", "expected"),
    [
        (True, {}, True),
        (False, {}, False),
        (True, {"TERM": "dumb"}, False),
        (True, {"CLICOLOR": "0"}, False),
        (False, {"CLICOLOR": "1"}, False),
        (False, {"CLICOLOR_FORCE": "1", "CLICOLOR": "0", "TERM": "dumb"}, True),
        (True, {"CLICOLOR_FORCE": "0"}, True),
        (False, {"CLICOLOR_FORCE": "0"}, False),
        (False, {"FORCE_COLOR": "1", "CLICOLOR_FORCE": "0", "TERM": "dumb"}, True),
        (False, {"NO_COLOR": "0", "CLICOLOR_FORCE": "1"}, False),
        (False, {"NO_COLOR": "", "CLICOLOR_FORCE": "1"}, True),
        (True, {"FORCE_COLOR": "false", "CLICOLOR_FORCE": "1"}, False),
    ],
)
def test_auto_colour(monkeypatch: pytest.MonkeyPatch, *, tty: bool, env: dict[str, str], expected: bool) -> None:
    monkeypatch.setattr("sys.stdout.isatty", lambda: tty)
    for name in ("TERM", "CLICOLOR", "CLICOLOR_FORCE", "NO_COLOR", "FORCE_COLOR"):
        monkeypatch.delenv(name, raising=False)
    for name, value in env.items():
        monkeypatch.setenv(name, value)
    assert _colour("auto") is expected
