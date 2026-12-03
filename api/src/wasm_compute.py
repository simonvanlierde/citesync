"""Validate private Wasm replies before the Python router uses them."""

import json
from collections.abc import Awaitable, Callable
from typing import Any

from citesync.check import Finding
from citesync.export import DEFAULT_NAMES
from citesync.rules import RULES
from citesync.surface import validation_report, validation_request

RESPONSE_LIMIT = 16_000_000
_INPUT_NAME = "codemeta.json"
_GENERATED_FIELDS = {"files", "templates", "template_notes", "notes", "findings", "review"}
_CITATION_FILES = {"CITATION.cff", _INPUT_NAME, ".zenodo.json"} | {
    name for format_, name in DEFAULT_NAMES.items() if format_ != "datacite"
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

type Backend = Callable[[dict[str, Any]], Awaitable[tuple[int, bytes | None]]]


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


def _text(raw: object) -> bool:
    if not isinstance(raw, str):
        return False
    raw.encode("utf-8")
    return True


def _strings(raw: object) -> bool:
    return isinstance(raw, list) and all(_text(item) for item in raw)


def _files(raw: object, names: set[str]) -> bool:
    return isinstance(raw, dict) and raw.keys() == names and all(_text(text) for text in raw.values())


def _lint_result(raw: object, expected_file: str) -> list[Finding] | None:
    if not isinstance(raw, dict) or raw.keys() != {"file", "findings"} or raw["file"] != expected_file:
        return None
    findings = _findings(raw["findings"], expected_file)
    if findings is not None and any(finding.rule == "unreadable" for finding in findings):
        return None
    return findings


def _batch_result(raw: object, files: dict[str, str]) -> dict[str, list[Finding]] | None:
    if not isinstance(raw, list) or len(raw) != len(files):
        return None
    result = {}
    for name, item in zip(files, raw, strict=True):
        findings = _lint_result(item, name)
        if findings is None:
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


class WasmCompute:
    """Try compatible requests on the private Worker. A decline leaves Python in charge."""

    def __init__(self, backend: Backend, *, observe: Callable[[str], None] | None = None) -> None:
        self._backend = backend
        self._observe = observe

    async def _invoke[T](self, request: dict[str, Any], validate: Callable[[object], T | None]) -> T | None:
        try:
            status, body = await self._backend(request)
            if status == 204 and body is not None and not body:
                if self._observe:
                    self._observe("declined")
                return None
            if status == 200 and body is not None and len(body) <= RESPONSE_LIMIT:
                result = validate(json.loads(body.decode("utf-8"), object_pairs_hook=_unique_pairs))
                if result is not None:
                    if self._observe:
                        self._observe("hit")
                    return result
        except (OSError, ValueError, RecursionError):
            pass
        if self._observe:
            self._observe("invalid")
        return None

    async def lint(self, body: bytes, filename: str) -> list[Finding] | None:
        """Lint an uploaded file. The router still handles remote GETs."""
        try:
            text = body.decode("utf-8")
        except UnicodeDecodeError:
            return None
        return await self._invoke(
            {"operation": "lint", "filename": filename, "text": text},
            lambda raw: _lint_result(raw, filename),
        )

    async def operate(self, operation: str, payload: dict[str, Any]) -> dict[str, Any] | None:
        """Try batch validation or generation without a ZIP."""
        if operation == "validate":
            submitted, fmt = validation_request(payload)
            if fmt in ("json", "jsonl"):
                findings = await self._invoke(
                    {"operation": "validate", "files": list(submitted.items()), "format": fmt},
                    lambda raw: _batch_result(raw, submitted),
                )
                if findings is not None:
                    return validation_report(findings, fmt)
        if operation == "generate" and payload.get("archive", False) is False:
            return await self._invoke({"operation": operation, "payload": payload}, _generation_result)
        return None
