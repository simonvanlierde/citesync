"""The HTTP API's logic, apart from the Workers runtime: routing, URL checks, redirects and responses.

``entry.py`` passes in the I/O (one upstream fetch, the request body, the rate limiter), so the
tests run this module under CPython with fakes.
"""

import hashlib
import ipaddress
import json
import posixpath
import re
from collections.abc import Awaitable, Callable, Mapping
from dataclasses import dataclass, field, replace
from functools import cache
from http import HTTPStatus
from importlib.resources import files
from pathlib import PurePosixPath
from urllib.parse import parse_qsl, unquote, urljoin, urlsplit

from citesync.check import Finding
from citesync.cli import _version, json_report, rules_report
from citesync.formats import FORMAT_OF
from citesync.lint import lint_text

BASE = "/citesync/api/v1"
# Limit input buffering. Record structure, not just byte size, drives lint CPU time.
MAX_BYTES = 100_000
MAX_SIZE = "100 kB"
TOO_BIG = f"the record is larger than {MAX_SIZE}: run `citesync lint` on it locally"
MAX_REDIRECTS = 3
TIMEOUT_SECONDS = 10
REPO = "https://github.com/simonvanlierde/citesync"
SITE = "simonvanlierde.com"  # the zone the Worker's route is on
WORKER = "citesync-api"  # the Worker's name in wrangler.jsonc, the first label of its workers.dev host
USER_AGENT = f"citesync-api/{_version()} (+{REPO})"
ACCEPT = (
    "application/ld+json, application/json;q=0.9, application/yaml;q=0.8,"
    " application/toml;q=0.8, application/xml;q=0.8, text/plain;q=0.5"
)
POST_NAME = "codemeta.json"
_POST_TYPES = {
    "application/json",
    "application/ld+json",
    "application/yaml",
    "text/yaml",
    "application/x-yaml",
    "application/toml",
    "text/toml",
    "application/xml",
    "text/xml",
    "text/plain",
}
_UPSTREAM_TYPES = _POST_TYPES
_REDIRECTS = {301, 302, 303, 307, 308}
# WHATWG URL parsing, which fetch() uses, reads a host whose last label is a number as IPv4: 2130706433, 0x7f.1.
_NUMERIC_LABEL = re.compile(r"(0x[0-9a-f]*|[0-9]+)", re.IGNORECASE)
_LOCAL_SUFFIXES = (".localhost", ".local", ".internal", ".home.arpa")
# Only hosts that urlsplit and WHATWG parsing read the same: plain ASCII DNS names.
_DNS_NAME = re.compile(r"[a-z0-9-]+(\.[a-z0-9-]+)+")
_CHARSET = re.compile(r';\s*charset\s*=\s*"?([^";\s]*)', re.IGNORECASE)
_PREFLIGHT = {
    "access-control-allow-methods": "GET, POST, OPTIONS",
    "access-control-allow-headers": "content-type, if-none-match",
    "access-control-max-age": "86400",
}
# On every answer: any origin may call the API, without credentials, and read these headers.
_EVERY_REPLY = {
    "access-control-allow-origin": "*",
    "access-control-expose-headers": "etag, retry-after",
    "x-content-type-options": "nosniff",
}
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


def check_url(url: str) -> str | None:  # noqa: C901, PLR0911 - one return per refusal
    """Why ``url`` may not be fetched, or None when it may.

    urlsplit checks the URL, but fetch() parses it the WHATWG way, which reads backslashes as
    slashes and decodes percent-escapes and full-width digits in the host. So the URL must be
    ASCII and the host a plain DNS name, which both parsers read the same.
    """
    if len(url) > 2048 or not url.isascii() or any(c.isspace() or ord(c) < 0x20 or c == "\x7f" for c in url):
        return (
            "the url must be one URL of at most 2048 characters, without spaces, control characters"
            " or non-ASCII characters (percent-encode them in the path)"
        )
    if "\\" in url:
        return "the url must not contain a backslash"
    try:
        parts = urlsplit(url)
        port = parts.port
    except ValueError:
        return "the url is not a valid URL"
    if parts.scheme != "https":
        return "the url must start with https://"
    if "@" in parts.netloc:
        return "the url must not hold a user name or password"
    if "%" in parts.netloc:
        return "the url's host name must not be percent-encoded"
    if port not in {None, 443}:
        return "the url must use the default HTTPS port"
    host = (parts.hostname or "").removesuffix(".")
    if not host:
        return "the url has no host name"
    if _is_ip(host) or _NUMERIC_LABEL.fullmatch(host.rsplit(".", 1)[-1]):
        return "the url must name a host, not an IP address"
    if "." not in host or host == "localhost" or host.endswith(_LOCAL_SUFFIXES):
        return "the url must name a public host"
    if not _DNS_NAME.fullmatch(host):
        return "the url's host name may hold only ASCII letters, digits, hyphens and dots"
    if _is_self(host, parts.path):
        return "the url points at this API"
    return None


