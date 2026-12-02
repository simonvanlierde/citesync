"""The HTTP API's logic, apart from the Workers runtime: routing, URL checks, redirects and responses.

``entry.py`` passes in the I/O (one upstream fetch, the request body, the rate limiter), so the
tests run this module under CPython with fakes.
"""

import hashlib
import ipaddress
import json
import re
from collections.abc import Awaitable, Callable, Mapping
from dataclasses import dataclass, field
from http import HTTPStatus
from importlib.resources import files
from urllib.parse import parse_qs, urljoin, urlsplit

from citesync.check import Finding
from citesync.cli import _version, json_report, rules_report
from citesync.lint import lint_text

BASE = "/citesync/api/v1"
MAX_BYTES = 1_000_000  # the size citesync's own readers refuse above
MAX_REDIRECTS = 3
TIMEOUT_SECONDS = 10
REPO = "https://github.com/simonvanlierde/citesync"
USER_AGENT = f"citesync-api/{_version()} (+{REPO})"
ACCEPT = "application/ld+json, application/json;q=0.9, text/plain;q=0.5"
POST_NAME = "codemeta.json"
_JSON_TYPES = {"application/json", "application/ld+json"}
_UPSTREAM_TYPES = {*_JSON_TYPES, "text/plain"}
_REDIRECTS = {301, 302, 303, 307, 308}
# WHATWG URL parsing, which fetch() uses, reads a host whose last label is a number as IPv4: 2130706433, 0x7f.1.
_NUMERIC_LABEL = re.compile(r"(0x[0-9a-f]*|[0-9]+)", re.IGNORECASE)
_LOCAL_SUFFIXES = (".localhost", ".local", ".internal", ".home.arpa")
_CACHED = "public, max-age=300"  # read by Workers Cache, keyed by path, query and Worker version
_STATIC = "public, max-age=3600"


@dataclass(frozen=True)
class Reply:
    """An HTTP response to send: ``entry.py`` turns it into a Workers ``Response``."""

    status: int
    body: str = ""
    headers: dict[str, str] = field(default_factory=dict)


@dataclass(frozen=True)
class Upstream:
    """One upstream response. ``body`` is None when it passed :data:`MAX_BYTES` and reading stopped."""

    status: int
    location: str | None = None
    content_type: str = ""
    body: bytes | None = b""


class UpstreamError(Exception):
    """The fetch failed: ``timeout`` when it ran past :data:`TIMEOUT_SECONDS`."""

    def __init__(self, *, timeout: bool = False) -> None:
        super().__init__("timed out" if timeout else "failed")
        self.timeout = timeout


FetchOne = Callable[[str], Awaitable[Upstream]]  # one hop, redirects not followed
ReadBody = Callable[[], Awaitable[bytes | None]]  # the request body, None past MAX_BYTES
Allow = Callable[[], Awaitable[bool]]  # False when the client is over its rate limit


def problem(status: int, detail: str, headers: Mapping[str, str] | None = None) -> Reply:
    """An RFC 9457 problem: no lint ran, and ``detail`` says why."""
    phrase = HTTPStatus(status).phrase
    body = json.dumps({"type": "about:blank", "title": phrase, "status": status, "detail": detail})
    return Reply(
        status, body, {"content-type": "application/problem+json", "cache-control": "no-store", **(headers or {})}
    )


def check_url(url: str) -> str | None:  # noqa: PLR0911 - one return per refusal
    """Why ``url`` may not be fetched, or None when it may."""
    if len(url) > 2048 or any(c.isspace() or ord(c) < 0x20 for c in url):
        return "the url must be one URL of at most 2048 characters, without spaces"
    try:
        parts = urlsplit(url)
        port = parts.port
    except ValueError:
        return "the url is not a valid URL"
    if parts.scheme != "https":
        return "the url must start with https://"
    if "@" in parts.netloc:
        return "the url must not hold a user name or password"
    if port not in {None, 443}:
        return "the url must use the default HTTPS port"
    host = (parts.hostname or "").rstrip(".")
    if not host:
        return "the url has no host name"
    if _is_ip(host) or _NUMERIC_LABEL.fullmatch(host.rsplit(".", 1)[-1]):
        return "the url must name a host, not an IP address"
    if "." not in host or host == "localhost" or host.endswith(_LOCAL_SUFFIXES):
        return "the url must name a public host"
    return None


