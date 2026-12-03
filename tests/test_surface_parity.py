"""One fixture, the same engine result through CLI, browser Python and HTTP."""

import asyncio
import io
import json
from email.message import Message
from http.client import IncompleteRead
from pathlib import Path
from types import SimpleNamespace
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qs, urlencode, urlsplit
from urllib.request import Request

import pytest
from lint_api import BASE, Upstream, handle

from citesync.cli import main
from citesync.errors import CheckError
from citesync.remote import _NoRedirect, lint_url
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
    monkeypatch.setattr("sys.stdin", io.TextIOWrapper(io.BytesIO(json.dumps(payload).encode()), encoding="utf-8"))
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
    assert found == lint_text(text, path.as_posix())
    assert [finding.rule for finding in found] == ["unreadable"]


def test_url_lint_uses_the_named_format_in_api_and_cli(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    url = "https://example.org/citation?view=metadata&format=source"
    upstream = Upstream(200, content_type="application/yaml", body=b"cff-version: 2.0\n")
    status, report = _call("lint", upstream=upstream, url=url, filename="CITATION.cff")
    assert status == 200
    assert report["findings"][0]["file"] == url
    assert report["summary"]["errors"] == 1

    def reply(request: Request, timeout: int) -> io.BytesIO:
        assert timeout == 15
        endpoint = urlsplit(request.full_url)
        assert endpoint.netloc == "simonvanlierde.com"
        assert parse_qs(endpoint.query) == {"url": [url], "filename": ["CITATION.cff"]}
        assert (request.get_header("User-agent") or "").startswith("citesync/")
        return io.BytesIO(json.dumps(report).encode())

    monkeypatch.setattr("citesync.remote.build_opener", lambda *_args: SimpleNamespace(open=reply))
    assert main(["lint-url", url, "--filename", "CITATION.cff"]) == 1
    assert json.loads(capsys.readouterr().out) == report
    report["summary"]["errors"] = 0
    assert main(["lint-url", url, "--filename", "CITATION.cff"]) == 0


class _BoundedBody(io.BytesIO):
    def read(self, size: int | None = -1, /) -> bytes:
        assert size is not None
        assert 0 < size <= 4_000_001
        return super().read(size)


@pytest.mark.parametrize(
    ("code", "body", "message"),
    [
        (429, b'{"detail":"try again later"}', "try again later"),
        (503, b'{"detail":2}', "the API answered HTTP 503"),
        (502, b"not JSON", "the API answered HTTP 502"),
        (302, b"", "the API answered HTTP 302"),
        (None, b"", "did not return a lint report"),
    ],
)
def test_remote_lint_handles_transport_errors(
    code: int | None, body: bytes, message: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    def opener(handler: _NoRedirect) -> SimpleNamespace:
        assert handler.redirect_request(None, None, 302, "", {}, "https://example.org") is None

        def respond(request: Request, timeout: int) -> io.BytesIO:
            assert timeout == 15
            if code is None:
                msg = "unavailable"
                raise URLError(msg)
            raise HTTPError(request.full_url, code, "test response", Message(), _BoundedBody(body))

        return SimpleNamespace(open=respond)

    monkeypatch.setattr("citesync.remote.build_opener", opener)
    with pytest.raises(CheckError, match=message):
        lint_url("https://example.org/metadata")


@pytest.mark.parametrize(("status", "message"), [(200, "did not return a lint report"), (502, "answered HTTP 502")])
def test_url_lint_reports_an_interrupted_transfer(status: int, message: str, monkeypatch: pytest.MonkeyPatch) -> None:
    class Interrupted(io.BytesIO):
        def read(self, _size: int | None = -1, /) -> bytes:
            partial = b""
            raise IncompleteRead(partial, 10)

    def respond(request: Request, timeout: int) -> io.BytesIO:  # noqa: ARG001
        body = Interrupted()
        if status != 200:
            raise HTTPError(request.full_url, status, "test reply", Message(), body)
        return body

    monkeypatch.setattr("citesync.remote.build_opener", lambda *_args: SimpleNamespace(open=respond))
    with pytest.raises(CheckError, match=message):
        lint_url("https://example.org/codemeta.json")


@pytest.mark.parametrize("body", [b'{"unexpected": true}', b"[", b"[" * 1_500, b" " * 4_000_001])
def test_bad_remote_lint_response_keeps_stdout_one_document(
    body: bytes, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setattr(
        "citesync.remote.build_opener",
        lambda *_args: SimpleNamespace(open=lambda *_args, **_kwargs: _BoundedBody(body)),
    )
    assert main(["lint-url", "https://example.org/metadata"]) == 3
    assert json.loads(capsys.readouterr().out)["errors"]


@pytest.mark.parametrize(
    "url",
    [
        "http://example.org",
        "https://user:pass@example.org/metadata",
        "https://[",
        "https://127.0.0.1",
        "https://host.localhost",
        "https://[::1]",
        "https://192.168.1.1",
    ],
)
def test_url_lint_never_sends_private_addresses(url: str, monkeypatch: pytest.MonkeyPatch) -> None:
    def unexpected_request(*_args: object) -> None:
        pytest.fail("the CLI contacted the service for a disallowed URL")

    monkeypatch.setattr("citesync.remote.build_opener", unexpected_request)
    with pytest.raises(CheckError):
        lint_url(url)

    with pytest.raises(SystemExit) as exc:
        main(["lint-url", "https://example.org/metadata", "--filename", "bad.txt"])
    assert exc.value.code == 2


@pytest.mark.parametrize("text", [None, "{", "[]"])
def test_generate_rejects_bad_request_files(
    text: str | None, tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    path = tmp_path / "request.json"
    if text is not None:
        path.write_text(text, encoding="utf-8")
    assert main(["generate", str(path)]) == 3
    assert json.loads(capsys.readouterr().out)["errors"]


@pytest.mark.parametrize(
    ("operation", "payload"),
    [
        ("validate", {"files": {1: "{}"}}),
        ("validate", {"files": {f"{i}.json": "{}" for i in range(65)}}),
        ("validate", {"files": {"codemeta.json": "{}"}, "format": "xml"}),
        ("lookup", {"query": []}),
        ("explain", {"rule": None}),
        ("unknown", {}),
    ],
)
def test_explicit_input_errors(operation: str, payload: dict) -> None:
    with pytest.raises(CheckError):
        asyncio.run(run(operation, payload))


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
