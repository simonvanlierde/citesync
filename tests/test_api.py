"""The HTTP API's logic in api/src/lint_api.py, with fakes for the Workers runtime."""

import asyncio
import json
from collections.abc import Callable

import lint_api
import pytest
from lint_api import MAX_BYTES, Reply, Upstream, UpstreamError, check_url, handle

from citesync.cli import json_report
from citesync.lint import lint_text

BASE = "https://simonvanlierde.com/citesync/api/v1"
RECORD = json.dumps({"@context": "https://w3id.org/codemeta/3.0", "@type": "SoftwareSourceCode", "name": "x"}).encode()
GOOD = "https://example.org/record.json"


def _hops(*responses: Upstream | Exception) -> tuple[Callable, list[str]]:
    """A fetch that answers ``responses`` in turn and records the URLs asked for."""
    asked: list[str] = []
    pending = list(responses)

    async def fetch_one(url: str) -> Upstream:
        asked.append(url)
        got = pending.pop(0)
        if isinstance(got, Exception):
            raise got
        return got

    return fetch_one, asked


def _call(
    method: str,
    url: str,
    *,
    headers: dict[str, str] | None = None,
    body: bytes | None = b"",
    fetch_one: Callable | None = None,
    allowed: bool = True,
) -> Reply:
    async def read_body() -> bytes | None:
        return body

    async def allow() -> bool:
        return allowed

    async def no_fetch(_: str) -> Upstream:
        raise AssertionError

    return asyncio.run(
        handle(method, url, headers or {}, read_body=read_body, fetch_one=fetch_one or no_fetch, allow=allow)
    )


def _problem(reply: Reply) -> dict:
    assert reply.headers["content-type"] == "application/problem+json"
    assert reply.headers["cache-control"] == "no-store"
    detail = json.loads(reply.body)
    assert set(detail) == {"type", "title", "status", "detail"}
    assert detail["status"] == reply.status
    return detail


@pytest.mark.parametrize(
    ("url", "reason"),
    [
        ("http://example.org/a.json", "https://"),
        ("ftp://example.org/a.json", "https://"),
        ("https://user:pw@example.org/a.json", "user name"),
        ("https://example.org:8443/a.json", "default HTTPS port"),
        ("https://example.org:x/a.json", "not a valid URL"),
        ("https://127.0.0.1/a.json", "IP address"),
        ("https://[::1]/a.json", "IP address"),
        ("https://2130706433/a.json", "IP address"),
        ("https://0x7f.1/a.json", "IP address"),
        ("https://10.0.0.1./a.json", "IP address"),
        ("https://localhost/a.json", "public host"),
        ("https://api.localhost/a.json", "public host"),
        ("https://printer.local/a.json", "public host"),
        ("https://intranet/a.json", "public host"),
        ("https:///a.json", "no host"),
        ("https://example.org/a b", "without spaces"),
        ("https://example.org/" + "a" * 2048, "2048"),
    ],
)
def test_check_url_refuses(url: str, reason: str) -> None:
    assert reason in (check_url(url) or "")


@pytest.mark.parametrize("url", [GOOD, "https://example.org:443/a", "https://hssi.hsdcloud.org/api/x/?view=jsonld"])
def test_check_url_accepts(url: str) -> None:
    assert check_url(url) is None


def test_get_lints_the_fetched_record_as_the_cli_reports_it() -> None:
    fetch_one, asked = _hops(Upstream(200, content_type="application/ld+json; charset=utf-8", body=RECORD))
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one)
    assert (reply.status, asked) == (200, [GOOD])
    assert reply.body == json_report(lint_text(RECORD.decode(), GOOD), 1)
    assert reply.headers["cache-control"] == "public, max-age=300"
    assert reply.headers["etag"].startswith('"')


def test_get_answers_304_for_a_matching_etag() -> None:
    fetch_one, _ = _hops(*[Upstream(200, content_type="application/json", body=RECORD)] * 2)
    etag = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one).headers["etag"]
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", headers={"if-none-match": f"W/{etag}"}, fetch_one=fetch_one)
    assert (reply.status, reply.body) == (304, "")


def test_error_findings_still_answer_200() -> None:
    fetch_one, _ = _hops(Upstream(200, content_type="text/plain", body=b"not json"))
    report = json.loads(_call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one).body)
    assert [f["rule"] for f in report["findings"]] == ["unreadable"]
    assert report["findings"][0]["file"] == GOOD


