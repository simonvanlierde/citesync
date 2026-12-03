"""The HTTP API's logic, apart from the Workers runtime: routing, URL checks, redirects and responses.

``entry.py`` passes in the I/O (one upstream fetch, the request body, the rate limiter), so the
tests run this module under CPython with fakes.
"""

import hashlib
import ipaddress
import json
import re
from collections.abc import Awaitable, Callable, Mapping
from dataclasses import dataclass, field, replace
from functools import cache
from http import HTTPStatus
from importlib.resources import files
from pathlib import PurePosixPath
from urllib.parse import parse_qsl, unquote, urljoin, urlsplit

from operation_schema import operation_paths, operation_schemas
from wasm_compute import WasmCompute

from citesync.check import Finding
from citesync.cite_http import FetchOne as CiteFetchOne
from citesync.cite_http import ProviderError
from citesync.cli import _version, json_report, rules_report
from citesync.errors import CheckError
from citesync.formats import FORMAT_OF
from citesync.lint import lint_text
from citesync.mapping import load_mapping, source_pin
from citesync.remote_url import SITE, check_url
from citesync.surface import OPERATIONS, run

BASE = "/citesync/api/v1"
# Limit input buffering. Record structure, not just byte size, drives lint CPU time.
MAX_BYTES = 100_000
MAX_SIZE = "100 kB"
REQUEST_BYTES = dict.fromkeys(OPERATIONS, MAX_BYTES) | {"generate": 2_000_000, "cite": 6_000_000}
TOO_BIG = f"the record is larger than {MAX_SIZE}: run `citesync lint` on it locally"
MAX_REDIRECTS = 3
TIMEOUT_SECONDS = 10
REPO = "https://github.com/simonvanlierde/citesync"
USER_AGENT = f"citesync-api/{_version()} (+{REPO})"
ACCEPT = (
    "application/ld+json, application/json;q=0.9, application/yaml;q=0.8,"
    " application/toml;q=0.8, application/xml;q=0.8, text/plain;q=0.5"
)
POST_NAME = "codemeta.json"
_JSON_TYPES = {"application/json", "application/ld+json"}
_METADATA_TYPES = {
    *_JSON_TYPES,
    "text/plain",
    "application/toml",
    "text/toml",
    "text/x-toml",
    "application/yaml",
    "text/yaml",
    "application/x-yaml",
    "text/x-yaml",
    "application/xml",
    "text/xml",
}
_BINARY_TYPE = "application/octet-stream"
_REDIRECTS = {301, 302, 303, 307, 308}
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


def rate_key(ip: str) -> str:
    """The rate limiter's key for a client: its IPv4 address, or its IPv6 /64, which one host often holds whole."""
    try:
        address = ipaddress.ip_address(ip)
    except ValueError:
        return ip
    if address.version == 6:
        return str(ipaddress.ip_network(f"{address}/64", strict=False))
    return ip


def _media_type(content_type: str) -> str:
    return content_type.split(";", 1)[0].strip().lower()


def remote_filename(url: str) -> str | None:
    """The supported filename at the end of a record URL, ignoring its query."""
    try:
        name = unquote(PurePosixPath(urlsplit(url).path).name)
    except ValueError:
        return None  # The router reports the invalid URL.
    return name if name in FORMAT_OF else None


def request_bytes(url: str) -> int:
    """The request body limit for this route, before buffering any of it."""
    return REQUEST_BYTES.get(urlsplit(url).path.removesuffix("/").removeprefix(f"{BASE}/"), MAX_BYTES)


def wants_body(status: int, content_type: str, *, named: bool = False) -> bool:
    """Whether an upstream answer is worth reading: a 2xx of a type :func:`fetch_record` lints."""
    media = _media_type(content_type)
    return (
        200 <= status < 300
        and media not in {"text/html", "application/xhtml+xml"}
        and (media in _METADATA_TYPES or media.endswith(("+json", "+xml")) or (named and media == _BINARY_TYPE))
    )


async def fetch_record(url: str, fetch_one: FetchOne, *, named: bool = False) -> bytes | Reply:  # noqa: C901, PLR0911 - one return per refusal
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
        if not wants_body(got.status, media, named=named):
            return problem(502, f"the record URL returned {media or 'no content type'}, not a supported metadata type")
        if got.body is None:
            return problem(502, TOO_BIG)
        return got.body
    return problem(502, f"the record URL redirects more than {MAX_REDIRECTS} times")


def lint_reply(body: bytes, name: str, *, filename: str | None = None, if_none_match: str | None = None) -> Reply:
    """The ``citesync lint --format json`` report for ``body``, named ``name`` in the findings."""
    try:
        findings = lint_text(
            body.decode("utf-8"), name, filename=filename or POST_NAME, file_input=filename is not None
        )
    except UnicodeDecodeError as err:  # the message citesync's file reader gives
        findings = [Finding(name, None, "unreadable", f"not UTF-8 at byte {err.start}")]
    return _lint_report(findings, if_none_match)


