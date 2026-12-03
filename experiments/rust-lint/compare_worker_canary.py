"""Compare the Python Worker router with and without local Wasm compute."""

# ruff: noqa: INP001, S101

import asyncio
import json
import os
import sys
from collections import Counter
from collections.abc import Callable
from dataclasses import dataclass, field, replace
from http.client import HTTPConnection, HTTPException
from typing import Any
from unittest.mock import patch
from urllib.parse import urlencode, urlsplit

import lint_api

from citesync.check import Finding
from citesync.cli import json_report
from citesync.export import DEFAULT_NAMES
from citesync.repository import MAX_INPUT_FILES
from citesync.rules import RULES
from citesync.surface import validate

_INPUT_NAME = "codemeta.json"
_CONTEXT = "https://w3id.org/codemeta/4.0"
_SITE = "https://simonvanlierde.com"
_RECORD_URL = "https://example.org/codemeta.json"
_JSON = {"content-type": "application/json"}
_RESPONSE_LIMIT = 16_000_000
_FALLBACK_ERRORS = (OSError, HTTPException, UnicodeError, ValueError, RecursionError)
_GENERATED_FIELDS = {"files", "templates", "template_notes", "notes", "findings", "review"}
_CITATION_FILES = {"CITATION.cff", _INPUT_NAME, ".zenodo.json"} | {
    name for format_, name in DEFAULT_NAMES.items() if format_ != "datacite"
}
_UNSTABLE_SPDX = "Metadata-Version: 2.6\nName: lenses\nVersion: 1.0\nLicense: GPL-2.0++\n"
_JULIA = 'name = "ClockStudy"\nversion = "1.0.0"\nauthors = ["A. Example"]\n'
_QUARTO = "title: Clock study\nversion: 1.0.0\n"
_PYTHON_METADATA = {
    "_extension.yml": (_QUARTO, "application/yaml"),
    "_extension.yaml": (_QUARTO, "application/yaml"),
    "DESCRIPTION": ("Package: clockstudy\nVersion: 1.0.0\n", "text/plain"),
    "pom.xml": ("<project><modelVersion>4.0.0</modelVersion><name>Clock study</name></project>", "application/xml"),
}
_TEMPLATE_FILES = {
    "pyproject.toml",
    "Cargo.toml",
    "package.json",
    "DESCRIPTION",
    "Project.toml",
    "typst.toml",
    "_extension.yml",
}

type _Backend = Callable[[dict[str, Any]], tuple[int, bytes]]


@dataclass(frozen=True)
class _Case:
    label: str
    body: bytes | None
    status: int = 200
    trace: tuple[str, ...] = ("hit",)
    path: str = "/lint"
    headers: dict[str, str] = field(default_factory=_JSON.copy)
    method: str = "POST"
    allowed: bool = True
    upstream: lint_api.Upstream | None = None
    rule: str | None = None


async def _route(case: _Case) -> lint_api.Reply:
    async def read_body() -> bytes | None:
        return case.body

    async def fetch_one(url: str) -> lint_api.Upstream:
        assert url == _RECORD_URL
        assert case.upstream is not None, case.label
        return case.upstream

    async def allow() -> bool:
        return case.allowed

    return await lint_api.handle(
        case.method,
        _SITE + lint_api.BASE + case.path,
        case.headers,
        read_body=read_body,
        fetch_one=fetch_one,
        allow=allow,
    )


def _finding(raw: object, file: str | None) -> Finding | None:
    if not isinstance(raw, dict):
        return None
    rule = raw.get("rule")
    term = raw.get("term")
    message = raw.get("message")
    line = raw.get("line")
    column = raw.get("column")
    if (
        not isinstance(rule, str)
        or rule not in RULES
        or (term is not None and not isinstance(term, str))
        or not isinstance(message, str)
        or (line is not None and (type(line) is not int or line < 1))
        or (column is not None and (type(column) is not int or column < 1))
    ):
        return None
    # Reject surrogate escapes in backend data before Python builds an HTTP report.
    (term or "").encode("utf-8")
    message.encode("utf-8")
    finding = Finding(file, term, rule, message, line=line, column=column)
    return finding if raw == finding.as_dict() else None


