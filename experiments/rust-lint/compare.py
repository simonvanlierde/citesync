"""Generate Python CLI expectations and compare the native CodeMeta linter."""

# ruff: noqa: INP001, S101

import json
import os
import subprocess
import sys
import tempfile
from collections.abc import Iterator
from pathlib import Path
from typing import TypedDict

from tests.test_core_metadata import METADATA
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
        "role-orcid-prefix": {
            "author": {"@type": "Role", "schema:author": "HTTP\u017f://orc\u0130d.org/0000-0002-1825-0097"},
        },
        "role-orcid-whitespace": {
            "contributor": [{"type": "Role", "schema:author": {"id": "\u001c0000-0002-1825-0097"}}],
        },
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


def _lint_surface(native: Path, reference: Path, root: Path) -> None:
    corpus = root / "corpus"
    clean = json.dumps({"@context": CONTEXT_4, "name": "Fixture"})
    warning = json.dumps({"@context": CONTEXT_4, "author": "Ada"})
    bad_type = json.dumps({"@context": CONTEXT_4, "author": 1})
    for path, content in (
        ("a/codemeta.json", warning),
        ("a/dataset.codemeta.json", clean),
        ("b/codemeta.json", bad_type),
        ("codemeta.json", clean),
        (".hidden/codemeta.json", "{"),
        ("node_modules/codemeta.json", "{"),
        ("venv/pyvenv.cfg", ""),
        ("venv/codemeta.json", "{"),
        ("other.json", "{"),
        ("z\u202e.json", bad_type),
    ):
        file = corpus / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(content, encoding="utf-8")
    (corpus / "empty").mkdir()
    (corpus / "paths.txt").write_text("a\nb/codemeta.json\n", encoding="utf-8")
    cases = [
        [],
        ["--format", "text", "z\u202e.json", "a/codemeta.json"],
        ["--quiet", "."],
        ["--quiet", "a/codemeta.json"],
        ["--color=always", "."],
        ["--format=jsonl", "b", "a", "a/codemeta.json", "codemeta.json"],
        ["--format=json", "--files-from", "paths.txt", "a/dataset.codemeta.json"],
        ["--format=json", "empty"],
        ["--format=jsonl", "--quiet", "empty"],
    ]
    if sys.platform != "win32":
        link = corpus / ".links" / "codemeta.json"
        link.parent.mkdir()
        link.symlink_to(corpus / "other.json")
        # A symlink can be described but not opened unless named as an operand.
        cases += [["--format=jsonl", ".links"], ["--format=jsonl", ".links", ".links/codemeta.json"]]
        cases += [["--format=sarif", ".links"], ["--format=github", ".links"]]
    (corpus / ".git").mkdir()
    (corpus / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (corpus / "a" / "odd % name.json").write_text("{", encoding="utf-8")
    (root / "out # name.json").write_text("{", encoding="utf-8")
    cases += [
        ["--format=github", "b", "a", "empty"],
        ["--format=sarif", "--quiet", "a", "b", str(root / "out # name.json")],
        ["--format=github", "z\u202e.json", "a/odd % name.json", str(root / "out # name.json")],
        ["--format=sarif", "a/odd % name.json", "empty"],
    ]
    runs = [(corpus, args) for args in cases]
    runs += [
        (corpus / "a", ["--format=sarif", "../b/codemeta.json", "odd % name.json"]),
        (corpus / "a", ["--format=github", "../b/codemeta.json", "odd % name.json"]),
    ]
    if sys.platform != "win32":
        opaque = os.fsdecode(b"opaque-\xff.json")
        (corpus / "a" / opaque).write_text("{", encoding="utf-8")
        runs += [(corpus / "a", [f"--format={fmt}", opaque]) for fmt in ("sarif", "github")]
    for cwd, args in runs:
        expected, actual = [
            subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
                [executable, "lint", *args], cwd=cwd, capture_output=True, check=False, timeout=15
            )
            for executable in (reference, native)
        ]
        if {"--format=json", "--format=sarif"}.intersection(args):
            assert json.loads(actual.stdout) == json.loads(expected.stdout)
        elif "--format=jsonl" in args:
            assert [json.loads(line) for line in actual.stdout.splitlines()] == [
                json.loads(line) for line in expected.stdout.splitlines()
            ]
        else:
            assert actual.stdout == expected.stdout, (args, actual, expected)
        assert (actual.returncode, actual.stderr) == (expected.returncode, expected.stderr), (args, actual, expected)


