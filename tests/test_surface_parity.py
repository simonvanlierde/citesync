"""One fixture, the same engine result through CLI, browser Python and HTTP."""

import asyncio
import io
import json
from pathlib import Path
from urllib.parse import urlencode

import pytest
from lint_api import BASE, Upstream, handle

from citesync.cli import main
from citesync.surface import run


def _call(
    route: str, payload: dict | None = None, *, upstream: Upstream | None = None, **query: str
) -> tuple[int, dict]:
    body = json.dumps(payload).encode() if payload is not None else b""

    async def read_body() -> bytes:
        return body

    async def fetch_one(url: str) -> Upstream:
        assert upstream is not None
        assert url == query["url"]
        return upstream

    async def allow() -> bool:
        return True

    reply = asyncio.run(
        handle(
            "GET" if upstream or route == "rules" else "POST",
            f"{BASE}/{route}?{urlencode(query)}",
            {"content-type": "application/json"},
            read_body=read_body,
            fetch_one=fetch_one,
            allow=allow,
        )
    )
    return reply.status, json.loads(reply.body)


_FORM = {"title": "Lensgrind", "authors": [{"given": "Antonie", "family": "van Leeuwenhoek"}]}
_MANIFEST = '{"name":"lensgrind","version":"1.0.0","author":"Carberry Josiah"}'


@pytest.mark.parametrize(
    "payload",
    [
        {"details": _FORM, "archive": True, "edit": True},
        {"details": {"title": "Lensgrind"}, "draft": True},
        {"filename": "package.json", "text": _MANIFEST, "names": [{"given": "Josiah", "family": "Carberry"}]},
        {
            "filename": "codemeta.json",
            "text": '{"@context":"https://w3id.org/codemeta/3.0","name":"Lensgrind"}',
            "edit": True,
        },
    ],
)
def test_generate_parity(payload: dict, capsys: pytest.CaptureFixture[str], monkeypatch: pytest.MonkeyPatch) -> None:
    browser = asyncio.run(run("generate", payload))
    assert _call("generate", payload) == (200, browser)
    monkeypatch.setattr("sys.stdin", io.StringIO(json.dumps(payload)))
    assert main(["generate", "-"]) == 0
    assert json.loads(capsys.readouterr().out) == browser


@pytest.mark.parametrize("payload", [{"filename": "../CITATION.cff"}, {"details": {"authors": [False]}}, {"draft": 0}])
def test_invalid_generation_is_a_problem(payload: dict) -> None:
    status, body = _call("generate", payload)
    assert status == body["status"] == 400


@pytest.mark.parametrize("fmt", ["json", "sarif", "jsonl"])
def test_batch_lint_parity(
    fmt: str, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    files = {
        "codemeta.json": '{"@context":"https://w3id.org/codemeta/3.0","licence":"MIT"}',
        "pom.xml": "<project><name>Lensgrind</name></project>",
        "METADATA": "Metadata-Version: 2.4\nName: lensgrind\nLicense: Talk to the author\n",
        "DESCRIPTION": "Package: lensgrind\nTitle: Lensgrind\nLicense: file LICENSE\n",
        "package.json": "{",
        "nested/codemeta.json": '{\r "@context": "https://w3id.org/codemeta/3.0",\r broken\r}',
    }
    for name, text in files.items():
        path = tmp_path / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="")
    monkeypatch.chdir(tmp_path)
    payload = {"files": files, "format": fmt}
    browser = asyncio.run(run("validate", payload))
    assert _call("validate", payload) == (200, browser)
    assert main(["lint", *files, "--format", fmt]) == 1
    out = capsys.readouterr().out
    if fmt == "jsonl":
        assert out == browser["jsonl"]
    else:
        assert json.loads(out) == browser


def test_large_import_is_unreadable_in_both_input_modes(tmp_path: Path) -> None:
    from citesync.lint import lint_file, lint_text  # noqa: PLC0415

    path = tmp_path / "METADATA"
    text = "Metadata-Version: 2.4\r\nName: lensgrind\r\nSummary: " + "\r\n " * 340_000
    path.write_text(text, encoding="utf-8", newline="")
    found = lint_file(str(path))
    assert found == lint_text(text, str(path))
    assert [finding.rule for finding in found] == ["unreadable"]


def test_url_lint_uses_the_named_format_in_api_and_cli(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    url = "https://example.org/citation"
    upstream = Upstream(200, content_type="application/yaml", body=b"cff-version: 2.0\n")
    status, report = _call("lint", upstream=upstream, url=url, filename="CITATION.cff")
    assert status == 200
    assert report["findings"][0]["file"] == url
    assert report["summary"]["errors"] == 1

    def reply(target: str, filename: str) -> dict:
        assert (target, filename) == (url, "CITATION.cff")
        return report

    monkeypatch.setattr("citesync.remote.lint_url", reply)
    assert main(["lint-url", url, "--filename", "CITATION.cff"]) == 1
    assert json.loads(capsys.readouterr().out) == report


@pytest.mark.parametrize("url", ["http://example.org", "https://user:pass@example.org/metadata", "https://["])
def test_url_lint_never_sends_credentials(url: str, monkeypatch: pytest.MonkeyPatch) -> None:
    from citesync.errors import CheckError  # noqa: PLC0415
    from citesync.remote import lint_url  # noqa: PLC0415

    def unexpected_request(*_args: object) -> None:
        pytest.fail("the CLI contacted the service for a disallowed URL")

    monkeypatch.setattr("citesync.remote.build_opener", unexpected_request)
    with pytest.raises(CheckError, match="public HTTPS URL"):
        lint_url(url)


@pytest.mark.parametrize(
    ("operation", "payload", "argv"),
    [
        ("lookup", {"query": "titLE"}, ["titLE"]),
        ("rules", {}, ["--json"]),
        ("explain", {"rule": "name-mismatch"}, ["name-mismatch", "--json"]),
    ],
)
def test_reference_parity(operation: str, payload: dict, argv: list[str], capsys: pytest.CaptureFixture[str]) -> None:
    browser = asyncio.run(run(operation, payload))
    assert _call(operation, payload) == (200, browser)
    assert main([operation, *argv]) == 0
    assert json.loads(capsys.readouterr().out) == browser
