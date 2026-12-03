"""An explicit file set produces the same files, diffs and findings as a checkout."""

import json
from asyncio import run as await_reply
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from hypothesis import given
from hypothesis import strategies as st
from lint_api import BASE, Upstream, handle

from citesync.config import Config
from citesync.errors import CheckError
from citesync.repository import run as repository
from citesync.surface import run_local
from citesync.write import write

if TYPE_CHECKING:
    from collections.abc import Callable

    from citesync.formats import Doc
    from citesync.mapping import Mapping
    from tests.conftest import Run

_PLANTED = Path(__file__).parent / "write" / "planted"
_CONFIG = """
files = ["codemeta.json", ".zenodo.json"]
write-manifests = ["version"]
exports = ["citations/work.bib"]
ignore = ["dataset-type-mismatch"]

[required-fields]
"CITATION.cff" = ["name", "author"]
"""


def _files(*names: str) -> dict[str, str]:
    return {name: (_PLANTED / name).read_bytes().decode("utf-8") for name in names}


def _checkout(root: Path, files: dict[str, str]) -> None:
    for name, content in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content.encode())


def _http(operation: str, payload: dict, *, status: int = 200) -> dict:
    async def read_body() -> bytes:
        return json.dumps(payload).encode()

    async def allow() -> bool:
        return True

    async def no_fetch(_: str) -> Upstream:
        raise AssertionError

    response = await_reply(
        handle(
            "POST",
            f"{BASE}/{operation}",
            {"content-type": "application/json"},
            read_body=read_body,
            allow=allow,
            fetch_one=no_fetch,
        )
    )
    assert response.status == status, response.body
    return json.loads(response.body)


@pytest.fixture(params=["playground", "http"])
def run_operation(request: pytest.FixtureRequest) -> "Callable[[str, dict], dict]":
    if request.param == "http":
        return _http

    def run_playground(operation: str, payload: dict) -> dict:
        return json.loads(json.dumps(run_local(operation, payload)))

    return run_playground


def test_check_and_write_findings_files_and_diff(
    tmp_path: Path, run: "Run", run_operation: "Callable[[str, dict], dict]"
) -> None:
    files = _files("CITATION.cff", "codemeta.json", "pyproject.toml") | {"citesync.toml": _CONFIG}
    # Exercise an unreadable target and preserve CRLF in the edits to another target.
    files["package.json"] = "{"
    files["codemeta.json"] = files["codemeta.json"].replace("\n", "\r\n")
    _checkout(tmp_path, files)
    _checkout(tmp_path, {".git/HEAD": "ref: refs/heads/test\n", ".git/refs/tags/v2.0.0": "a\n"})
    payload = {"files": files, "tags": ["v2.0.0"], "report_format": "sarif"}
    root = ("--root", str(tmp_path))

    check = run_operation("check", payload)
    status, stdout, stderr = run("check", "--json", *root)
    assert status == 1
    assert {k: v for k, v in check.items() if k not in {"sarif", "unused_ignores"}} == json.loads(stdout)
    assert any(f["rule"] == "version-behind-tag" for f in check["findings"])
    assert "dataset-type-mismatch" in stderr
    assert check["unused_ignores"] == ["dataset-type-mismatch"]
    assert check["sarif"] == json.loads(run("check", "--format", "sarif", *root)[1])

    written = run_operation("write", payload)
    assert written["diff"] == run("write", "--diff", *root)[1]
    status, stdout, _ = run("write", "--json", *root)
    assert status == 1  # the invalid package manifest is never overwritten
    assert {key: written[key] for key in json.loads(stdout)} == json.loads(stdout)
    assert written["sarif"] == json.loads(run("write", "--format", "sarif", *root)[1])
    assert files["package.json"] == (tmp_path / "package.json").read_text(encoding="utf-8")
    assert [f["file"] for f in written["unreadable"]] == ["package.json"]
    assert "\r\n" in written["files"]["codemeta.json"]
    assert written["fixed"] == len(written["fixed_findings"])
    assert written["files"] == {name: (tmp_path / name).read_bytes().decode() for name in written["written_files"]}
    rerun = run_operation("write", {**payload, "files": files | written["files"]})
    assert (rerun["files"], rerun["diff"], rerun["fixed"]) == ({}, "", 0)