def test_redirects_are_followed_and_each_is_checked() -> None:
    fetch_one, asked = _hops(
        Upstream(301, location="/moved.json"),
        Upstream(302, location="https://cdn.example.org/r.json"),
        Upstream(200, content_type="application/json", body=RECORD),
    )
    assert _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one).status == 200
    assert asked == [GOOD, "https://example.org/moved.json", "https://cdn.example.org/r.json"]


@pytest.mark.parametrize(
    ("hops", "status", "detail"),
    [
        ([Upstream(307, location="http://example.org/")], 502, "https://"),
        ([Upstream(308, location="https://169.254.169.254/")], 502, "IP address"),
        ([Upstream(301)], 502, "without a Location"),
        ([Upstream(302, location="/again")] * 4, 502, "more than 3 times"),
        ([Upstream(404)], 502, "HTTP 404"),
        ([Upstream(200, content_type="text/html; charset=utf-8", body=b"<html>")], 502, "HTML page"),
        ([Upstream(200, content_type="image/png", body=b"")], 502, "image/png"),
        ([Upstream(200, content_type="application/json", body=None)], 502, "larger than"),
        ([UpstreamError(timeout=True)], 504, "10 seconds"),
        ([UpstreamError()], 502, "could not be fetched"),
    ],
)
def test_unusable_upstreams_are_problems(hops: list, status: int, detail: str) -> None:
    fetch_one, _ = _hops(*hops)
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one)
    assert reply.status == status
    assert detail in _problem(reply)["detail"]


@pytest.mark.parametrize("query", ["", "?url=", f"?url={GOOD}&url={GOOD}", "?url=http://example.org/"])
def test_get_needs_one_https_url(query: str) -> None:
    assert _call("GET", f"{BASE}/lint{query}").status == 400


def test_post_lints_the_body_as_codemeta_json() -> None:
    reply = _call("POST", f"{BASE}/lint", headers={"content-type": "application/ld+json"}, body=RECORD)
    assert reply.status == 200
    assert reply.body == json_report(lint_text(RECORD.decode(), "codemeta.json"), 1)
    assert reply.headers["cache-control"] == "no-store"


def test_post_of_bytes_that_are_not_utf8_is_an_unreadable_finding() -> None:
    reply = _call("POST", f"{BASE}/lint", headers={"content-type": "application/json"}, body=b'{"a": "\xff"}')
    finding = json.loads(reply.body)["findings"][0]
    assert (reply.status, finding["rule"], finding["message"]) == (200, "unreadable", "not UTF-8 at byte 7")


@pytest.mark.parametrize(
    ("headers", "body", "status"),
    [
        ({"content-type": "text/html"}, RECORD, 415),
        ({}, RECORD, 415),
        ({"content-type": "application/json", "content-length": str(MAX_BYTES + 1)}, RECORD, 413),
        ({"content-type": "application/json"}, None, 413),
    ],
)
def test_post_refusals(headers: dict[str, str], body: bytes | None, status: int) -> None:
    assert _call("POST", f"{BASE}/lint", headers=headers, body=body).status == status


def test_rate_limited_lint_says_when_to_retry() -> None:
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", allowed=False)
    assert (reply.status, reply.headers["retry-after"]) == (429, "60")
    _problem(reply)


def test_rules_is_the_cli_rules_report() -> None:
    reply = _call("GET", f"{BASE}/rules")
    assert reply.status == 200
    assert {r["rule"] for r in json.loads(reply.body)["rules"]} >= {"unreadable", "name-mismatch"}


@pytest.mark.parametrize("path", ["", "/", "/openapi.json"])
def test_openapi_inlines_the_report_schema(path: str) -> None:
    doc = json.loads(_call("GET", f"{BASE}{path}").body)
    assert doc["openapi"].startswith("3.1")
    assert set(doc["paths"]) == {"/lint", "/rules"}
    assert "findings" in doc["components"]["schemas"]["Report"]["properties"]


@pytest.mark.parametrize(
    ("method", "path", "status"),
    [("GET", "/nope", 404), ("DELETE", "/lint", 405), ("POST", "/rules", 405), ("PUT", "", 405)],
)
def test_unknown_routes_and_methods(method: str, path: str, status: int) -> None:
    assert _call(method, f"{BASE}{path}").status == status


def test_user_agent_names_the_version_and_repo() -> None:
    assert lint_api.USER_AGENT.startswith("citesync-api/")
    assert lint_api.REPO in lint_api.USER_AGENT
