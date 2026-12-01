"""``citesync lint``: the per-file CodeMeta rules over many files, with no source or config."""

import io
import json
import os
from collections.abc import Callable
from pathlib import Path
from typing import TYPE_CHECKING

import jsonschema
import pytest

from citesync import formats
from citesync.formats import read_doc
from citesync.lint import lint_file
from citesync.mapping import load_mapping
from citesync.rules import RULES
from tests.conftest import OUTPUT_SCHEMA

if TYPE_CHECKING:
    from tests.conftest import Run

CONTEXT = "https://w3id.org/codemeta/3.0"
ADA = "https://orcid.org/0000-0002-1825-0097"


def _codemeta(**body: object) -> str:
    return json.dumps({"@context": CONTEXT, "name": "x", **body})


# file content: the (term, rule) findings lint gives it
FILES: dict[str, tuple[str | bytes, list[tuple[str | None, str]]]] = {
    "valid": (_codemeta(author=[{"@type": "Person", "@id": ADA, "givenName": "Ada"}]), []),
    "typo": (_codemeta(licence="MIT"), [("licence", "unknown-term")]),
    "prefixed": (_codemeta(**{"ex:colour": "red"}), [("ex:colour", "foreign-term")]),
    "dangling": (
        _codemeta(author={"@type": "Role", "schema:author": ADA, "roleName": "Software"}),
        [("author", "role-dangling")],
    ),
    "not-json": ("{", [(None, "unreadable")]),
    "not-codemeta": (json.dumps({"@context": "https://schema.org", "name": "x"}), [(None, "unreadable")]),
    "no-mapping": ("[]", [(None, "unreadable")]),
    "latin-1": (b'{"name": "\xe9"}', [(None, "unreadable")]),
    "too-deep": (
        '{"@context": "' + CONTEXT + '", "keywords": ' + "[" * 5000 + "]" * 5000 + "}",
        [(None, "unreadable")],
    ),
}


def _write(path: Path, content: str | bytes) -> None:
    path.write_bytes(content if isinstance(content, bytes) else content.encode())


def _corpus(root: Path) -> Path:
    for name, (content, _) in FILES.items():
        (root / name).mkdir(parents=True)
        _write(root / name / "codemeta.json", content)
    (root / ".hidden").mkdir()
    (root / ".hidden" / "codemeta.json").write_text("{", encoding="utf-8")  # skipped: hidden directory
    (root / "valid" / "other.json").write_text("{", encoding="utf-8")  # skipped: not codemeta.json
    return root


@pytest.mark.parametrize(("name", "expected"), [(n, e) for n, (_, e) in FILES.items()])
def test_lint_file(tmp_path: Path, name: str, expected: list[tuple[str | None, str]]) -> None:
    path = tmp_path / f"{name}.json"  # read as CodeMeta whatever its name
    _write(path, FILES[name][0])
    assert [(f.term, f.rule) for f in lint_file(str(path))] == expected


def test_an_unreadable_finding_keeps_the_parser_position(tmp_path: Path) -> None:
    path = tmp_path / "codemeta.json"
    path.write_text('{\n  "name": }', encoding="utf-8")
    [found] = lint_file(str(path))
    assert (found.line, found.column, found.message) == (2, 11, "Expecting value")


@pytest.mark.parametrize("caller", ["lint", "check"])
def test_nesting_too_deep_for_the_term_walk_is_unreadable(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, caller: str
) -> None:
    """json.loads takes deeper nesting than the term walk, so both callers of codemeta_rules report it."""

    def overflow(*_: object) -> None:
        raise RecursionError

    monkeypatch.setattr(formats, "stray_terms", overflow)
    path = tmp_path / "codemeta.json"
    path.write_text(_codemeta(), encoding="utf-8")
    if caller == "lint":
        assert [(f.rule, f.message) for f in lint_file(str(path))] == [("unreadable", "metadata is nested too deeply")]
    else:
        with pytest.raises(formats.UnreadableError, match="nested too deeply"):
            read_doc(tmp_path, "codemeta.json", load_mapping())


@pytest.mark.parametrize(
    ("make", "message"),
    [
        (os.mkfifo, "not a regular file"),  # a FIFO would block the read
        (os.mkdir, "cannot read: Is a directory"),
        (lambda _: None, "cannot read: No such file or directory"),
    ],
    ids=["fifo", "directory-by-list", "missing"],
)
def test_a_path_that_is_not_a_file_is_unreadable(tmp_path: Path, make: Callable[[Path], object], message: str) -> None:
    path = tmp_path / "x.json"
    make(path)
    assert [(f.rule, f.message) for f in lint_file(str(path))] == [("unreadable", message)]