def _artifact_lint(native: Path, reference: Path, root: Path) -> int:
    metadata_cases = {
        "release": METADATA,
        "crlf": METADATA.replace("\n", "\r\n"),
        "cr": METADATA.replace("\n", "\r"),
        "missing-name": METADATA.replace("Name: lensgrind\n", ""),
        "duplicate-name": METADATA.replace("Name: lensgrind", "Name: lensgrind\nName: other"),
        "unsupported-version": METADATA.replace("Metadata-Version: 2.6", "Metadata-Version: 3.0"),
        "malformed-header": "missing colon\n" + METADATA,
        "leading-continuation": " orphan\n" + METADATA,
        "bom": "\ufeff" + METADATA,
        "invalid-name": METADATA.replace("Name: lensgrind", "Name: bad name"),
        "invalid-version": METADATA.replace("Version: 1.4.0", "Version: welcome"),
        "unknown-licence": METADATA.replace("Apache-2.0", "MadeUp"),
        "legacy-licence": METADATA.replace("License-Expression: Apache-2.0", "License: Custom lab terms"),
        "private-licence": METADATA.replace("Apache-2.0", "licenseref-Example-Lab"),
    }
    artifact_dir = root / "artifacts"
    for label, content in metadata_cases.items():
        path = artifact_dir / label / ("METADATA" if label != "crlf" else "PKG-INFO")
        path.parent.mkdir(parents=True)
        path.write_bytes(content.encode())
    for output in ("jsonl", "json"):
        actual = _run(native, ["artifacts"], root, format_=output)
        expected = _run(reference, ["artifacts"], root, format_=output)
        assert actual[0] == expected[0]
        for item, wanted in zip(actual[1], expected[1], strict=True):
            assert item == wanted, (item, wanted)
    return len(metadata_cases)