def _findings(raw: object, file: str | None) -> list[Finding] | None:
    if not isinstance(raw, list):
        return None
    findings = []
    for item in raw:
        finding = _finding(item, file)
        if finding is None:
            return None
        findings.append(finding)
    return findings


def _unique_pairs(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    data = dict(pairs)
    if len(data) != len(pairs):
        msg = "compute returned a duplicate JSON key"
        raise ValueError(msg)
    return data


def _strings(raw: object) -> bool:
    return isinstance(raw, list) and all(isinstance(item, str) for item in raw)


def _files(raw: object, names: set[str]) -> bool:
    return isinstance(raw, dict) and raw.keys() == names and all(isinstance(text, str) for text in raw.values())


def _lint_result(raw: object, expected_file: str) -> list[Finding] | None:
    if not isinstance(raw, dict) or raw.keys() != {"file", "findings"} or raw["file"] != expected_file:
        return None
    return _findings(raw["findings"], expected_file)


def _batch_result(raw: object, files: dict[str, str]) -> dict[str, list[Finding]] | None:
    if not isinstance(raw, list) or len(raw) != len(files):
        return None
    result = {}
    for name, item in zip(files, raw, strict=True):
        findings = _lint_result(item, name)
        if findings is None or any(finding.rule == "unreadable" for finding in findings):
            return None
        result[name] = findings
    return result


def _generation_result(raw: object) -> dict[str, Any] | None:
    if (
        not isinstance(raw, dict)
        or raw.keys() != _GENERATED_FIELDS
        or not _files(raw["files"], _CITATION_FILES)
        or not _files(raw["templates"], _TEMPLATE_FILES)
        or not _strings(raw["template_notes"])
        or not _strings(raw["notes"])
        or raw["review"] != []
        or _findings(raw["findings"], None) is None
    ):
        return None
    return raw


class _Compute:
    def __init__(self, backend: _Backend | None) -> None:
        self.backend = backend
        self.trace: list[str] = []
        self.python_lint = lint_api.lint_reply
        self.python_run = lint_api.run

    def _invoke[T](self, request: dict[str, Any], validate: Callable[[object], T | None]) -> T | None:
        if self.backend is None:
            return None
        try:
            status, body = self.backend(request)
            if status == 204 and not body:
                self.trace.append("declined")
                return None
            if status == 200 and len(body) <= _RESPONSE_LIMIT:
                result = validate(json.loads(body.decode("utf-8"), object_pairs_hook=_unique_pairs))
                if result is not None:
                    self.trace.append("hit")
                    return result
        except _FALLBACK_ERRORS:
            pass
        self.trace.append("invalid")
        return None

    def lint(
        self, body: bytes, name: str, *, filename: str | None = None, if_none_match: str | None = None
    ) -> lint_api.Reply:
        # A URL names the remote record in Python's report and keeps its GET/304 path.
        if name != (filename or lint_api.POST_NAME):
            return self.python_lint(body, name, filename=filename, if_none_match=if_none_match)
        try:
            text = body.decode("utf-8")
        except UnicodeDecodeError:
            return self.python_lint(body, name, filename=filename, if_none_match=if_none_match)
        target = filename or lint_api.POST_NAME
        findings = self._invoke(
            {"operation": "lint", "filename": target, "text": text},
            lambda raw: _lint_result(raw, target),
        )
        if findings is None:
            return self.python_lint(body, name, filename=filename, if_none_match=if_none_match)
        report = json_report(sorted(findings, key=Finding.sort_key), 1)
        return lint_api._json_reply(report, "no-store", if_none_match)  # noqa: SLF001 - use the reference wire serializer

    def validate_batch(self, files: dict[str, str], fmt: str) -> dict[str, list[Finding]] | None:
        return self._invoke(
            {"operation": "validate", "files": list(files.items()), "format": fmt},
            lambda raw: _batch_result(raw, files),
        )

    async def run(
        self, operation: str, payload: dict[str, Any], *, fetch_one: lint_api.CiteFetchOne | None = None
    ) -> dict[str, Any]:
        if operation == "validate":
            return validate(payload, lint_batch=self.validate_batch)
        if operation == "generate":
            result = self._invoke(
                {"operation": operation, "payload": payload},
                lambda raw: None if payload.get("archive") else _generation_result(raw),
            )
            if result is not None:
                return result
        return await self.python_run(operation, payload, fetch_one=fetch_one)


def _loopback_port(base_url: str) -> int:
    url = urlsplit(base_url)
    if (
        url.scheme != "http"
        or url.hostname != "127.0.0.1"
        or url.port is None
        or url.netloc != f"127.0.0.1:{url.port}"
        or url.path not in {"", "/"}
        or url.query
        or url.fragment
    ):
        msg = "give a loopback Worker URL as http://127.0.0.1:PORT"
        raise ValueError(msg)
    return url.port


def _http_backend(base_url: str) -> _Backend:
    port = _loopback_port(base_url)

    def compute(request: dict[str, Any]) -> tuple[int, bytes]:
        connection = HTTPConnection("127.0.0.1", port, timeout=5)
        try:
            connection.request("POST", "/compute", body=json.dumps(request).encode(), headers=_JSON)
            reply = connection.getresponse()
            return reply.status, reply.read(_RESPONSE_LIMIT + 1)
        finally:
            connection.close()

    return compute


def _document(**fields: object) -> bytes:
    return json.dumps({"@context": _CONTEXT, "@type": "SoftwareSourceCode", "name": "Clock study"} | fields).encode()


def _generate(*, fields: dict[str, object] | None = None, **payload: object) -> bytes:
    record = {
        "name": "clock-study",
        "version": "2.0.0",
        "description": "Local draft Zürich",
        "license": "MIT",
        "keywords": ["Clock study", "Timing"],
        "author": [{"@type": "Person", "givenName": "Jordan", "familyName": "Example"}],
    }
    text = _document(**(record | (fields or {}))).decode()
    return json.dumps({"text": text} | payload).encode()


def _cases() -> list[_Case]:
    clean = _document()
    cff = b"cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\nauthors:\n  - family-names: Example\n"
    lint_file = "/lint?filename=codemeta.json"
    return [
        _Case("clean CodeMeta", clean),
        _Case("POST lint ignores conditional GET headers", clean, headers=_JSON | {"if-none-match": "*"}),
        _Case(
            "named CodeMeta with an accepted charset",
            clean,
            path=lint_file,
            headers={"content-type": "application/ld+json; charset=UTF-8"},
        ),
        _Case("typo", _document(na_me="Clock study"), rule="unknown-term"),
        _Case("wrong author type", _document(author=1), rule="wrong-type"),
        _Case(
            "unicode typo with named binary body",
            json.dumps(json.loads(_document(**{"ex:résumé": "naïve", "author": 1})), ensure_ascii=False).encode(),
            path=lint_file,
            headers={"content-type": "application/octet-stream"},
            rule="foreign-term",
        ),
        _Case(
            "Role with Python's ORCID prefix matching",
            _document(author={"@type": "Role", "schema:author": "HTTP\u017f://orc\u0130d.org/0000-0002-1825-0097"}),
            rule="role-dangling",
        ),
        _Case(
            "Role with Python's ORCID whitespace",
            _document(contributor=[{"type": "Role", "schema:author": {"id": "\u001c0000-0002-1825-0097"}}]),
            rule="role-dangling",
        ),
        _Case("malformed metadata JSON", b'{"@context":', trace=("declined",)),
        _Case("raw CR diagnostics", b'{\r"oops":\r}', trace=("declined",)),
        _Case("named CR diagnostics", b'{\r"oops":\r}', path=lint_file, trace=("declined",)),
        _Case("npm with a name-only author", b'{"author":"A. Example"}', path="/lint?filename=package.json"),
        _Case(
            "malformed npm author stays on Python",
            b'{"author":[]}',
            path="/lint?filename=package.json",
            trace=("declined",),
            rule="unreadable",
        ),
        _Case(
            "distribution metadata omission",
            b"Metadata-Version: 2.6\nName: clock-study\nVersion: 1.0\nLicense: Ask the author\n",
            path="/lint?filename=METADATA",
            rule="metadata-omitted",
            headers={"content-type": "text/plain"},
        ),
        _Case(
            "malformed distribution contact stays on Python",
            b"Metadata-Version: 2.6\nName: clock-study\nVersion: 1.0\nAuthor-email: Test <a@x:y>\n",
            path="/lint?filename=METADATA",
            trace=("declined",),
            rule="unreadable",
            headers={"content-type": "text/plain"},
        ),
        _Case(
            "ambiguous SPDX syntax stays on Python",
            _UNSTABLE_SPDX.encode(),
            path="/lint?filename=METADATA",
            trace=("declined",),
            headers={"content-type": "text/plain"},
        ),
        _Case("CFF stays on Python", cff, path="/lint?filename=CITATION.cff", trace=("declined",)),
        *(
            _Case(
                f"lint {name} in Wasm",
                _JULIA.encode(),
                path=f"/lint?filename={name}",
                headers={"content-type": "application/toml"},
            )
            for name in ("Project.toml", "JuliaProject.toml")
        ),
        _Case(
            "Julia malformed author stays on Python",
            b"authors = [1]",
            path="/lint?filename=Project.toml",
            headers={"content-type": "application/toml"},
            trace=("declined",),
            rule="unreadable",
        ),
        *(
            _Case(
                f"lint {name} stays on Python",
                value.encode(),
                path=f"/lint?filename={name}",
                headers={"content-type": media},
                trace=("declined",),
            )
            for name, (value, media) in _PYTHON_METADATA.items()
        ),
        _Case("older CodeMeta", _document(**{"@context": "https://w3id.org/codemeta/3.0"})),
        _Case("context array", _document(**{"@context": [_CONTEXT]}), trace=("declined",)),
        _Case("UTF-8 BOM", b"\xef\xbb\xbf" + clean, trace=("declined",)),
        _Case("invalid UTF-8 bytes", b"\xff", trace=()),
        _Case("invalid Unicode escape", _document(name="\ud800"), trace=("declined",)),
        _Case("duplicate filename", clean, 400, (), "/lint?filename=codemeta.json&filename=codemeta.json"),
        _Case("unknown request option", clean, 400, (), "/lint?draft=true"),
        _Case("refused charset", clean, 415, (), headers={"content-type": "application/json; charset=latin-1"}),
        _Case("lint size gate", clean, 413, (), headers=_JSON | {"content-length": str(lint_api.MAX_BYTES + 1)}),
        _Case("lint rate limit", clean, 429, (), allowed=False),
        _Case("lint preflight", clean, 204, (), method="OPTIONS", allowed=False),
        _Case("generate default filename", _generate(), path="/generate"),
        _Case(
            "generate named CodeMeta with canonical ORCID",
            _generate(
                filename=_INPUT_NAME,
                fields={
                    "author": [
                        {
                            "@type": "Person",
                            "givenName": "Jordan",
                            "familyName": "Example",
                            "@id": "https://orcid.org/0000-0002-1825-0097",
                        }
                    ],
                },
            ),
            path="/generate",
        ),
        _Case(
            "unmapped repository template stays on Python",
            _generate(fields={"codeRepository": "https://example.org/clock-study"}),
            trace=("declined",),
            path="/generate",
        ),
        _Case("archive stays on Python", _generate(archive=True), trace=("declined",), path="/generate"),
        _Case("unsupported generation operation", _generate(edit=True), trace=("declined",), path="/generate"),
        _Case("invalid generation option", _generate(archive=1), 400, ("declined",), "/generate"),
        _Case("invalid generation UTF-8", b"\xff", 400, (), "/generate"),
        _Case("malformed generation request JSON", b'{"text":', 400, (), "/generate"),
        _Case("non-object generation request", b"[]", 400, (), "/generate"),
        _Case("generation size gate", b"x", 413, (), "/generate", headers=_JSON | {"content-length": "2000001"}),
        _Case("generation rate limit", _generate(), 429, (), "/generate", allowed=False),
        _Case("generation preflight", b"", 204, (), "/generate", method="OPTIONS", allowed=False),
    ]


def _validate(files: dict[str, object], **options: object) -> bytes:
    return json.dumps({"files": files} | options).encode()


def _validate_cases() -> list[_Case]:
    files = {
        "zürich/nested/codemeta.json": _document(zz_typo="first", aa_typo="second", author=1).decode(),
        "a/codemeta.json": _document(author=1, **{"@context": "https://w3id.org/codemeta/3.0"}).decode(),
    }
    clean = _document().decode()
    maximum = lint_api.REQUEST_BYTES["validate"]
    exact = _validate({"codemeta.json": clean})
    exact += b" " * (maximum - len(exact))
    return [
        _Case("validate default JSON findings order", _validate(files), path="/validate"),
        _Case(
            "validate JSONL submission and finding order",
            _validate(files, format="jsonl"),
            path="/validate",
            headers=_JSON | {"if-none-match": "*"},
        ),
        _Case(
            "validate mixed CFF batch",
            _validate(files | {"CITATION.cff": "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\n"}),
            trace=("declined",),
            path="/validate",
        ),
        _Case("validate SARIF", _validate(files, format="sarif"), trace=(), path="/validate"),
        _Case(
            "validate mixed JSON metadata",
            _validate(
                files
                | {
                    "package.json": '{"name":"clock-study"}',
                    "data/ro-crate-metadata.json": '{"@graph":[{"@id":"./"}]}',
                    "croissant.json": '{"@type":"sc:Dataset"}',
                    "composer.json": '{"name":"example/clock-study"}',
                    ".zenodo.json": '{"title":"Clock study"}',
                    "PKG-INFO": "Metadata-Version: 2.6\nName: clock-study\nVersion: 1.0\n",
                    "JuliaProject.toml": _JULIA,
                },
                format="jsonl",
            ),
            path="/validate",
        ),
        *(
            _Case(
                f"validate mixed {name} batch stays on Python",
                _validate(files | {name: value}, format="jsonl"),
                path="/validate",
                trace=("declined",),
            )
            for name, (value, _) in _PYTHON_METADATA.items()
        ),
        _Case(
            "validate unreadable npm file declines the whole batch",
            _validate(files | {"package.json": '{"author": []}'}, format="jsonl"),
            trace=("declined",),
            path="/validate",
        ),
        *(
            _Case(
                f"validate ambiguous SPDX syntax declines the {format_} batch",
                _validate(files | {"METADATA": _UNSTABLE_SPDX}, format=format_),
                trace=("declined",),
                path="/validate",
            )
            for format_ in ("json", "jsonl")
        ),
        _Case(
            "validate detached dataset declines the whole batch",
            _validate(files | {"ro-crate-metadata.json": '{"@graph":[]}'}, format="jsonl"),
            trace=("declined",),
            path="/validate",
        ),
        _Case(
            "validate mixed unsupported batch",
            _validate(files | {"pom.xml": "<project/>"}, format="jsonl"),
            trace=("declined",),
            path="/validate",
        ),
        _Case(
            "validate DESCRIPTION stays on Python",
            _validate(files | {"DESCRIPTION": "Package: lensgauge\nDate: yesterday\n"}, format="json"),
            trace=("declined",),
            path="/validate",
        ),
        _Case(
            "validate malformed record",
            _validate(files | {"broken/codemeta.json": '{\r"oops":\r}'}, format="jsonl"),
            trace=("declined",),
            path="/validate",
        ),
        _Case(
            "validate divergent context diagnostic",
            _validate({"codemeta.json": _document(**{"@context": [_CONTEXT, {"schema": 1e-7}]}).decode()}),
            trace=("declined",),
            path="/validate",
        ),
        _Case(
            "validate compound context with Unicode version",
            _validate(
                {
                    "codemeta.json": _document(
                        author=1, **{"@context": [_CONTEXT, "https://w3id.org/codemeta/\u0664.\u0660"]}
                    ).decode()
                }
            ),
            trace=("declined",),
            path="/validate",
        ),
        _Case(
            "validate JSON-LD graph",
            _validate({"codemeta.json": _document(**{"@graph": [{"name": "Clock study"}]}).decode()}),
            trace=("declined",),
            path="/validate",
        ),
        _Case("validate unknown filename", _validate(files | {"1": clean}), trace=("declined",), path="/validate"),
        _Case(
            "validate lone surrogate path",
            _validate({"\ud800/codemeta.json": clean}),
            trace=("declined",),
            path="/validate",
        ),
        _Case("validate malformed request", b'{"files":', 400, (), "/validate"),
        _Case("validate invalid UTF-8 request", b"\xff", 400, (), "/validate"),
        _Case("validate empty files", _validate({}), 400, (), "/validate"),
        _Case("validate nontext file", _validate({"codemeta.json": False}), 400, (), "/validate"),
        _Case("validate NUL filename", _validate({"bad\0/codemeta.json": clean}), 400, (), "/validate"),
        _Case("validate invalid format", _validate(files, format=[]), 400, (), "/validate"),
        _Case(
            "validate file count limit",
            _validate({f"{i}/codemeta.json": clean for i in range(MAX_INPUT_FILES)}),
            path="/validate",
        ),
        _Case(
            "validate one too many files",
            _validate({f"{i}/codemeta.json": clean for i in range(MAX_INPUT_FILES + 1)}),
            400,
            (),
            "/validate",
        ),
        _Case("validate byte limit", exact, path="/validate"),
        _Case("validate body over byte limit", exact + b" ", 413, (), "/validate"),
        _Case(
            "validate declared body size gate",
            exact,
            413,
            (),
            "/validate",
            headers=_JSON | {"content-length": str(maximum + 1)},
        ),
        _Case(
            "validate refuses charset",
            _validate(files),
            415,
            (),
            "/validate",
            headers={"content-type": "application/json; charset=latin-1"},
        ),
        _Case("validate rate limit", _validate(files), 429, (), "/validate", allowed=False),
        _Case("validate preflight", b"", 204, (), "/validate", method="OPTIONS", allowed=False),
    ]


async def _assert_parity(
    case: _Case, baseline: lint_api.Reply, backend: _Backend | None, trace: tuple[str, ...], mode: str
) -> None:
    candidate = _Compute(backend)
    with patch.multiple(lint_api, lint_reply=candidate.lint, run=candidate.run):
        actual = await _route(case)
    assert tuple(candidate.trace) == trace, (case.label, mode, candidate.trace, trace)
    assert actual.status == baseline.status, (case.label, mode, "status", actual.status, baseline.status)
    assert actual.headers == baseline.headers, (case.label, mode, "headers", actual.headers, baseline.headers)
    assert actual.body == baseline.body, (case.label, mode, "body differs")


def _decline(_: dict[str, Any]) -> tuple[int, bytes]:
    return 204, b""


async def _compare(case: _Case, backend: _Backend) -> tuple[lint_api.Reply, str]:
    baseline = await _route(case)
    assert baseline.status == case.status, (case.label, baseline.status, case.status)
    if case.rule:
        assert case.rule in {item["rule"] for item in json.loads(baseline.body)["findings"]}, (case.label, case.rule)
    await _assert_parity(case, baseline, backend, case.trace, "compute enabled")
    await _assert_parity(case, baseline, None, (), "compute disabled")
    if case.trace == ("hit",):
        await _assert_parity(case, baseline, _decline, ("declined",), "forced decline")
    return baseline, case.trace[0] if case.trace else "not called"


async def _run(backend: _Backend) -> None:
    counts: Counter[str] = Counter()
    reference = os.environ.get("CITESYNC_CANARY_PYTHON_URL")
    reference_port = _loopback_port(reference) if reference else None
    checked = 0
    # Keep one run within the real Worker's per-client rate limit.
    live_cases = {
        "clean CodeMeta",
        "named CodeMeta with an accepted charset",
        "unicode typo with named binary body",
        "lint DESCRIPTION stays on Python",
        "lint pom.xml stays on Python",
        "npm with a name-only author",
        "malformed npm author stays on Python",
        "distribution metadata omission",
        "lint JuliaProject.toml in Wasm",
        "lint _extension.yaml stays on Python",
        "CFF stays on Python",
        "generate default filename",
        "generate named CodeMeta with canonical ORCID",
        "validate default JSON findings order",
        "validate JSONL submission and finding order",
        "validate SARIF",
        "validate mixed JSON metadata",
        "validate ambiguous SPDX syntax declines the json batch",
        "validate ambiguous SPDX syntax declines the jsonl batch",
        "validate malformed record",
    }
    for case in _cases() + _validate_cases():
        baseline, event = await _compare(case, backend)
        counts[event] += 1
        if reference_port is not None and case.label in live_cases:
            _check_reference(reference_port, case, baseline)
            checked += 1
    if reference_port is not None:
        assert checked == len(live_cases)
    upstream = lint_api.Upstream(200, content_type="application/json", body=_document(na_me="Clock study"))
    fetch = _Case(
        "conditional GET baseline",
        None,
        trace=(),
        upstream=upstream,
        method="GET",
        path="/lint?" + urlencode({"url": _RECORD_URL}),
    )
    reply, event = await _compare(fetch, backend)
    counts[event] += 1
    conditional = replace(
        fetch,
        label="conditional GET 304",
        status=304,
        headers={
            "if-none-match": f"W/{reply.headers['etag']}",
        },
    )
    _, event = await _compare(conditional, backend)
    counts[event] += 1

    def unreachable(_: dict[str, Any]) -> tuple[int, bytes]:
        raise TimeoutError

    batch = _validate({"z/codemeta.json": _document(na_me="Clock study").decode(), "a/codemeta.json": "{}"})
    faults: list[tuple[str, _Backend]] = [
        ("compute timeout", unreachable),
        ("compute HTTP failure", lambda _: (500, b"")),
        ("compute invalid UTF-8", lambda _: (200, b"\xff")),
        ("compute invalid JSON", lambda _: (200, b'{"files":')),
        ("compute wrong result shape", lambda _: (200, b"{}")),
        ("compute duplicate JSON key", lambda _: (200, b'{"file":"fake","file":"codemeta.json","findings":[]}')),
        ("compute invalid finding", lambda _: (200, b'{"file":"codemeta.json","findings":[{"line":true}]}')),
    ]
    for label, fault in faults:
        for path, body in (("/lint", _document(na_me="Clock study")), ("/generate", _generate()), ("/validate", batch)):
            _, event = await _compare(_Case(label + path, body, trace=("invalid",), path=path), fault)
            counts[event] += 1

    first = {"file": "z/codemeta.json", "findings": []}
    second = {"file": "a/codemeta.json", "findings": []}
    for label, broken in (
        ("omitted group", [first]),
        ("repeated group", [first, first]),
        ("reordered groups", [second, first]),
        ("invalid second finding", [first, second | {"findings": [{"line": True}]}]),
        (
            "unreadable batch member",
            [first, second | {"findings": [Finding("a/codemeta.json", None, "unreadable", "bad").as_dict()]}],
        ),
        (
            "finding names a different file",
            [first, second | {"findings": [Finding("z/codemeta.json", None, "unreadable", "bad").as_dict()]}],
        ),
        (
            "finding contains a lone surrogate",
            [first, second | {"findings": [Finding("a/codemeta.json", None, "unreadable", "\ud800").as_dict()]}],
        ),
    ):
        result = json.dumps(broken).encode()

        def respond(_: dict[str, Any], response: bytes = result) -> tuple[int, bytes]:
            return 200, response

        _, event = await _compare(_Case(label, batch, trace=("invalid",), path="/validate"), respond)
        counts[event] += 1

    print(f"Worker canary: {sum(counts.values())} identical HTTP responses, {dict(counts)}")  # noqa: T201
    print(  # noqa: T201
        f"Rollback: {sum(counts.values())} identical responses with compute disabled; "
        f"{counts['hit']} identical responses when formerly supported requests decline"
    )

    if checked:
        print(f"Python Worker entrypoint: {checked} direct responses match the reference router")  # noqa: T201


def _check_reference(port: int, case: _Case, baseline: lint_api.Reply) -> None:
    connection = HTTPConnection("127.0.0.1", port, timeout=15)
    try:
        connection.request(case.method, lint_api.BASE + case.path, body=case.body, headers=case.headers)
        reply = connection.getresponse()
        assert reply.status == baseline.status, (case.label, "live status", reply.status)
        assert reply.read(_RESPONSE_LIMIT + 1) == baseline.body.encode(), (case.label, "live body")
        assert {name: reply.getheader(name) for name in baseline.headers} == baseline.headers, (
            case.label,
            "live headers",
        )
    finally:
        connection.close()


if __name__ == "__main__":
    asyncio.run(_run(_http_backend(sys.argv[1])))