def _is_self(host: str, path: str) -> bool:
    """Whether the URL reaches this Worker: its route on :data:`SITE` or its workers.dev host."""
    if host.endswith(".workers.dev") and host.split(".", 1)[0].endswith(WORKER):  # preview hosts too
        return True
    # fetch() resolves dot segments and %2e; the route may match on a decoded path.
    path = posixpath.normpath("/" + unquote(path).lstrip("/")).lower()
    return host == SITE and (path + "/").startswith("/citesync/api/")


def rate_key(ip: str) -> str:
    """The rate limiter's key for a client: its IPv4 address, or its IPv6 /64, which one host often holds whole."""
    try:
        address = ipaddress.ip_address(ip)
    except ValueError:
        return ip
    if address.version == 6:
        return str(ipaddress.ip_network(f"{address}/64", strict=False))
    return ip


def _is_ip(host: str) -> bool:
    try:
        ipaddress.ip_address(host)
    except ValueError:
        return False
    return True


def _media_type(content_type: str) -> str:
    return content_type.split(";", 1)[0].strip().lower()


def _is_metadata_media(media: str) -> bool:
    if media in {"text/html", "application/xhtml+xml"}:
        return False
    return media in _UPSTREAM_TYPES or media.endswith(("+json", "+xml"))


def wants_body(status: int, content_type: str) -> bool:
    """Whether an upstream answer is worth reading: a 2xx of a type :func:`fetch_record` lints."""
    return 200 <= status < 300 and _is_metadata_media(_media_type(content_type))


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
            try:
                url = urljoin(url, got.location)
                reason = check_url(url)
            except ValueError:
                reason = "the url is not a valid URL"
            if reason:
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
        if not _is_metadata_media(media):
            return problem(502, f"the record URL returned {media or 'no content type'}, not a supported metadata type")
        if got.body is None:
            return problem(502, TOO_BIG)
        return got.body
    return problem(502, f"the record URL redirects more than {MAX_REDIRECTS} times")


def lint_reply(body: bytes, name: str, *, filename: str = POST_NAME, if_none_match: str | None = None) -> Reply:
    """The ``citesync lint --format json`` report for ``body``, named ``name`` in the findings."""
    try:
        findings = lint_text(body.decode("utf-8"), name, filename=filename)
    except UnicodeDecodeError as err:  # the message citesync's file reader gives
        findings = [Finding(name, None, "unreadable", f"not UTF-8 at byte {err.start}")]
    report = json_report(sorted(findings, key=Finding.sort_key), 1)  # the order `citesync lint` prints
    return _json_reply(report, "no-store", if_none_match)


def warm_lint() -> None:
    """Load common CodeMeta vocabularies and the typo matcher before the Worker snapshot."""
    lint_reply(b'{"@context":"https://w3id.org/codemeta/3.0","name":"Example"}', POST_NAME)
    lint_reply(b'{"@context":{"@vocab":"https://schema.org/"},"authors":[]}', POST_NAME)


def _json_reply(body: str, cache_control: str, if_none_match: str | None) -> Reply:
    etag = f'"{hashlib.sha256(body.encode()).hexdigest()[:32]}"'
    tags = {tag.strip().removeprefix("W/") for tag in (if_none_match or "").split(",")}
    if etag in tags or "*" in tags:
        # An empty 304 cannot answer a later unconditional request.
        return Reply(304, "", {"cache-control": "no-store", "etag": etag})
    return Reply(200, body, {"content-type": "application/json", "cache-control": cache_control, "etag": etag})


def _response(description: str, schema: str, headers: tuple[str, ...] = ()) -> dict:
    media = "application/problem+json" if schema == "Problem" else "application/json"
    response: dict = {
        "description": description,
        "content": {media: {"schema": {"$ref": f"#/components/schemas/{schema}"}}},
    }
    if headers:
        response["headers"] = {name: {"$ref": f"#/components/headers/{name}"} for name in headers}
    return response