def test_init_and_config_from_nested_source(
    tmp_path: Path, run: "Run", run_operation: "Callable[[str, dict], dict]"
) -> None:
    original = _files("codemeta.json")["codemeta.json"]
    files = {"meta/codemeta.json": original, "citesync.toml": 'files = [".zenodo.json"]\n'}
    _checkout(tmp_path, files)
    root = ("--root", str(tmp_path), "--source", "meta/codemeta.json", "--dataset-license", "CC0-1.0")
    payload = {"files": files, "source": "meta/codemeta.json", "dataset_license": "CC0-1.0"}

    result = run_operation("config", payload)
    code, stdout, stderr = run("config", "--json", *root)
    assert (code, stderr) == (0, "")
    assert {k: v for k, v in result.items() if k not in {"root", "text"}} == {
        k: v for k, v in json.loads(stdout).items() if k != "root"
    }
    assert result["root"] == "."
    assert result["text"] == run("config", *root)[1].split("\n", 1)[1].removesuffix("\n")

    result = run_operation("init", payload)
    assert result["diff"] == run("init", "--diff", *root)[1]
    assert not (tmp_path / "CITATION.cff").exists()
    code, stdout, stderr = run("init", "--json", *root)
    assert (code, stderr) == (0, "")
    assert {key: result[key] for key in json.loads(stdout)} == json.loads(stdout)
    assert result["files"] == {"CITATION.cff": (tmp_path / "CITATION.cff").read_bytes().decode()}


@pytest.mark.parametrize(
    "fmt", ["bibtex", "csl-json", "apa", "jsonld", "datacite", "ris", "endnote", "cff", "codemeta", "zenodo"]
)
def test_export_returns_cli_bytes_and_notes(
    fmt: str, tmp_path: Path, run: "Run", run_operation: "Callable[[str, dict], dict]"
) -> None:
    files = _files("CITATION.cff", "codemeta.json")
    metadata = json.loads(files["codemeta.json"])
    files["codemeta.json"] = json.dumps(metadata | {"publisher": "Example Press"})
    _checkout(tmp_path, files)
    code, stdout, stderr = run("export", "--root", str(tmp_path), "--format", fmt)
    assert code == 0, stderr
    result = run_operation("export", {"files": files, "format": fmt})
    assert result == {"format": fmt, "text": stdout, "notes": stderr.splitlines()}


@given(st.lists(st.text(alphabet="abcdefghijklmnopqrstuvwxyz", min_size=1, max_size=8), max_size=3))
def test_explicit_repositories_refuse_git_and_parent_paths(names: list[str]) -> None:
    for bad in ("..", ".git", ".GIT"):
        name = "/".join([*names, bad, "CITATION.cff"])
        with pytest.raises(CheckError, match="repo-relative"):
            repository("config", {"files": {name: ""}})


@pytest.mark.parametrize("name", ["/CITATION.cff", "C:/CITATION.cff", "a\\CITATION.cff", "./CITATION.cff", "a\0b"])
def test_explicit_repositories_require_canonical_relative_paths(name: str) -> None:
    with pytest.raises(CheckError, match="repo-relative"):
        repository("config", {"files": {name: ""}})


def test_invalid_virtual_repository_input() -> None:
    with pytest.raises(CheckError, match="both a file and a directory"):
        repository("config", {"files": {"a": "", "a/codemeta.json": ""}})
    with pytest.raises(CheckError, match="config paths must stay"):
        repository("config", {"files": {"citesync.toml": 'source = "nested/.git/codemeta.json"'}})
    with pytest.raises(CheckError, match=r"source file is missing from \.;"):
        repository("check", {"files": {}})
    with pytest.raises(CheckError, match="at most 128 segments"):
        repository("config", {"files": {"a/" * 128 + "CITATION.cff": ""}})


@pytest.mark.parametrize(
    ("setting", "parent", "child"),
    [
        ("exports", "nested.bib", "nested.bib/work.bib"),
        ("files", "codemeta.json", "codemeta.json/.zenodo.json"),
    ],
)
def test_write_rejects_an_output_that_would_be_both_file_and_directory(
    setting: str, parent: str, child: str, tmp_path: Path, run: "Run"
) -> None:
    config = f'{setting} = ["{parent}", "{child}"]'
    files = _files("CITATION.cff") | {"citesync.toml": config}
    _checkout(tmp_path, files)
    payload = {"files": files}
    message = f"{parent!r} and {child!r} require the same path to be a file and a directory"

    for args in (["--diff"], []):
        status, stdout, stderr = run("write", *args, "--root", str(tmp_path))
        assert (status, stdout) == (3, "")
        assert message in stderr
        assert {file.name for file in tmp_path.iterdir()} == set(files)
    with pytest.raises(CheckError) as error:
        run_local("write", payload)
    assert str(error.value) == message
    assert _http("write", payload, status=400)["detail"] == message


def test_explicit_repository_caps_file_count() -> None:
    files = {f"input-{i}.txt": "" for i in range(65)}
    with pytest.raises(CheckError, match="at most 64 files"):
        repository("config", {"files": files})
    assert repository("config", {"files": dict(list(files.items())[:64])})["origin"] == "defaults"