def _lint_report(findings: list[Finding], if_none_match: str | None = None) -> Reply:
    report = json_report(sorted(findings, key=Finding.sort_key), 1)  # the order `citesync lint` prints
    return _json_reply(report, "no-store", if_none_match)


def warm_lint() -> None:
    """Load CodeMeta vocabularies and initialize CFF lint before the Worker snapshot."""
    lint_reply(b'{"@context":"https://w3id.org/codemeta/3.0","name":"Example"}', POST_NAME)
    lint_reply(b'{"@context":{"@vocab":"https://schema.org/"},"authors":[]}', POST_NAME)
    lint_reply(
        b"cff-version: 1.2.0\nmessage: Cite this.\ntitle: Example\nauthors:\n  - family-names: Carberry\n",
        "CITATION.cff",
        filename="CITATION.cff",
    )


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
        400: "The request or supplied metadata could not be used.",
        413: "The body is larger than the operation allows.",
        415: "The body has an unsupported media type or charset.",
        429: "Over 20 operation requests a minute from one client.",
        500: "The operation failed.",
        502: f"The record URL failed, had an unsupported media type, or was larger than {MAX_SIZE}.",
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
                "title": "citesync API",
                "version": _version(),
                "description": (
                    "Generate, validate, synchronize, and cite metadata. An operation with error findings still"
                    " answers 200: the findings are the result. Clients may make 20 operation requests a minute."
                    " Any origin may call the API without credentials. Methods not listed for a path answer"
                    " 405 with an `Allow` header."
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
                                "description": "The record's HTTPS URL, URL-encoded.",
                                "schema": {"type": "string", "format": "uri"},
                            },
                            {
                                "name": "filename",
                                "in": "query",
                                "description": "Override the format inferred from the URL's filename. If there is no"
                                " supported filename in the path, the default is CodeMeta JSON-LD.",
                                "schema": {"type": "string", "enum": sorted(FORMAT_OF)},
                            },
                        ],
                        "responses": {"200": report, "304": not_modified, **errors(400, 429, 500, 502, 504)},
                    },
                    "post": {
                        "summary": f"Lint the record in the body (at most {MAX_SIZE})",
                        "parameters": [
                            {
                                "name": "filename",
                                "in": "query",
                                "description": "Select the format by its filename. The default is codemeta.json.",
                                "schema": {"type": "string", "enum": sorted(FORMAT_OF), "default": POST_NAME},
                            }
                        ],
                        "requestBody": {
                            "required": True,
                            "description": "Raw UTF-8 metadata. Set filename for a format other than CodeMeta,"
                            " or to use application/octet-stream.",
                            "content": {
                                t: {"schema": {} if t in _JSON_TYPES else {"type": "string"}}
                                for t in sorted(_METADATA_TYPES | {_BINARY_TYPE})
                            },
                        },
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
                **operation_paths(OPERATIONS, errors, REQUEST_BYTES),
                "/rules": static("The rules, as `citesync rules --format json` prints them", "Rules"),
                "/": openapi_doc,
                "/openapi.json": openapi_doc,
            },
            "components": {
                "schemas": {
                    **operation_schemas(),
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


def warm() -> None:
    """Load shared readers and static descriptions before the Worker takes its snapshot."""
    from citesync.cite import _mapping_hash  # noqa: PLC0415 - don't prime the in-process router on import

    warm_lint()
    load_mapping()
    source_pin()
    _mapping_hash()
    _static_report(rules=True)
    _static_report(rules=False)


_READ_ONLY = {BASE, f"{BASE}/openapi.json", f"{BASE}/rules"}


async def handle(
    method: str,
    url: str,
    headers: Mapping[str, str],
    *,
    read_body: ReadBody,
    fetch_one: FetchOne,
    allow: Allow,
    cite_fetch: CiteFetchOne | None = None,
    compute: WasmCompute | None = None,
) -> Reply:
    """Answer one request. ``headers`` has lower-case names."""
    try:
        reply = await _route(
            method,
            url,
            headers,
            read_body=read_body,
            fetch_one=fetch_one,
            allow=allow,
            cite_fetch=cite_fetch,
            compute=compute,
        )
    except Exception:  # noqa: BLE001 - a traceback could hold the record or URL, so none is logged or sent
        reply = problem(
            500, "the lint failed" if url.partition("?")[0].rstrip("/").endswith("/lint") else "the operation failed"
        )
    return replace(reply, headers={**reply.headers, **_EVERY_REPLY})


async def _route(  # noqa: C901, PLR0911, PLR0912 - one return per route and refusal
    method: str,
    url: str,
    headers: Mapping[str, str],
    *,
    read_body: ReadBody,
    fetch_one: FetchOne,
    allow: Allow,
    cite_fetch: CiteFetchOne | None = None,
    compute: WasmCompute | None = None,
) -> Reply:
    parts = urlsplit(url)
    path = parts.path.removesuffix("/")
    reading = method in {"GET", "HEAD"}
    source = path == f"{BASE}/source"
    operation = path.removeprefix(f"{BASE}/")
    if not source and path not in {*_READ_ONLY, f"{BASE}/lint"} and operation not in OPERATIONS:
        return problem(404, f"no such endpoint; see {BASE}/openapi.json")
    if method == "OPTIONS":
        return Reply(204, "", _PREFLIGHT)
    if path in _READ_ONLY:
        if not reading:
            return problem(405, f"use GET for {path}", {"allow": "GET, HEAD, OPTIONS"})
        return _json_reply(_static_report(rules=path.endswith("/rules")), _STATIC, headers.get("if-none-match"))
    if source and not reading:
        return problem(405, "use GET for /source", {"allow": "GET, HEAD, OPTIONS"})
    if operation in OPERATIONS:
        if method != "POST":
            return problem(405, f"use POST for {path}", {"allow": "POST, OPTIONS"})
        return await _operation(operation, headers, read_body, allow, cite_fetch, compute)
    if not reading and method != "POST":
        return problem(405, "use GET with ?url= or POST the record", {"allow": "GET, HEAD, POST, OPTIONS"})
    if not await allow():
        return problem(429, "too many lint requests; try again in a minute", {"retry-after": "60"})
    query = parse_qsl(parts.query, keep_blank_values=True)
    if source and any(name != "url" for name, _ in query):
        return problem(400, "give only ?url= and URL-encode the record URL")
    names = [name for key, name in query if key == "filename"]
    if len(names) > 1 or (names and names[0] not in FORMAT_OF):
        return problem(400, "give at most one supported metadata filename as ?filename=")
    filename = names[0] if names else POST_NAME
    if method == "POST":
        if any(name != "filename" for name, _ in query):
            return problem(400, "POST /lint accepts only an optional ?filename=<supported-file>")
        content_type = headers.get("content-type", "")
        media = _media_type(content_type)
        if media not in _METADATA_TYPES and not (names and media == _BINARY_TYPE):
            return problem(415, "send the file as JSON, JSON-LD, YAML, TOML, XML or plain text")
        charset = _CHARSET.search(content_type)
        if charset and charset.group(1).lower() not in {"utf-8", "utf8"}:
            return problem(415, "send the record as UTF-8, with charset=utf-8 or no charset")
        length = headers.get("content-length", "")
        body = None if length.isdigit() and int(length) > MAX_BYTES else await read_body()
        if body is None or len(body) > MAX_BYTES:
            return problem(413, TOO_BIG)
        if compute is not None and (findings := await compute.lint(body, filename)) is not None:
            return _lint_report(findings)
        return lint_reply(body, filename, filename=filename if names else None)
    if any(name not in {"url", "filename"} for name, _ in query):
        return problem(
            400, "give only ?url= and optional filename, and URL-encode the record URL so its own & and = stay in it"
        )
    targets = [target for name, target in query if name == "url"]
    if len(targets) != 1:
        return problem(400, "give one record URL as ?url=https://...")
    target = targets[0]
    if reason := check_url(target):
        return problem(400, reason)
    inferred = None if names else remote_filename(target)
    record = await fetch_record(target, fetch_one, named=bool(names or inferred))
    if isinstance(record, Reply):
        return record
    if source:
        try:
            text = record.decode("utf-8")
        except UnicodeDecodeError:
            return problem(502, "the fetched record is not UTF-8")
        body = json.dumps({"text": text, "filename": inferred})
        return Reply(200, body, {"content-type": "application/json", "cache-control": "no-store"})
    return lint_reply(
        record,
        target,
        filename=filename if names else (inferred if inferred != POST_NAME else None),
        if_none_match=headers.get("if-none-match"),
    )


async def _operation(  # noqa: PLR0911 - one response per failure
    operation: str,
    headers: Mapping[str, str],
    read_body: ReadBody,
    allow: Allow,
    cite_fetch: CiteFetchOne | None,
    compute: WasmCompute | None,
) -> Reply:
    if not await allow():
        return problem(429, "too many requests; try again in a minute", {"retry-after": "60"})
    content_type = headers.get("content-type", "")
    charset = _CHARSET.search(content_type)
    if _media_type(content_type) != "application/json" or (
        charset and charset.group(1).lower() not in {"utf-8", "utf8"}
    ):
        return problem(415, "send a UTF-8 application/json body")
    maximum = REQUEST_BYTES[operation]
    length = headers.get("content-length", "")
    body = None if length.isdigit() and int(length) > maximum else await read_body()
    if body is None or len(body) > maximum:
        return problem(413, f"the request is larger than {maximum:,} bytes")
    try:
        payload = json.loads(body.decode("utf-8"))
    except (UnicodeError, ValueError, RecursionError):
        return problem(400, "send a JSON object")
    if not isinstance(payload, dict):
        return problem(400, "send a JSON object")
    try:
        result = await compute.operate(operation, payload) if compute is not None else None
        if result is None:
            result = await run(operation, payload, fetch_one=cite_fetch)
    except ProviderError as error:
        return problem(504 if error.timeout else 502, str(error))
    except CheckError as error:
        return problem(400, str(error))
    except (UnicodeError, RecursionError):
        return problem(400, "the request contains invalid Unicode or nested data")
    return _json_reply(json.dumps(result), "no-store", None)