def openapi() -> str:
    """The OpenAPI 3.1 description of this API, with citesync's output schema for the response bodies."""
    text = files("citesync").joinpath("output.schema.json").read_text(encoding="utf-8")
    # Inlined, the schema's own references must name its place in this document.
    output = json.loads(text.replace('"#/$defs/', '"#/components/schemas/Output/$defs/'))
    output.pop("$schema", None)
    output_ref = {"$ref": "#/components/schemas/Output"}
    not_modified = {
        "description": "The `If-None-Match` ETag still matches.",
        "headers": {"ETag": {"$ref": "#/components/headers/ETag"}},
    }
    descriptions = {
        400: "A query parameter is missing, invalid, repeated, or unknown.",
        413: f"The body is larger than {MAX_SIZE}.",
        415: "The body is not a supported UTF-8 metadata media type (JSON, JSON-LD, YAML, TOML, XML or plain text).",
        429: "Over 20 lint requests a minute from one client.",
        500: "The lint failed.",
        502: f"The record URL failed, returned an unsupported media type, or was larger than {MAX_SIZE}.",
        504: f"The record URL took longer than {TIMEOUT_SECONDS} seconds.",
    }

    def errors(*codes: int) -> dict:
        return {
            str(code): _response(descriptions[code], "Problem", ("Retry-After",) if code == 429 else ())
            for code in codes
        }

    def static(summary: str, schema: str) -> dict:
        ok = _response(summary, schema, ("ETag",))
        return {"get": {"summary": summary, "responses": {"200": ok, "304": not_modified}}}

    report = _response("The report `citesync lint --format json` prints.", "Report", ("ETag",))
    openapi_doc = static("This OpenAPI description", "OpenAPI")
    return json.dumps(
        {
            "openapi": "3.1.0",
            "info": {
                "title": "citesync lint API",
                "version": _version(),
                "description": (
                    "Lint any supported citation or package metadata file with `citesync lint --format json`."
                    " A record with error findings still answers 200: the findings are the result. Clients may make"
                    " 20 lint requests a minute. Any origin may call the API (CORS, without credentials). A method"
                    " a path does not list answers 405 with an `Allow` header."
                ),
                "license": {"name": "Apache-2.0", "identifier": "Apache-2.0"},
            },
            "externalDocs": {"url": "https://simonvanlierde.com/citesync/docs/check/"},
            "servers": [{"url": f"https://{SITE}{BASE}"}],
            "paths": {
                "/lint": {
                    "get": {
                        "summary": "Fetch the record at an https URL and lint it",
                        "parameters": [
                            {
                                "name": "url",
                                "in": "query",
                                "required": True,
                                "description": "The metadata file's https URL, URL-encoded.",
                                "schema": {"type": "string", "format": "uri"},
                            },
                            {
                                "name": "filename",
                                "in": "query",
                                "required": False,
                                "description": (
                                    "Optional supported metadata filename (e.g. CITATION.cff, pyproject.toml)"
                                    " when the URL path does not carry it."
                                ),
                                "schema": {"type": "string", "enum": sorted(FORMAT_OF)},
                            },
                        ],
                        "responses": {"200": report, "304": not_modified, **errors(400, 429, 500, 502, 504)},
                    },
                    "post": {
                        "summary": f"Lint the metadata file in the body (at most {MAX_SIZE})",
                        "parameters": [
                            {
                                "name": "filename",
                                "in": "query",
                                "required": False,
                                "description": "Supported metadata filename (defaults to codemeta.json).",
                                "schema": {"type": "string", "enum": sorted(FORMAT_OF)},
                            }
                        ],
                        "requestBody": {"required": True, "content": {t: {"schema": {}} for t in sorted(_POST_TYPES)}},
                        "responses": {"200": report, **errors(400, 413, 415, 429, 500)},
                    },
                },
                "/source": {
                    "get": {
                        "summary": "Fetch UTF-8 metadata for local editing",
                        "parameters": [
                            {
                                "name": "url",
                                "in": "query",
                                "required": True,
                                "description": "The metadata file's https URL, URL-encoded.",
                                "schema": {"type": "string", "format": "uri"},
                            }
                        ],
                        "responses": {
                            "200": _response("The fetched metadata and its filename hint.", "Source"),
                            **errors(400, 429, 500, 502, 504),
                        },
                    }
                },
                "/rules": static("The lint rules, as `citesync rules --format json` prints them", "Rules"),
                "/": openapi_doc,
                "/openapi.json": openapi_doc,
            },
            "components": {
                "schemas": {
                    "Output": output,
                    "Report": {"allOf": [output_ref, {"required": ["summary", "findings"]}]},
                    "Rules": {"allOf": [output_ref, {"required": ["rules"]}]},
                    "Source": {
                        "type": "object",
                        "required": ["text", "filename"],
                        "properties": {
                            "text": {"type": "string"},
                            "filename": {"enum": [None, *sorted(FORMAT_OF)]},
                        },
                    },
                    "OpenAPI": {"type": "object", "required": ["openapi", "paths"]},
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
                },
                "headers": {
                    "ETag": {
                        "description": "The answer's entity tag, for `If-None-Match`.",
                        "schema": {"type": "string"},
                    },
                    "Retry-After": {"description": "Seconds to wait.", "schema": {"type": "integer"}},
                },
            },
        },
        indent=2,
    )


