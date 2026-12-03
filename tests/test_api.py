"""The HTTP API's logic in api/src/lint_api.py, with fakes for the Workers runtime."""

import asyncio
import json
from collections.abc import Callable
from pathlib import Path
from typing import Any
from urllib.parse import quote

import lint_api
import pytest
from lint_api import MAX_BYTES, Reply, Upstream, UpstreamError, check_url, handle, rate_key, wants_body
from wasm_compute import WasmCompute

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
    cite_fetch: Callable | None = None,
    allowed: bool = True,
    compute: WasmCompute | None = None,
) -> Reply:
    async def read_body() -> bytes | None:
        return body

    async def allow() -> bool:
        return allowed

    async def no_fetch(_: str) -> Upstream:
        raise AssertionError

    return asyncio.run(
        handle(
            method,
            url,
            headers or {},
            read_body=read_body,
            fetch_one=fetch_one or no_fetch,
            cite_fetch=cite_fetch,
            allow=allow,
            compute=compute,
        )
    )


def test_wasm_post_uses_the_backend_and_preserves_wire_output() -> None:
    calls = []

    async def compute(request: dict[str, Any]) -> tuple[int, bytes]:
        calls.append(request)
        return 200, b'{"file":"codemeta.json","findings":[]}'

    expected = _call("POST", BASE + "/lint", headers={"content-type": "application/json"}, body=RECORD)
    actual = _call(
        "POST",
        BASE + "/lint",
        headers={"content-type": "application/json"},
        body=RECORD,
        compute=WasmCompute(compute),
    )
    assert actual == expected
    assert calls == [{"operation": "lint", "filename": "codemeta.json", "text": RECORD.decode()}]


def _problem(reply: Reply) -> dict:
    assert reply.headers["content-type"] == "application/problem+json"
    assert reply.headers["cache-control"] == "no-store"
    detail = json.loads(reply.body)
    assert set(detail) == {"type", "title", "status", "detail"}
    assert detail["status"] == reply.status
    return detail


# Each is accepted by urlsplit as a public host, but fetch() reads it as loopback, an IP or a local name.
PARSER_BYPASSES = [
    "https://127.0.0.1\\.example.org/",
    "https://localhost\\.example.org/a.json",
    "https://169.254.169.254\\.x.org/",
    "https://127.0.0.1%2E/",
    "https://127.0.0.%31/",
    "https://%6c%6f%63%61%6c%68%6f%73%74.example/",
    "https://\uff11\uff12\uff17.\uff10.\uff10.\uff11/",
    "https://\uff4c\uff4f\uff43\uff41\uff4c\uff48\uff4f\uff53\uff54.\uff4c\uff4f\uff43\uff41\uff4c/",
    "https://x.localhost%2E/",
    "https://127.0.0.1\u3002/",
    "https://exa\x7fmple.com/",
]
SELF_URLS = [
    "https://simonvanlierde.com/citesync/api/v1/lint?url=x",
    "https://simonvanlierde.com/citesync/api",
    "https://SimonVanLierde.com./citesync/API/v1/",
    "https://simonvanlierde.com/citesync/x/../api/v1/rules",
    "https://simonvanlierde.com/citesync/%61pi/v1/",
    "https://simonvanlierde.com//citesync/api/v1/",
    "https://citesync-api.someone.workers.dev/citesync/api/v1/",
    "https://abc123-citesync-api.someone.workers.dev/",
]


@pytest.mark.parametrize("url", PARSER_BYPASSES + SELF_URLS)
def test_urls_fetch_would_read_differently_or_that_reach_this_api_are_refused(url: str) -> None:
    assert check_url(url)
    assert _call("GET", f"{BASE}/lint?url={quote(url, safe='')}").status == 400
    fetch_one, asked = _hops(Upstream(302, location=url))
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one)
    assert (reply.status, asked) == (502, [GOOD])
    assert "may not be fetched" in _problem(reply)["detail"]


