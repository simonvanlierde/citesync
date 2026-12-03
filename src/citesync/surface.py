"""Operations on explicit inputs for clients without a repository checkout."""

import json
from collections.abc import Awaitable, Callable
from functools import cache
from importlib.resources import files
from typing import Any

from citesync.check import Finding
from citesync.cli import _rule_json, _sarif, output_data, report_data, rules_data
from citesync.errors import CheckError
from citesync.lint import lint_text
from citesync.mapping import source_pin
from citesync.repository import MAX_INPUT_FILES
from citesync.rules import RULES

REPOSITORY_OPERATIONS = {"check", "config", "export", "init", "write"}
OPERATIONS = REPOSITORY_OPERATIONS | {"cite", "explain", "generate", "lookup", "validate"}
LOOKUP_FORMATS = {
    "cff-1.2.0": "CITATION.cff",
    "codemeta": "codemeta.json",
    "zenodo": ".zenodo.json",
    "pep621": "pyproject.toml",
    "cargo": "Cargo.toml",
    "npm": "package.json",
}


async def run(
    operation: str,
    payload: dict[str, Any],
    *,
    fetch_one: Callable[[str], Awaitable[tuple[int, bytes]]] | None = None,
) -> dict[str, Any]:
    """Run an operation. Citation replay and all file operations work without a fetcher."""
    if operation == "cite":
        from citesync.cite import cite_request  # noqa: PLC0415

        return await cite_request(payload, fetch_one=fetch_one)
    return run_local(operation, payload)


def run_local(operation: str, payload: dict[str, Any]) -> dict[str, Any]:
    """Run an operation that needs only the supplied files or values."""
    if operation == "generate":
        from citesync.playground import generate  # noqa: PLC0415

        return generate(payload)
    if operation in REPOSITORY_OPERATIONS:
        from citesync.repository import run as repository  # noqa: PLC0415

        return repository(operation, payload)
    if operation == "validate":
        return validate(payload)
    if operation == "lookup":
        return lookup(payload.get("query", ""))
    if operation == "rules":
        return rules_data()
    if operation == "explain":
        return explain_rule(payload.get("rule"))
    msg = "unknown operation"
    raise CheckError(msg)


def explain_rule(name: object) -> dict[str, Any]:
    """One rule, in the same form as `citesync explain --json`."""
    if not isinstance(name, str) or name not in RULES:
        msg = "unknown rule; see the rule list"
        raise CheckError(msg)
    rule = RULES[name]
    return output_data(rule=_rule_json(name) | {"details": rule.details, "help": rule.help})


def validate(payload: dict[str, Any]) -> dict[str, Any]:
    """Lint explicit documents and render a batch report."""
    submitted, fmt = validation_request(payload)
    return validation_report({path: lint_text(text, path) for path, text in submitted.items()}, fmt)


def validation_request(payload: dict[str, Any]) -> tuple[dict[str, str], str]:
    """Validate the inputs before either lint backend reads them."""
    submitted = payload.get("files")
    if (
        not isinstance(submitted, dict)
        or not submitted
        or any(
            not isinstance(path, str) or not path or "\0" in path or not isinstance(text, str)
            for path, text in submitted.items()
        )
    ):
        msg = "give files as an object of filenames and UTF-8 text"
        raise CheckError(msg)
    if len(submitted) > MAX_INPUT_FILES:
        msg = f"give at most {MAX_INPUT_FILES} files"
        raise CheckError(msg)
    fmt = payload.get("format", "json")
    if fmt not in ("json", "jsonl", "sarif"):
        msg = "format must be json, jsonl or sarif"
        raise CheckError(msg)
    return submitted, fmt


def validation_report(per_file: dict[str, list[Finding]], fmt: str) -> dict[str, Any]:
    """Render the same batch report for Python and Wasm findings."""
    findings = sorted((finding for found in per_file.values() for finding in found), key=Finding.sort_key)
    if fmt == "sarif":
        return _sarif(findings, "")
    if fmt == "jsonl":
        return {
            "jsonl": "".join(
                json.dumps({"file": path, "findings": [finding.as_dict() for finding in found]}) + "\n"
                for path, found in per_file.items()
            )
        }
    return report_data(findings, len(per_file))


@cache
def _lookup_mapping() -> dict[tuple[str, str], str | None]:
    data = json.loads(files("citesync").joinpath("mapping-local.json").read_text(encoding="utf-8"))
    paths: dict[tuple[str, str], str | None] = {}
    for row in data["rows"]:
        if row["format"] in LOOKUP_FORMATS:
            paths.setdefault((row["format"], row["term"]), row["path"])
    return paths


def lookup(query: object) -> dict[str, Any]:
    """Find terms by name or path, preserving the pinned mapping's row order."""
    if not isinstance(query, str):
        msg = "query must be text"
        raise CheckError(msg)
    needle = query.strip().lower()
    paths = _lookup_mapping()
    terms = dict.fromkeys(term for (_, term), path in paths.items() if needle in f"{term} {path or ''}".lower())
    return {
        "mapping": source_pin(),
        "fields": {term: {name: paths.get((fmt, term)) for fmt, name in LOOKUP_FORMATS.items()} for term in terms},
    }