def test_lint_walks_a_directory(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    code, out, _ = run("lint", "--json")
    report = json.loads(out)
    assert code == 1
    severities = [RULES[rule].severity for _, found in FILES.values() for _, rule in found]
    counts = {s: severities.count(s) for s in ("error", "warning", "info")}
    assert report["summary"] == {
        "files": len(FILES),
        "errors": counts["error"],
        "warnings": counts["warning"],
        "info": 0,
    }
    jsonschema.validate(report, OUTPUT_SCHEMA)
    expected = sorted((f"{name}/codemeta.json", rule) for name, (_, found) in FILES.items() for _, rule in found)
    assert sorted((f["file"], f["rule"]) for f in report["findings"]) == expected


def test_lint_exits_0_on_warnings_only(tmp_path: Path, run: "Run") -> None:
    path = tmp_path / "codemeta.json"
    _write(path, FILES["prefixed"][0])
    code, out, _ = run("lint", str(path))
    assert code == 0
    assert out.endswith("0 errors, 1 warning in 1 file\n")


def test_jsonl_prints_one_line_per_file(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    code, out, _ = run("lint", "--format", "jsonl", "valid", "typo")
    assert code == 1
    lines = [json.loads(line) for line in out.splitlines()]
    assert [(line["file"], [f["rule"] for f in line["findings"]]) for line in lines] == [
        ("valid/codemeta.json", []),
        ("typo/codemeta.json", ["unknown-term"]),
    ]


def test_jsonl_walks_directories_in_order(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    _, out, _ = run("lint", "--format", "jsonl")
    assert [json.loads(line)["file"] for line in out.splitlines()] == [f"{n}/codemeta.json" for n in sorted(FILES)]


def test_a_path_named_twice_is_linted_once(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    _, out, _ = run("lint", "--json", "typo", "typo/codemeta.json", "./typo/codemeta.json")
    assert json.loads(out)["summary"]["files"] == 1


@pytest.mark.skipif(os.name != "posix" or os.geteuid() == 0, reason="needs POSIX permissions and a non-root user")
def test_a_directory_it_cannot_list_is_unreadable(tmp_path: Path, run: "Run") -> None:
    locked = _corpus(tmp_path) / "locked"
    locked.mkdir()
    locked.chmod(0)
    try:
        _, out, _ = run("lint", "--json", str(tmp_path))
    finally:
        locked.chmod(0o700)
    found = [(f["file"], f["message"]) for f in json.loads(out)["findings"] if f["file"] == str(locked)]
    assert found == [(str(locked), "cannot list: Permission denied")]


@pytest.mark.skipif(os.name != "posix", reason="POSIX file names are bytes")
def test_a_file_name_that_is_not_utf8_is_printed_escaped(tmp_path: Path, run: "Run") -> None:
    name = os.fsdecode(b"\xff.json")
    (tmp_path / name).write_text("{", encoding="utf-8")
    code, out, _ = run("lint", str(tmp_path / name))
    assert code == 1
    assert "\\xff.json:1:2: error[unreadable]" in out


def test_files_from(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("sys.stdin", io.StringIO("typo/codemeta.json\n\nmissing.json\n"))
    code, out, _ = run("lint", "--json", "--files-from", "-", "valid")
    assert code == 1
    found = [(f["file"], f["rule"]) for f in json.loads(out)["findings"]]
    assert found == [("missing.json", "unreadable"), ("typo/codemeta.json", "unknown-term")]


def test_an_empty_files_from_list_lints_nothing(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("sys.stdin", io.StringIO(""))
    code, out, _ = run("lint", "--json", "--files-from", "-")
    assert (code, json.loads(out)["summary"]["files"]) == (0, 0)


def test_a_nul_byte_in_the_list_is_one_unreadable_path(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("sys.stdin", io.StringIO("a\0b\nvalid/codemeta.json\n"))
    code, out, _ = run("lint", "--json", "--files-from", "-")
    assert (code, [f["rule"] for f in json.loads(out)["findings"]]) == (1, ["unreadable"])


@pytest.mark.parametrize("fmt", ["github", "sarif"])
def test_code_scanning_paths_are_relative_to_the_repo(
    tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch, fmt: str
) -> None:
    (tmp_path / ".git").mkdir()
    (tmp_path / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    _corpus(tmp_path / "sub")
    monkeypatch.chdir(tmp_path / "sub" / "valid")
    _, out, _ = run("lint", "--format", fmt, str(tmp_path / "sub" / "typo"), "../not-json")
    assert "sub/typo/codemeta.json" in out
    assert "sub/not-json/codemeta.json" in out
    assert str(tmp_path) not in out
    assert ".." not in out


def test_sarif_says_when_github_would_drop_results(tmp_path: Path, run: "Run", monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(_corpus(tmp_path))
    monkeypatch.setattr("citesync.cli._SARIF_LIMIT", 1)
    _, _, err = run("lint", "--format", "sarif")
    assert "GitHub code scanning keeps the first 1" in err


def test_lint_help_has_its_own_exit_codes(run: "Run", capsys: pytest.CaptureFixture[str]) -> None:
    with pytest.raises(SystemExit):
        run("lint", "--help")
    out = capsys.readouterr().out
    assert "--files-from list can't be read" in out
    assert "a bad config" not in out
    assert "--verbose" not in out


def test_an_unreadable_files_from_list_cannot_run(tmp_path: Path, run: "Run") -> None:
    code, _, err = run("lint", "--files-from", str(tmp_path / "nope"))
    assert code == 3
    assert "cannot read the list of paths" in err