@pytest.mark.parametrize(
    "url", ["https://simonvanlierde.com/citesync/codemeta.json", "https://simonvanlierde.com/citesync/apis.json"]
)
def test_other_pages_on_the_site_may_be_fetched(url: str) -> None:
    assert check_url(url) is None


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
        ("https://example.org/caf\u00e9.json", "non-ASCII"),
        ("https://ex_ample.org/a.json", "only ASCII letters"),
        ("https://example.org/" + "a" * 2048, "2048"),
    ],
)
def test_check_url_refuses(url: str, reason: str) -> None:
    assert reason in (check_url(url) or "")


@pytest.mark.parametrize("url", [GOOD, "https://example.org:443/a", "https://hssi.hsdcloud.org/api/x/?view=jsonld"])
def test_check_url_accepts(url: str) -> None:
    assert check_url(url) is None


@pytest.mark.parametrize(
    ("target", "filename", "content_type"),
    [
        (GOOD, None, "text/plain"),
        ("https://example.org/CITATION.cff", "CITATION.cff", "text/plain"),
        ("https://example.org/CITATION%2Ecff", "CITATION.cff", "application/octet-stream"),
    ],
)
def test_source_returns_utf8_for_local_editing_without_caching(
    target: str, filename: str | None, content_type: str
) -> None:
    content = b"example\r\n"
    fetch_one, asked = _hops(Upstream(200, content_type=content_type, body=content))
    reply = _call("GET", f"{BASE}/source?url={quote(target, safe='')}", fetch_one=fetch_one)
    assert (reply.status, asked) == (200, [target])
    assert reply.headers["cache-control"] == "no-store"
    assert reply.headers["content-type"] == "application/json"
    assert "etag" not in reply.headers
    assert json.loads(reply.body) == {"text": content.decode(), "filename": filename}


def test_source_shares_fetch_guards_and_rejects_non_utf8() -> None:
    assert _call("GET", f"{BASE}/source?url={GOOD}", allowed=False).status == 429
    assert _call("GET", f"{BASE}/source?url=http://example.org/").status == 400
    assert _call("POST", f"{BASE}/source?url={GOOD}").status == 405
    fetch_one, asked = _hops(Upstream(200, content_type="text/plain", body=b"example"))
    assert _call("GET", f"{BASE}/source?url={GOOD}&filename=CITATION.cff", fetch_one=fetch_one).status == 400
    assert asked == []
    fetch_one, _ = _hops(Upstream(200, content_type="text/plain", body=b"\xff"))
    assert _call("GET", f"{BASE}/source?url={GOOD}", fetch_one=fetch_one).status == 502


def test_get_lints_the_fetched_record_as_the_cli_reports_it() -> None:
    fetch_one, asked = _hops(Upstream(200, content_type="application/ld+json; charset=utf-8", body=RECORD))
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one)
    assert (reply.status, asked) == (200, [GOOD])
    assert reply.body == json_report(lint_text(RECORD.decode(), GOOD), 1)
    assert reply.headers["cache-control"] == "no-store"
    assert reply.headers["etag"].startswith('"')


@pytest.mark.parametrize("tag", ["W/{etag}", '"other", {etag}', "*"])
def test_get_answers_304_that_no_cache_keeps(tag: str) -> None:
    fetch_one, _ = _hops(*[Upstream(200, content_type="application/json", body=RECORD)] * 2)
    etag = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one).headers["etag"]
    headers = {"if-none-match": tag.format(etag=etag)}
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", headers=headers, fetch_one=fetch_one)
    assert (reply.status, reply.body, reply.headers["etag"]) == (304, "", etag)
    assert reply.headers["cache-control"] == "no-store"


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
        ([Upstream(302, location="https://[example.org/")], 502, "not a valid URL"),
        ([Upstream(301)], 502, "without a Location"),
        ([Upstream(302, location="/again")] * 4, 502, "more than 3 times"),
        ([Upstream(404)], 502, "HTTP 404"),
        ([Upstream(200, content_type="text/html; charset=utf-8", body=b"<html>")], 502, "HTML page"),
        ([Upstream(200, content_type="image/png", body=b"")], 502, "image/png"),
        ([Upstream(200, content_type="application/json", body=None)], 502, "citesync lint` on it locally"),
        ([UpstreamError(timeout=True)], 504, "10 seconds"),
        ([UpstreamError()], 502, "could not be fetched"),
    ],
)
def test_unusable_upstreams_are_problems(hops: list, status: int, detail: str) -> None:
    fetch_one, _ = _hops(*hops)
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=fetch_one)
    assert reply.status == status
    assert detail in _problem(reply)["detail"]


