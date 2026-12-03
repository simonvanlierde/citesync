"""The provider allowlist and the bounded fetch, against a loopback server."""

import re
import threading
from collections.abc import Iterator
from contextlib import nullcontext
from http.client import IncompleteRead
from http.server import BaseHTTPRequestHandler, HTTPServer
from socket import socket
from types import SimpleNamespace
from urllib.parse import urlsplit

import pytest

from citesync import cite_http
from citesync.cite_http import _provider, fetch
from citesync.errors import CheckError


@pytest.mark.parametrize(
    "url",
    [
        "http://api.crossref.org/works/10.12345%2FPaper",
        "https://api.crossref.org/works/10.12345%2FPaper#top",
        "https://evil.api.crossref.org/works/10.12345%2FPaper",
        "https://ada@api.crossref.org/works/10.12345%2FPaper",
        "https://api.crossref.org:443/works/10.12345%2FPaper",
    ],
)
def test_provider_refuses_other_endpoints(url: str) -> None:
    with pytest.raises(CheckError, match="unsupported citation metadata endpoint"):
        _provider(url)


def test_provider_accepts_an_allowlisted_https_host() -> None:
    assert _provider("https://api.crossref.org/works/10.12345%2FPaper") == "crossref"


class _Handler(BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        status = int(self.path.strip("/"))
        self.send_response(status)
        if status in {301, 302, 308}:
            self.send_header("Location", "http://127.0.0.1:1/elsewhere")
        body = b"x" * 64 if status == 200 else b""
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002 - the base method names it
        pass


@pytest.fixture
def loopback(monkeypatch: pytest.MonkeyPatch) -> Iterator[str]:
    """A local server, admitted over http only for this test."""

    def provider(url: str) -> str:
        assert urlsplit(url).hostname == "127.0.0.1"
        return "loopback"

    monkeypatch.setattr(cite_http, "_provider", provider)
    server = HTTPServer(("127.0.0.1", 0), _Handler)
    thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True)
    thread.start()
    yield f"http://127.0.0.1:{server.server_port}"
    server.shutdown()
    server.server_close()


def test_fetch_reads_a_body(loopback: str) -> None:
    assert fetch(f"{loopback}/200") == (200, b"x" * 64)


def test_fetch_returns_404_as_no_record(loopback: str) -> None:
    assert fetch(f"{loopback}/404") == (404, b"")


@pytest.mark.parametrize("status", [301, 308])
def test_fetch_reports_a_permanent_move(loopback: str, status: int) -> None:
    message = f"loopback reports the resource moved (HTTP {status}); cite its current URL"
    with pytest.raises(CheckError, match=f"^{re.escape(message)}$"):
        fetch(f"{loopback}/{status}")


def test_fetch_does_not_follow_a_temporary_redirect(loopback: str) -> None:
    with pytest.raises(CheckError, match=r"^loopback unavailable \(HTTP 302\)$"):
        fetch(f"{loopback}/302")


def test_fetch_refuses_a_body_over_the_cap(loopback: str, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(cite_http, "MAX_RESPONSE_BYTES", 10)
    with pytest.raises(CheckError, match="exceeds"):
        fetch(f"{loopback}/200")


@pytest.mark.usefixtures("loopback")
def test_fetch_reports_a_closed_port() -> None:
    with socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    with pytest.raises(CheckError, match=r"^loopback unavailable$"):
        fetch(f"http://127.0.0.1:{port}/200")


def test_cite_reports_an_interrupted_transfer(monkeypatch: pytest.MonkeyPatch) -> None:
    def interrupted(_size: int) -> bytes:
        partial = b""
        raise IncompleteRead(partial, 10)

    reply = SimpleNamespace(status=200, read=interrupted)
    opener = SimpleNamespace(open=lambda *_args, **_kwargs: nullcontext(reply))
    monkeypatch.setattr(cite_http, "build_opener", lambda *_args: opener)
    with pytest.raises(cite_http.ProviderError, match="crossref unavailable"):
        fetch("https://api.crossref.org/works/10.12345%2FPaper")