def _is_ip(host: str) -> bool:
    try:
        ipaddress.ip_address(host)
    except ValueError:
        return False
    return True


def _media_type(content_type: str) -> str:
    return content_type.split(";", 1)[0].strip().lower()


async def fetch_record(url: str, fetch_one: FetchOne) -> bytes | Reply:  # noqa: C901, PLR0911 - one return per refusal
    """The record at ``url``, following up to :data:`MAX_REDIRECTS` redirects; a problem when it can't be used."""
    for _ in range(MAX_REDIRECTS + 1):
        try:
            got = await fetch_one(url)
        except UpstreamError as err:
            if err.timeout:
                return problem(504, f"the record URL did not answer within {TIMEOUT_SECONDS} seconds")
            return problem(502, "the record URL could not be fetched")
        if got.status in _REDIRECTS:
            if not got.location:
                return problem(502, f"the record URL answered HTTP {got.status} without a Location")
            url = urljoin(url, got.location)
            if reason := check_url(url):
                return problem(502, f"the record URL redirects to a URL that may not be fetched: {reason}")
            continue
        if not 200 <= got.status < 300:
            return problem(502, f"the record URL answered HTTP {got.status}")
        media = _media_type(got.content_type)
        if media in {"text/html", "application/xhtml+xml"}:
            return problem(
                502,
                "the record URL returned an HTML page, not a JSON-LD record: use the URL of the record's JSON"
                " (on HSSI, the record URL with ?view=jsonld)",
            )
        if media not in _UPSTREAM_TYPES and not media.endswith("+json"):
            return problem(502, f"the record URL returned {media or 'no content type'}, not JSON")
        if got.body is None:
            return problem(502, f"the record is larger than {MAX_BYTES:,} bytes")
        return got.body
    return problem(502, f"the record URL redirects more than {MAX_REDIRECTS} times")


def lint_reply(body: bytes, name: str, *, cacheable: bool, if_none_match: str | None = None) -> Reply:
    """The ``citesync lint --format json`` report for ``body``, named ``name`` in the findings."""
    try:
        findings = lint_text(body.decode("utf-8"), name)
    except UnicodeDecodeError as err:  # the message citesync's file reader gives
        findings = [Finding(name, None, "unreadable", f"not UTF-8 at byte {err.start}")]
    report = json_report(sorted(findings, key=Finding.sort_key), 1)  # the order `citesync lint` prints
    return _json_reply(report, _CACHED if cacheable else "no-store", if_none_match)


def _json_reply(body: str, cache_control: str, if_none_match: str | None) -> Reply:
    etag = f'"{hashlib.sha256(body.encode()).hexdigest()[:32]}"'
    headers = {"content-type": "application/json", "cache-control": cache_control, "etag": etag}
    if if_none_match and etag in {tag.strip().removeprefix("W/") for tag in if_none_match.split(",")}:
        return Reply(304, "", headers)
    return Reply(200, body, headers)