def test_named_lint_reads_supported_non_json_content() -> None:
    assert not wants_body(200, "application/octet-stream")
    assert wants_body(200, "application/octet-stream", named=True)
    assert not wants_body(200, "text/html", named=True)
    reply = _call(
        "POST",
        f"{BASE}/lint?filename=pom.xml",
        headers={"content-type": "application/xml"},
        body=b"<project><name>Lensgrind</name></project>",
    )
    assert reply.status == 200
    assert not json.loads(reply.body)["findings"]


@pytest.mark.parametrize("query", ["", "?url=", f"?url={GOOD}&url={GOOD}", "?url=http://example.org/"])
def test_get_needs_one_https_url(query: str) -> None:
    assert _call("GET", f"{BASE}/lint{query}").status == 400


@pytest.mark.parametrize("query", [f"?url={GOOD}?view=jsonld&format=x", f"?url={GOOD}&x", f"?x=1&url={GOOD}"])
def test_get_refuses_other_parameters_so_an_unencoded_url_is_not_cut_short(query: str) -> None:
    reply = _call("GET", f"{BASE}/lint{query}")
    assert reply.status == 400
    assert "URL-encode" in _problem(reply)["detail"]


@pytest.mark.parametrize(
    ("status", "content_type", "wanted"),
    [
        (200, "application/ld+json; charset=utf-8", True),
        (200, "application/vnd.api+json", True),
        (200, "application/xml", True),
        (200, "application/vnd.citation+xml", True),
        (200, "application/xhtml+xml", False),
        (200, "text/html", False),
        (404, "application/json", False),
        (302, "application/json", False),
    ],
)
def test_only_a_usable_upstream_body_is_read(status: int, content_type: str, wanted: bool) -> None:  # noqa: FBT001
    assert wants_body(status, content_type) is wanted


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
        ({"content-type": "application/json; charset=iso-8859-1"}, RECORD, 415),
        ({"content-type": 'application/json; charset="UTF-16"'}, RECORD, 415),
        ({"content-type": "application/json", "content-length": str(MAX_BYTES + 1)}, RECORD, 413),
        ({"content-type": "application/json"}, None, 413),
    ],
)
def test_post_refusals(headers: dict[str, str], body: bytes | None, status: int) -> None:
    reply = _call("POST", f"{BASE}/lint", headers=headers, body=body)
    assert reply.status == status
    if status == 413:
        assert "citesync lint" in _problem(reply)["detail"]


def test_post_accepts_an_explicit_utf8_charset() -> None:
    headers = {"content-type": "application/json; charset=UTF-8"}
    assert _call("POST", f"{BASE}/lint", headers=headers, body=RECORD).status == 200


def test_an_unexpected_error_is_a_500_without_details() -> None:
    async def broken(_: str) -> Upstream:
        msg = f"secret {GOOD}"
        raise RuntimeError(msg)

    reply = _call("GET", f"{BASE}/lint?url={GOOD}", fetch_one=broken)
    assert reply.status == 500
    assert _problem(reply)["detail"] == "the lint failed"
    assert GOOD not in reply.body
    assert reply.headers["access-control-allow-origin"] == "*"


@pytest.mark.parametrize(
    ("method", "path"),
    [("GET", "/lint?url=x"), ("POST", "/lint"), ("GET", "/rules"), ("GET", "/openapi.json"), ("GET", "/nope")],
)
def test_every_answer_allows_any_origin_and_no_sniffing(method: str, path: str) -> None:
    headers = _call(method, f"{BASE}{path}").headers
    assert headers["access-control-allow-origin"] == "*"
    assert headers["x-content-type-options"] == "nosniff"
    assert "access-control-allow-credentials" not in headers


@pytest.mark.parametrize("path", ["/lint", "/rules", "/", "/openapi.json"])
def test_preflight(path: str) -> None:
    headers = {"access-control-request-method": "GET", "access-control-request-headers": "if-none-match"}
    reply = _call("OPTIONS", f"{BASE}{path}", headers=headers, allowed=False)
    assert (reply.status, reply.body) == (204, "")
    assert reply.headers["access-control-allow-methods"] == "GET, POST, OPTIONS"
    assert set(reply.headers["access-control-allow-headers"].split(", ")) == {"content-type", "if-none-match"}
    assert reply.headers["access-control-max-age"] == "86400"


