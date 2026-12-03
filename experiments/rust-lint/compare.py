"""Generate Python CLI expectations and compare the native CodeMeta linter."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from collections.abc import Iterator
from pathlib import Path
from typing import TypedDict

from tests.test_lint import CONTEXT, FILES, FINDINGS, RANGES


class _BrowserCase(TypedDict):
    file: str
    input: str
    report: dict
    exit: int


CONTEXT_4 = CONTEXT.replace("/3.0", "/4.0")


def _cases() -> Iterator[tuple[str, str]]:
    for name in (
        "valid",
        "typo",
        "wrong-type",
        "not-json",
        "prefixed",
        "dangling",
        "no-mapping",
        "nan",
        "infinity",
        "minus-infinity",
        "too-deep",
    ):
        content, _ = FILES[name]
        assert isinstance(content, str)
        yield name, content.replace(CONTEXT, CONTEXT_4)
    yield "bom", "\ufeff{}"
    yield "surrogate", r'{"name": "\ud800"}'
    yield "malformed-multiline", '{\n  "name" "é"\n  }'
    yield "malformed-unicode-column", '{"name": "é" "extra"}'
    yield "eof-after-newline", "{\n  "
    yield "trailing-content", "{} {}"
    yield "empty-input", ""
    yield "release-metadata", Path("codemeta.json").read_text(encoding="utf-8").replace(CONTEXT, CONTEXT_4)

    for name, body in {
        "warning-only": {"author": "Ada"},
        "order": {"licence": "MIT", "author": ["Ada", {"@type": "SoftwareSourceCode"}], "ex:note": ""},
        "nested": {"author": [{"affiliation": 5}, {"affiliation": False}, {"givenName"[:-1]: "Ada"}]},
        "inheritance": {"funder": {"@type": "CollegeOrUniversity"}, "keywords": {"@type": "DefinedTerm"}},
        "other-version-term": {"contIntegration": "https://example.org"},
        "no-context": {"name": "x"},
        "inline": {
            "@context": [CONTEXT_4, {"schema": "https://example.org/", "foo": "https://example.org/foo"}],
            "foo": 1,
        },
        "remote": {"@context": [CONTEXT_4, "https://example.org/context"], "author": 1, "other": 1},
        "fallback": {"@context": {"@vocab": "https://schema.org/"}, "licence": "MIT", "author": 1},
        "reset": {"@context": ["https://example.org/context", None, CONTEXT_4], "author": {"@list": [False]}},
    }.items():
        yield name, json.dumps(body if name == "no-context" else {"@context": CONTEXT_4, **body})

    for version in ("3.0", "3.1"):
        context = CONTEXT.replace("3.0", version)
        for name in ("valid", "typo", "wrong-type", "prefixed", "dangling"):
            content, _ = FILES[name]
            assert isinstance(content, str)
            yield f"{version}-{name}", content.replace(CONTEXT, context)
        yield f"{version}-new-term", json.dumps({"@context": context, "archivedAt": "https://example.org/"})
        yield (
            f"{version}-new-type",
            json.dumps(
                {
                    "@context": context,
                    "developmentStatus": {"@type": "DefinedTerm", "termCode": "active"},
                }
            ),
        )

    for index, (version, term, value, _) in enumerate(RANGES.values()):
        yield f"{version}-range-{index}", json.dumps({"@context": CONTEXT.replace("3.0", version), term: value})
    for index, (body, _) in enumerate(FINDINGS.values()):
        yield f"3.0-finding-{index}", json.dumps({"@context": CONTEXT, **body})

    yield "3.0-release-metadata", Path("codemeta.json").read_text(encoding="utf-8")
    legacy = [
        ("url", CONTEXT.replace("3.0", "2.0")),
        ("doi", "https://doi.org/10.5063/schema/codemeta-2.0"),
    ]
    for name, context in legacy:
        yield f"2.0-{name}-unchecked", json.dumps({"@context": context, "licence": True, "author": 1})
        dangling, _ = FILES["dangling"]
        assert isinstance(dangling, str)
        yield (
            f"2.0-{name}-context-and-role",
            json.dumps(
                {
                    **json.loads(dangling),
                    "@context": [context, {"schema": "https://example.org/"}],
                    "licence": True,
                }
            ),
        )


def _run(executable: Path, paths: list[str], cwd: Path, *, format_: str = "jsonl") -> tuple[int, list[dict]]:
    result = subprocess.run(  # noqa: S603 - explicit local executables and fixtures
        [executable, "lint", "--format", format_, *paths],
        cwd=cwd,
        check=False,
        text=True,
        encoding="utf-8",
        capture_output=True,
        timeout=15,
    )
    assert not result.stderr, result.stderr
    reports = (
        [json.loads(result.stdout)] if format_ == "json" else [json.loads(line) for line in result.stdout.splitlines()]
    )
    return result.returncode, reports


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).with_name("citesync").absolute()
    browser: list[_BrowserCase] = []
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for label, content in _cases():
            name = f"{label}.json"
            (root / name).write_text(content, encoding="utf-8")
            code, reports = _run(reference, [name], root)
            actual = _run(native, [name], root)
            assert actual == (code, reports), (name, reports, actual)
            browser.append({"file": name, "input": content, "report": reports[0], "exit": code})
        paths = [case["file"] for case in reversed(browser)]
        assert _run(native, paths, root) == _run(reference, paths, root)
        assert _run(native, paths, root, format_="json") == _run(reference, paths, root, format_="json")
        (root / "latin-1.json").write_bytes(b'{"name": "\xe9"}')
        assert _run(native, ["latin-1.json"], root) == _run(reference, ["latin-1.json"], root)
        assert _run(native, ["missing.json"], root) == _run(reference, ["missing.json"], root)
        for name, content, message in (
            (
                "other.json",
                json.dumps({"@context": [CONTEXT.replace("3.0", "5.0"), CONTEXT_4, {"@vocab": "https://schema.org/"}]}),
                "only CodeMeta 2.0, 3.0, 3.1 and 4.0 are supported",
            ),
            ("package.json", "{}", "only CodeMeta JSON files are supported"),
            ("CITATION.cff", "cff-version: 1.2.0", "only CodeMeta JSON files are supported"),
        ):
            (root / name).write_text(content, encoding="utf-8")
            code, reports = _run(native, [name], root)
            assert code == 1
            assert reports[0]["findings"][0]["message"] == message
            browser.append({"file": name, "input": content, "report": reports[0], "exit": code})

    if len(sys.argv) > 2:
        Path(sys.argv[2]).write_text(json.dumps(browser), encoding="utf-8")
    print(f"{len(browser) - 3} Python parity cases, batch ordering, and 3 scope refusals passed")  # noqa: T201 - test summary


if __name__ == "__main__":
    _main()