@pytest.mark.parametrize("setting", ["exports", "files", "manifests", "required-fields", "fill-missing"])
def test_explicit_repository_caps_config_paths(setting: str) -> None:
    name = {"exports": "citation.bib", "manifests": "Cargo.toml"}.get(setting, "codemeta.json")
    paths = [f"project-{i}/{name}" for i in range(51)]
    if setting == "fill-missing":
        config = f'files = {json.dumps(paths[:-1])}\ndataset-codemeta = "dataset.json"\n'
        paths[-1] = "dataset.json"
    else:
        config = ""
    if setting in {"required-fields", "fill-missing"}:
        config += f"[{setting}]\n" + "\n".join(f'"{path}" = ["name"]' for path in paths)
    else:
        config += f"{setting} = {json.dumps(paths)}\n"
    with pytest.raises(CheckError, match=rf"{setting}.*at most 50 paths"):
        repository("config", {"files": {"citesync.toml": config}})


@pytest.mark.parametrize("operation", ["config", "write"])
def test_explicit_repository_caps_output(operation: str, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("citesync.repository.MAX_OUTPUT_BYTES", 120)

    def no_patch(*_args: object, **_kwargs: object) -> str:
        pytest.fail("oversized changed files reached the diff builder")

    monkeypatch.setattr("citesync.repository.patch", no_patch)
    files = _files("CITATION.cff") | {"citesync.toml": 'files = ["codemeta.json"]\n'}
    with pytest.raises(CheckError, match=r"output.*120 bytes"):
        repository(operation, {"files": files})


def test_write_stops_assembling_an_oversized_diff(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("citesync.repository.MAX_OUTPUT_BYTES", 1_000)
    files = _files("CITATION.cff") | {
        "codemeta.json": json.dumps({"@context": "https://w3id.org/codemeta/3.0", "name": "x" * 2_000}),
    }
    with pytest.raises(CheckError, match="diff output exceeds 1,000 bytes"):
        repository("write", {"files": files})


def test_write_output_limit_counts_all_changed_files(tmp_path: Path) -> None:
    _checkout(tmp_path, _files("CITATION.cff"))
    config = Config(files=("codemeta.json", ".zenodo.json"))
    texts, *_ = write(tmp_path, config, dry_run=True)
    assert set(texts) == {"codemeta.json", ".zenodo.json"}
    limit = sum(len(text.encode("utf-8")) for text in texts.values())
    assert write(tmp_path, config, dry_run=True, output_limit=limit)[0] == texts
    with pytest.raises(CheckError, match="write output exceeds"):
        write(tmp_path, config, dry_run=True, output_limit=limit - 1)


def test_write_previews_other_exports_after_one_is_refused() -> None:
    files = _files("CITATION.cff") | {"citesync.toml": 'exports = ["citation.datacite.xml", "citation.bib"]'}
    result = repository("write", {"files": files})
    assert set(result["files"]) == {"citation.bib"}
    assert any(f["file"] == "citation.datacite.xml" and "publisher" in f["message"] for f in result["findings"])


def test_write_reuses_unchanged_documents(monkeypatch: pytest.MonkeyPatch) -> None:
    from citesync import check  # noqa: PLC0415

    files = _files("CITATION.cff", "codemeta.json")
    paths = []
    original = check.read_doc

    def read_doc(
        root: Path, path: str, mapping: "Mapping", *, keep_empty_contributors: bool = False, fmt: str | None = None
    ) -> "Doc":
        paths.append(path)
        return original(root, path, mapping, keep_empty_contributors=keep_empty_contributors, fmt=fmt)

    monkeypatch.setattr(check, "read_doc", read_doc)
    result = repository("write", {"files": files})
    assert list(result["files"]) == ["codemeta.json"]
    assert paths == ["CITATION.cff", "codemeta.json", "codemeta.json"]


def test_write_refreshes_cargo_workspace_inheritance(tmp_path: Path, run: "Run") -> None:
    files = _files("CITATION.cff") | {
        "citesync.toml": 'manifests = ["Cargo.toml", "crates/child/Cargo.toml"]\nwrite-manifests = ["version"]',
        "Cargo.toml": '[workspace.package]\nversion = "0.9.0"\n',
        "crates/child/Cargo.toml": '[package]\nname = "child"\nversion.workspace = true\n',
    }
    _checkout(tmp_path, files)
    payload = {"files": files}
    result = repository("write", payload)
    assert set(result["files"]) == {"Cargo.toml"}
    _, stdout, _ = run("write", "--json", "--root", str(tmp_path))
    cli = json.loads(stdout)
    assert {key: result[key] for key in cli} == cli
    assert not any(f["rule"] == "version-mismatch" for f in result["findings"])