@pytest.mark.parametrize(
    ("ip", "key"),
    [
        ("203.0.113.7", "203.0.113.7"),
        ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::/64"),
        ("2001:db8:1:2:ffff::1", "2001:db8:1:2::/64"),
        ("unknown", "unknown"),
    ],
)
def test_rate_key_groups_ipv6_by_64(ip: str, key: str) -> None:
    assert rate_key(ip) == key


def test_rate_limited_lint_says_when_to_retry() -> None:
    reply = _call("GET", f"{BASE}/lint?url={GOOD}", allowed=False)
    assert (reply.status, reply.headers["retry-after"]) == (429, "60")
    _problem(reply)


def test_lint_warmup_loads_vocabularies_and_mapping_without_building_static_reports() -> None:
    from lint_api import _static_report  # noqa: PLC0415 - inspect the metadata cache

    from citesync.mapping import load_mapping, vocabulary  # noqa: PLC0415 - inspect warmup caches

    load_mapping.cache_clear()
    vocabulary.cache_clear()
    before = _static_report.cache_info()
    lint_api.warm_lint()
    assert _static_report.cache_info() == before
    assert load_mapping.cache_info().currsize == 1
    cached = vocabulary.cache_info()
    assert vocabulary("4.0") is not None
    assert vocabulary.cache_info().hits == cached.hits + 1


def test_rules_is_the_cli_rules_report() -> None:
    reply = _call("GET", f"{BASE}/rules")
    assert reply.status == 200
    assert reply.headers["cache-control"] == "public, max-age=3600"
    assert {r["rule"] for r in json.loads(reply.body)["rules"]} >= {"unreadable", "name-mismatch"}


@pytest.mark.parametrize("path", ["", "/", "/openapi.json"])
def test_openapi_inlines_the_report_schema(path: str) -> None:
    doc = json.loads(_call("GET", f"{BASE}{path}").body)
    assert doc["openapi"].startswith("3.1")
    assert set(doc["paths"]) == {
        "/lint",
        "/source",
        "/rules",
        "/",
        "/openapi.json",
        "/generate",
        "/validate",
        "/check",
        "/write",
        "/init",
        "/config",
        "/export",
        "/cite",
        "/lookup",
        "/explain",
    }
    schemas = doc["components"]["schemas"]
    assert "findings" in schemas["Output"]["properties"]
    assert schemas["Output"]["properties"]["findings"]["items"] == {"$ref": "#/components/schemas/Output/$defs/finding"}
    lint = doc["paths"]["/lint"]
    assert set(lint["get"]["responses"]) == {"200", "304", "400", "429", "500", "502", "504"}
    assert set(lint["post"]["responses"]) == {"200", "400", "413", "415", "429", "500"}
    assert lint["post"]["requestBody"]["content"]["application/json"]["schema"] == {}
    assert "Retry-After" in lint["get"]["responses"]["429"]["headers"]
    rules = doc["paths"]["/rules"]["get"]["responses"]["200"]["content"]["application/json"]["schema"]
    assert rules == {"$ref": "#/components/schemas/Rules"}


@pytest.mark.parametrize(
    ("method", "path", "status"),
    [
        ("GET", "/nope", 404),
        ("DELETE", "/lint", 405),
        ("POST", "/rules", 405),
        ("PUT", "", 405),
        ("OPTIONS", "/x", 404),
    ],
)
def test_unknown_routes_and_methods(method: str, path: str, status: int) -> None:
    assert _call(method, f"{BASE}{path}").status == status


def test_user_agent_names_the_version_and_repo() -> None:
    assert lint_api.USER_AGENT.startswith("citesync-api/")
    assert lint_api.REPO in lint_api.USER_AGENT