def _known_json_lint(native: Path, reference: Path, root: Path) -> int:
    fixtures = {
        "package.json": {
            "empty": "{}",
            "author-string": '{"author":"Josiah Carberry <person@example.org>","repository":"example/lensgrind"}',
            "author-object": '{"author":{"name":"Josiah Carberry"},"contributors":["Ada","Grace"]}',
            "author-list": '{"author":[]}',
            "nested-contributor-list": '{"contributors":[["Josiah Carberry"]]}',
            "non-object": '["not a mapping"]',
            "invalid-json": '{\r\n"author" "Carberry, Josiah"\r\n}',
            "bom": "\ufeff{}",
        },
        ".zenodo.json": {
            "creators": '{"title":"Lensgrind","creators":[{"name":"Carberry, Josiah"}]}',
            "nested": '{"creators":[null,[]],"related_identifiers":[null,"url"],"keywords":50}',
            "invalid-json": '{"version": NaN}',
            "surrogate": r'{"title": "\ud800"}',
        },
        "croissant.json": {
            "dataset": '{"@type":"sc:Dataset", "creator":{"name":"Optics Lab"}}',
            "unusable-values": '{"creator":[null,[]],"keywords":false}',
            "invalid-root": "[]",
        },
        "ro-crate-metadata.json": {
            "dataset": '{"@graph":[{"@id":"./","author":{"@id":"#a"}},{"@id":"#a","name":"Optics Lab"}]}',
            "root-without-name": '{"@graph":[{"@id":"./"}]}',
            "no-root": '{"@graph":[null,{},{"@id":["./"]}]}',
            "missing-graph": "{}",
            "invalid-graph": '{"@graph": 1}',
        },
        "composer.json": {
            "manifest": '{"name":"example/lensgrind","authors":[{"name":"Josiah Carberry"}]}',
            "unexpected-author-shape": '{"authors":{"name":"Lensgrind"}}',
            "invalid-root": "null",
            "trailing-content": "{} {}",
        },
    }
    inputs = []
    for filename, cases in fixtures.items():
        for label, content in cases.items():
            path = root / "json-lint" / label / filename
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content.encode())
            inputs.append(path.relative_to(root).as_posix())
    actual = _run(native, inputs, root)
    expected = _run(reference, inputs, root)
    assert actual[0] == expected[0]
    for item, wanted in zip(actual[1], expected[1], strict=True):
        assert item == wanted, (item, wanted)
    assert _run(native, ["json-lint"], root, format_="json") == _run(reference, ["json-lint"], root, format_="json")
    return len(inputs)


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
        _lint_surface(native, reference, root)
        metadata_count = _artifact_lint(native, reference, root)
        json_count = _known_json_lint(native, reference, root)
        cff_cases = {
            "release": Path("CITATION.cff").read_text(encoding="utf-8"),
            "planted": Path("tests/write/planted/CITATION.cff").read_text(encoding="utf-8"),
            "licences": "cff-version: 1.2.0\ntitle: Lensgrind\nlicense: [MIT, BSD-3-Clause]\n",
            "tolerated-shape": "cff-version: 1.2.0\ntitle: Lensgrind\nauthors: none\npreferred-citation: true\n",
            "bom": "\ufeffcff-version: 1.2.0\r\ntitle: Lensgrind\r\n",
            "flow": "{cff-version: '1.2.0', title: Lensgrind}",
            "aliased-version": "x: &ver 1.2.0\ncff-version: *ver\n",
            "tagged-version": "cff-version: !!str 1.2.0\n",
            "anchored-authors": "cff-version: 1.2.0\nauthors: &authors [{family-names: Curie}]\nx: *authors\n",
            "unsupported-version": "cff-version: 1.1.0\n",
            "missing-version": "title: Lensgrind\n",
            "plain-null-version": "cff-version: null\n",
            "quoted-null-version": "cff-version: 'null'\n",
            "array-version": "cff-version: [1.2.0]\n",
            "mapping-version": "cff-version: {v: '1.2.0'}\n",
            "booleans-read-as-text": "cff-version: false\n",
            "not-a-mapping": "- author\n",
            "empty-document": "# comment\n",
            "plain-invalid-escape-text": "cff-version: 1.2.0\n" + r"title: '\uD800'",
            "double-backslash": "cff-version: 1.2.0\n" + r'title: "\\uD800"',
            "invalid-unicode-escape": "cff-version: 1.2.0\n" + r'title: "\uD800"',
            "invalid-unicode-long-escape": "cff-version: 1.2.0\n" + r'title: "\U0000D800"',
            "out-of-range-escape": "cff-version: 1.2.0\n" + r'title: "\U00110000"',
            "out-of-range-escape-key": "cff-version: 1.2.0\n" + r'"\UFFFFFFFF": text',
            "out-of-range-after-surrogate": "cff-version: 1.2.0\n" + r'title: "\uD800\U00110000"',
            "escaped-out-of-range-literal": "cff-version: 1.2.0\n" + r'title: "\\U00110000"',
            "highest-unicode-escape": "cff-version: 1.2.0\n" + r'title: "\U0010FFFF"',
            "undefined-alias": "cff-version: 1.2.0\nauthors: *missing\n",
            "unterminated-flow": "cff-version: 1.2.0\nauthors: [\n",
            "multiple-documents": "---\ncff-version: 1.2.0\n---\ncff-version: 1.2.0\n",
        }
        cases = []
        for label, content in cff_cases.items():
            path = root / "cff" / label / "CITATION.cff"
            path.parent.mkdir(parents=True)
            path.write_text(content, encoding="utf-8")
            cases.append(path.relative_to(root).as_posix())
        native_cff, python_cff = _run(native, cases, root), _run(reference, cases, root)
        assert native_cff[0] == python_cff[0]
        for actual, expected in zip(native_cff[1], python_cff[1], strict=True):
            assert actual == expected, (actual, expected)
        path = root / "cff" / "CITATION.cff"
        for malformed in ("cff-version: 1.2.0\ntitle: first\ntitle: second\n", "cff-version: 1.2.0\nauthors: [a, b}\n"):
            path.write_text(malformed, encoding="utf-8")
            for executable in (reference, native):
                code, [report] = _run(executable, ["cff/CITATION.cff"], root)
                assert code == 1
                [finding] = report["findings"]
                assert finding["rule"] == "unreadable"
                assert finding["line"] in {2, 3}
                assert finding["column"] > 0
        for name, content, message in (
            (
                "other.json",
                json.dumps({"@context": [CONTEXT.replace("3.0", "5.0"), CONTEXT_4, {"@vocab": "https://schema.org/"}]}),
                "only CodeMeta 2.0, 3.0, 3.1 and 4.0 are supported",
            ),
            ("build.gradle", "plugins {}", "cannot lint this metadata format"),
        ):
            (root / name).write_text(content, encoding="utf-8")
            code, reports = _run(native, [name], root)
            assert code == 1
            assert reports[0]["findings"][0]["message"] == message
            browser.append({"file": name, "input": content, "report": reports[0], "exit": code})

    if len(sys.argv) > 2:
        Path(sys.argv[2]).write_text(json.dumps(browser), encoding="utf-8")
    print(f"{len(browser) - 2} Python parity cases, batch ordering, and 2 scope refusals passed")  # noqa: T201 - test summary
    print(f"{len(cff_cases)} native CFF lint cases match Python")  # noqa: T201 - test summary
    print(f"{metadata_count} native distribution metadata lint cases match Python")  # noqa: T201 - test summary
    print(f"{json_count} native package and dataset JSON lint cases match Python")  # noqa: T201 - test summary
    print("Default text, quiet, color and directory discovery match Python")  # noqa: T201 - test summary
    print("GitHub annotations and SARIF reports match Python")  # noqa: T201 - test summary


if __name__ == "__main__":
    _main()