@cache
def _static_report(*, rules: bool) -> str:
    """Build descriptions on a cache miss, never when importing the lint handler."""
    return rules_report() if rules else openapi()


_READ_ONLY = {BASE, f"{BASE}/openapi.json", f"{BASE}/rules"}


async def handle(
    method: str,
    url: str,
    headers: Mapping[str, str],
    *,
    read_body: ReadBody,
    fetch_one: FetchOne,
    allow: Allow,
) -> Reply:
    """Answer one request. ``headers`` has lower-case names."""
    try:
        reply = await _route(method, url, headers, read_body=read_body, fetch_one=fetch_one, allow=allow)
    except Exception:  # noqa: BLE001 - a traceback could hold the record or URL, so none is logged or sent
        reply = problem(500, "the lint failed")
    return replace(reply, headers={**reply.headers, **_EVERY_REPLY})


async def _route(  # noqa: C901, PLR0911, PLR0912 - one return per route and refusal
    method: str,
    url: str,
    headers: Mapping[str, str],
    *,
    read_body: ReadBody,
    fetch_one: FetchOne,
    allow: Allow,
) -> Reply:
    parts = urlsplit(url)
    path = parts.path.removesuffix("/")
    reading = method in {"GET", "HEAD"}
    source = path == f"{BASE}/source"
    if not source and path not in {*_READ_ONLY, f"{BASE}/lint"}:
        return problem(404, f"no such endpoint; see {BASE}/openapi.json")
    if method == "OPTIONS":
        return Reply(204, "", _PREFLIGHT)
    if path in _READ_ONLY:
        if not reading:
            return problem(405, f"use GET for {path}", {"allow": "GET, HEAD, OPTIONS"})
        return _json_reply(_static_report(rules=path.endswith("/rules")), _STATIC, headers.get("if-none-match"))
    if source and not reading:
        return problem(405, "use GET for /source", {"allow": "GET, HEAD, OPTIONS"})
    if not reading and method != "POST":
        return problem(405, "use GET with ?url= or POST the record", {"allow": "GET, HEAD, POST, OPTIONS"})
    if not await allow():
        return problem(429, "too many lint requests; try again in a minute", {"retry-after": "60"})
    query = parse_qsl(parts.query, keep_blank_values=True)
    if method == "POST":
        if any(name != "filename" for name, _ in query) or len(query) > 1:
            return problem(400, "POST /lint accepts only an optional ?filename=<supported-file>")
        filename = query[0][1] if query else POST_NAME
        if filename not in FORMAT_OF:
            return problem(400, f"unsupported filename {filename!r}")
        content_type = headers.get("content-type", "")
        if _media_type(content_type) not in _POST_TYPES:
            return problem(
                415,
                "send the file as JSON, JSON-LD, YAML, TOML, XML or text/plain",
            )
        charset = _CHARSET.search(content_type)
        if charset and charset.group(1).lower() not in {"utf-8", "utf8"}:
            return problem(415, "send the record as UTF-8, with charset=utf-8 or no charset")
        length = headers.get("content-length", "")
        body = None if length.isdigit() and int(length) > MAX_BYTES else await read_body()
        if body is None:
            return problem(413, TOO_BIG)
        return lint_reply(body, filename, filename=filename)
    if source and any(name != "url" for name, _ in query):
        return problem(400, "give only ?url= and URL-encode the record URL")
    if any(name not in {"url", "filename"} for name, _ in query):
        return problem(400, "give only ?url= (and optional &filename=), and URL-encode the record URL")
    urls = [value for name, value in query if name == "url"]
    names = [value for name, value in query if name == "filename"]
    if len(urls) != 1 or len(names) > 1:
        return problem(400, "give one record URL as ?url=https://...")
    filename = names[0] if names else None
    if filename is not None and filename not in FORMAT_OF:
        return problem(400, f"unsupported filename {filename!r}")
    target = urls[0]
    if reason := check_url(target):
        return problem(400, reason)
    record = await fetch_record(target, fetch_one)
    if isinstance(record, Reply):
        return record
    filename = filename or PurePosixPath(urlsplit(target).path).name
    if source:
        try:
            text = record.decode("utf-8")
        except UnicodeDecodeError:
            return problem(502, "the fetched record is not UTF-8")
        body = json.dumps({"text": text, "filename": filename if filename in FORMAT_OF else None})
        return Reply(200, body, {"content-type": "application/json", "cache-control": "no-store"})
    return lint_reply(
        record,
        target,
        filename=filename,
        if_none_match=headers.get("if-none-match"),
    )