def test_lint_supports_yaml_via_post() -> None:
    cff = b"cff-version: 1.2.0\ntitle: lensgrind\nmessage: Cite this.\nauthors:\n  - family-names: Curie\n"
    post = _call("POST", f"{BASE}/lint?filename=CITATION.cff", headers={"content-type": "application/yaml"}, body=cff)
    assert post.status == 200
    assert json.loads(post.body)["findings"] == []

    bad_name = _call("POST", f"{BASE}/lint?filename=unknown.txt", headers={"content-type": "text/plain"}, body=b"hi")
    assert bad_name.status == 400


@pytest.mark.parametrize(
    ("url_path", "override", "content_type"),
    [
        ("/repo/pyproject.toml?rev=v1", "", "application/toml"),
        ("/repo/pyproject.toml/?rev=v1", "", "application/toml"),
        ("/repo/pyproject%2Etoml?rev=v1", "", "application/octet-stream"),
        ("/repo/download?rev=v1", "&filename=pyproject.toml", "application/octet-stream"),
        ("/repo/CITATION.cff?rev=v1", "&filename=pyproject.toml", "application/toml"),
    ],
)
def test_fetch_selects_the_format_from_the_url_path_or_override(
    url_path: str, override: str, content_type: str
) -> None:
    toml = b'[project]\nname = "lensgrind"\n'
    fetch_one, _ = _hops(Upstream(200, content_type=content_type, body=toml))
    target = quote(f"https://example.org{url_path}", safe="")
    got = _call("GET", f"{BASE}/lint?url={target}{override}", fetch_one=fetch_one)
    assert got.status == 200
    assert json.loads(got.body)["findings"] == []


@pytest.mark.parametrize("filename", ["", "&filename=codemeta.json"])
def test_get_preserves_raw_codemeta_positions_until_named(filename: str) -> None:
    body = b'{\r  "@context": "https://w3id.org/codemeta/3.0",\r  "name": @\r}'
    target = quote("https://example.org/codemeta.json", safe="")
    fetch_one, _ = _hops(Upstream(200, content_type="text/plain", body=body))
    reply = _call("GET", f"{BASE}/lint?url={target}{filename}", fetch_one=fetch_one)
    assert reply.status == 200
    finding = json.loads(reply.body)["findings"][0]
    assert finding["line"] == (3 if filename else 1)
    assert finding["file"] == "https://example.org/codemeta.json"


def test_post_refuses_unknown_query_parameter() -> None:
    reply = _call("POST", f"{BASE}/lint?unexpected=1", headers={"content-type": "application/json"}, body=RECORD)
    assert reply.status == 400


@pytest.mark.parametrize(
    ("method", "headers", "body", "allowed", "status", "response_header"),
    [
        ("GET", {}, None, True, 405, ("allow", "POST, OPTIONS")),
        ("POST", {}, None, False, 429, ("retry-after", "60")),
        ("POST", {"content-type": "application/ld+json"}, b"{}", True, 415, None),
        ("POST", {"content-type": "application/json; charset=utf-16"}, b"{}", True, 415, None),
        ("POST", {"content-type": "application/json"}, None, True, 413, None),
        ("POST", {"content-type": "application/json"}, b"[", True, 400, None),
        ("POST", {"content-type": "application/json"}, b"[]", True, 400, None),
        ("POST", {"content-type": "application/json"}, b'"\xff"', True, 400, None),
    ],
)
def test_operation_refusals(
    method: str,
    headers: dict[str, str],
    body: bytes | None,
    allowed: bool,  # noqa: FBT001 - pytest parameter
    status: int,
    response_header: tuple[str, str] | None,
) -> None:
    reply = _call(method, f"{BASE}/generate", headers=headers, body=body, allowed=allowed)
    assert reply.status == status
    _problem(reply)
    if response_header:
        assert reply.headers[response_header[0]] == response_header[1]


@pytest.mark.parametrize("operation", ["generate", "check", "cite", "validate"])
@pytest.mark.parametrize("size_header", [True, False])
def test_operation_body_cap(operation: str, size_header: bool) -> None:  # noqa: FBT001 - pytest parameter
    url = f"{BASE}/{operation}"
    maximum = lint_api.request_bytes(url)
    assert maximum == {"generate": 2_000_000, "cite": 6_000_000}.get(operation, MAX_BYTES)
    headers = {"content-type": "application/json"}
    if size_header:
        headers["content-length"] = str(maximum + 1)
    reply = _call("POST", url, headers=headers, body=b" " * (1 if size_header else maximum + 1))
    assert reply.status == 413
    assert f"{maximum:,}" in _problem(reply)["detail"]