def openapi() -> str:
    """The OpenAPI 3.1 description of this API, with citesync's report schema as the response body."""
    report = json.loads(files("citesync").joinpath("output.schema.json").read_text(encoding="utf-8"))
    report.pop("$schema", None)
    report_response = {
        "description": "The report `citesync --format json` prints.",
        "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Report"}}},
    }
    problem_response = {
        "description": "No lint ran (RFC 9457).",
        "content": {"application/problem+json": {"schema": {"$ref": "#/components/schemas/Problem"}}},
    }
    errors = {str(code): problem_response for code in (400, 413, 415, 429, 502, 504)}
    return json.dumps(
        {
            "openapi": "3.1.0",
            "info": {
                "title": "citesync lint API",
                "version": _version(),
                "description": (
                    "Lint a CodeMeta JSON-LD record with `citesync lint`. A record with error findings still"
                    " answers 200: the findings are the result. Clients may make 20 lint requests a minute."
                ),
                "license": {"name": "Apache-2.0", "identifier": "Apache-2.0"},
            },
            "externalDocs": {"url": "https://simonvanlierde.com/citesync/docs/check/"},
            "servers": [{"url": f"https://simonvanlierde.com{BASE}"}],
            "paths": {
                "/lint": {
                    "get": {
                        "summary": "Fetch the record at an https URL and lint it",
                        "parameters": [{"name": "url", "in": "query", "required": True, "schema": {"type": "string"}}],
                        "responses": {"200": report_response, **errors},
                    },
                    "post": {
                        "summary": "Lint the record in the body (at most 1 MB)",
                        "requestBody": {
                            "required": True,
                            "content": {t: {"schema": {"type": "object"}} for t in sorted(_JSON_TYPES)},
                        },
                        "responses": {"200": report_response, **errors},
                    },
                },
                "/rules": {"get": {"summary": "The lint rules", "responses": {"200": report_response}}},
            },
            "components": {
                "schemas": {
                    "Report": report,
                    "Problem": {
                        "type": "object",
                        "required": ["type", "title", "status", "detail"],
                        "properties": {
                            "type": {"type": "string"},
                            "title": {"type": "string"},
                            "status": {"type": "integer"},
                            "detail": {"type": "string"},
                        },
                    },
                }
            },
        },
        indent=2,
    )


RULES_JSON = rules_report()
OPENAPI_JSON = openapi()


async def handle(  # noqa: C901, PLR0911 - one return per route and refusal
    method: str,
    url: str,
    headers: Mapping[str, str],
    *,
    read_body: ReadBody,
    fetch_one: FetchOne,
    allow: Allow,
) -> Reply:
    """Answer one request. ``headers`` has lower-case names."""
    parts = urlsplit(url)
    path = parts.path.removesuffix("/")
    reading = method in {"GET", "HEAD"}
    if path in {BASE, f"{BASE}/openapi.json"} and reading:
        return _json_reply(OPENAPI_JSON, _STATIC, headers.get("if-none-match"))
    if path == f"{BASE}/rules" and reading:
        return _json_reply(RULES_JSON, _STATIC, headers.get("if-none-match"))
    if path != f"{BASE}/lint":
        if path in {BASE, f"{BASE}/openapi.json", f"{BASE}/rules"}:
            return problem(405, f"use GET for {path}", {"allow": "GET, HEAD"})
        return problem(404, f"no such endpoint; see {BASE}/openapi.json")
    if not reading and method != "POST":
        return problem(405, "use GET with ?url= or POST the record", {"allow": "GET, HEAD, POST"})
    if not await allow():
        return problem(429, "too many lint requests; try again in a minute", {"retry-after": "60"})
    if method == "POST":
        if _media_type(headers.get("content-type", "")) not in _JSON_TYPES:
            return problem(415, "send the record as application/json or application/ld+json")
        length = headers.get("content-length", "")
        body = None if length.isdigit() and int(length) > MAX_BYTES else await read_body()
        if body is None:
            return problem(413, f"the record is larger than {MAX_BYTES:,} bytes")
        return lint_reply(body, POST_NAME, cacheable=False)
    targets = parse_qs(parts.query).get("url", [])
    if len(targets) != 1:
        return problem(400, "give one record URL as ?url=https://...")
    if reason := check_url(targets[0]):
        return problem(400, reason)
    record = await fetch_record(targets[0], fetch_one)
    if isinstance(record, Reply):
        return record
    return lint_reply(record, targets[0], cacheable=True, if_none_match=headers.get("if-none-match"))