def test_operation_masks_unexpected_error(monkeypatch: pytest.MonkeyPatch) -> None:
    async def broken(*_: object, **_kwargs: object) -> dict:
        msg = "private file contents"
        raise RuntimeError(msg)

    monkeypatch.setattr(lint_api, "run", broken)
    reply = _call("POST", f"{BASE}/generate", headers={"content-type": "application/json"}, body=b"{}")
    assert reply.status == 500
    assert _problem(reply)["detail"] == "the operation failed"
    assert "private file contents" not in reply.body


@pytest.mark.parametrize(
    ("upstream", "status"),
    [
        ((503, b""), 502),
        ((429, b""), 502),
        (OSError("private network error"), 502),
        (TimeoutError("private timeout detail"), 504),
        ((200, b"a" * 4_000_001), 502),
    ],
)
def test_cite_distinguishes_provider_failures(upstream: tuple[int, bytes] | Exception, status: int) -> None:
    async def fetch(url: str) -> tuple[int, bytes]:
        assert url == "https://api.crossref.org/works/10.12345%2FExample"
        if isinstance(upstream, Exception):
            raise upstream
        return upstream

    reply = _call(
        "POST",
        f"{BASE}/cite",
        headers={"content-type": "application/json"},
        body=b'{"identifier":"10.12345/Example"}',
        cite_fetch=fetch,
    )
    assert reply.status == status
    assert "private" not in _problem(reply)["detail"]


def test_cite_can_capture_and_replay_through_http(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    from citesync.cli import main  # noqa: PLC0415
    from citesync.surface import run  # noqa: PLC0415

    async def fetch(url: str) -> tuple[int, bytes]:
        assert url == "https://api.crossref.org/works/10.12345%2FExample"
        return 200, b'{"message":{"DOI":"10.12345/Example","title":["Lens Calibration"],"type":"journal-article"}}'

    async def no_fetch(url: str) -> tuple[int, bytes]:
        pytest.fail(f"unexpected provider lookup {url}")

    options = {"identifier": "10.12345/Example"}
    headers = {"content-type": "application/json"}
    online = _call(
        "POST", f"{BASE}/cite", headers=headers, body=json.dumps(options | {"capture": True}).encode(), cite_fetch=fetch
    )
    assert online.status == 200
    output = json.loads(online.body)
    assert output["schema_version"] == 1
    assert output["errors"] == []
    capture = output.pop("capture")
    replay = _call(
        "POST",
        f"{BASE}/cite",
        headers=headers,
        body=json.dumps(options | {"replay": capture}).encode(),
        cite_fetch=no_fetch,
    )
    assert replay.status == 200
    assert json.loads(replay.body) == output
    portable = tmp_path / "capture.json"
    portable.write_text(json.dumps(capture), encoding="utf-8")
    assert main(["cite", options["identifier"], "--json", "--replay", str(portable)]) == 0
    assert json.loads(capsys.readouterr().out) == output
    browser = asyncio.run(run("cite", options | {"replay": capture}))
    assert json.loads(json.dumps(browser)) == output
    bad = _call(
        "POST",
        f"{BASE}/cite",
        headers=headers,
        body=json.dumps(options | {"replay": {"manifest": None, "files": {}}}).encode(),
        cite_fetch=no_fetch,
    )
    assert bad.status == 400


def test_snapshot_warms_mapping_and_both_static_reports() -> None:
    from lint_api import _static_report  # noqa: PLC0415

    from citesync.cite import _mapping_hash  # noqa: PLC0415
    from citesync.mapping import _source_pin, load_mapping, source_pin  # noqa: PLC0415

    caches = (load_mapping, _mapping_hash, _source_pin, _static_report)
    for cache in caches:
        cache.cache_clear()
    lint_api.warm()
    assert [cache.cache_info().currsize for cache in caches] == [1, 1, 1, 2]
    pin = source_pin()
    assert pin == source_pin()
    pin.clear()
    assert set(source_pin()) == {"tag", "commit"}
