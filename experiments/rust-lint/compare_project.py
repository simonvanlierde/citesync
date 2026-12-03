"""Compare a real configured write, including manifest version spellings, to Python."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

FILES = {
    "CITATION.cff": (
        'cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lensgrind\nversion: "2.1rc2"\nlicense: MIT\n'
        "authors:\n  - given-names: Ada\n    family-names: Lovelace\n"
    ),
    "codemeta.json": json.dumps(
        {
            "@context": "https://w3id.org/codemeta/3.0",
            "name": "Lensgrind",
            "version": "0.1.0",
            "license": "https://spdx.org/licenses/MIT",
            "author": [{"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}],
        },
        indent=2,
    )
    + "\n",
    "Cargo.toml": '[package]\nname = "lensgrind"\nversion = "0.1.0" # keep\nlicense = "MIT"\n',
    "pyproject.toml": '[project]\nname = "lensgrind"\nversion = "0.1.0" # keep\nlicense = "MIT"\n',
    "citesync.toml": (
        'files = ["codemeta.json"]\nmanifests = ["Cargo.toml", "pyproject.toml"]\nwrite-manifests = ["version"]\n'
    ),
}


def _run(executable: Path, root: Path) -> dict[str, bytes]:
    root.mkdir()
    for filename, content in FILES.items():
        (root / filename).write_text(content, encoding="utf-8")
    for command, expected in (("check", 1), ("write", 0), ("check", 0)):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, command, "--format", "json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        assert result.returncode == expected, (executable, command, result.stdout, result.stderr)
    return {name: (root / name).read_bytes() for name in FILES}


def _tagged_project(executable: Path, root: Path) -> tuple[list[dict], list[dict], dict[str, bytes]]:
    root.mkdir()
    for filename, content in FILES.items():
        (root / filename).write_text(content, encoding="utf-8")
    (root / "citesync.toml").write_text(
        FILES["citesync.toml"].replace('"pyproject.toml"]', '"pyproject.toml", "package.json"]'),
        encoding="utf-8",
    )
    (root / "package.json").write_text("{", encoding="utf-8")
    git = root / ".git"
    git.mkdir()
    (git / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (git / "packed-refs").write_text("a refs/tags/v2.2.0\n", encoding="utf-8")
    results = []
    for command in ("check", "write"):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, command, "--json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        assert result.returncode == 1, (executable, command, result.stdout, result.stderr)
        output = json.loads(result.stdout)
        results.append([f for f in output["findings"] if f["rule"] in {"unreadable", "version-behind-tag"}])
    return results[0], results[1], {name: (root / name).read_bytes() for name in (*FILES, "package.json")}


def _package_project(executable: Path, root: Path, name: str, *, prerelease: bool) -> bytes:
    root.mkdir()
    source = FILES["CITATION.cff"] if prerelease else FILES["CITATION.cff"].replace("2.1rc2", "2.1")
    (root / "CITATION.cff").write_text(source, encoding="utf-8")
    (root / "citesync.toml").write_text(
        f'manifests = ["{name}"]\nwrite-manifests = ["version"]\n',
        encoding="utf-8",
    )
    package = root / name
    original = {
        "typst.toml": '[package]\nname = "lensgrind"\nversion = "0.1.0" # pin\nlicense = "MIT"\n',
        "composer.json": '{"name":"example/lensgrind","version":"0.1.0","license":"MIT"}',
        "package.json": '{"name":"lensgrind","version":"0.1.0","license":"MIT"}',
    }[name].encode()
    package.write_bytes(original)
    can_write = name == "package.json" or (name == "typst.toml" and not prerelease)
    for command, expected in (("check", 1), ("write", 0 if can_write else 1)):
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, command, "--json"],
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        assert result.returncode == expected, (executable, command, result.stdout, result.stderr)
    written = package.read_bytes()
    version = b"2.1.0-rc.2" if prerelease else b"2.1.0"
    expected_bytes = original.replace(b"0.1.0", version) if can_write else original
    assert written == expected_bytes, (executable, name, written, expected_bytes)
    return written


def _positioned_mismatches(executable: Path, root: Path) -> list[dict]:
    result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
        [executable, "check", "--json"], cwd=root, capture_output=True, check=False, timeout=30
    )
    assert result.returncode == 1, (executable, result)
    return [
        f
        for f in json.loads(result.stdout)["findings"]
        if f["file"] == "codemeta.json" and f["rule"] in {"name-mismatch", "version-mismatch", "author-mismatch"}
    ]


def _check_position_reports(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    (root / "CITATION.cff").write_text(
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\nversion: 2.0.0\n"
        "authors:\n  - given-names: Ada\n    family-names: Lovelace\n",
        encoding="utf-8",
    )
    ordinary = """{
  "@context": "https://w3id.org/codemeta/4.0",
  "@type": "SoftwareSourceCode",
  "name": "Old clocks",
  "softwareVersion": "1.0.0",
  "author": [{"@type": "Person", "givenName": "Ada", "familyName": "Byron"}]
}
"""
    inline = ordinary.replace(
        '  "name": "Old clocks",',
        r'  "ex:extra": {"name": "Measuring Zürich"}, "na\u006de": "Old clocks",',
    )
    repeated = ordinary.replace('  "name": "Old clocks",', r'  "name": "First", "na\u006de": "Old clocks",')
    for label, text in (
        ("aliases and author list", ordinary),
        ("nested and Unicode before escaped key", inline),
        ("equivalent duplicate keys", repeated),
        ("unrelated large integer", ordinary.replace('  "name":', '  "ex:count": 18446744073709551616, "name":')),
        *(
            (
                f"blank preferred alias {blank}",
                ordinary.replace('"softwareVersion":', f'"version": {blank}, "softwareVersion":'),
            )
            for blank in ('""', "null", "[]")
        ),
        ("CRLF", ordinary.replace("\n", "\r\n")),
        ("lone CR", ordinary.replace("\n", "\r")),
    ):
        (root / "codemeta.json").write_bytes(text.encode())
        expected = _positioned_mismatches(reference, root)
        actual = _positioned_mismatches(native, root)
        assert {f["term"] for f in expected} == {"name", "version", "author"}, (label, expected)
        assert all(f["line"] and f["column"] for f in expected), (label, expected)
        assert actual == expected, (label, actual, expected)

    # If the source has no version, the two peers still compare and place the target's finding.
    cff = root / "CITATION.cff"
    cff.write_text(cff.read_text(encoding="utf-8").replace("version: 2.0.0\n", ""), encoding="utf-8")
    (root / "a").mkdir()
    (root / "citesync.toml").write_text('files = ["a/codemeta.json", "codemeta.json"]\n', encoding="utf-8")
    peer = json.loads(ordinary) | {"name": "Clock study", "author": [], "softwareVersion": "2.0.0"}
    (root / "a" / "codemeta.json").write_text(json.dumps(peer), encoding="utf-8")
    (root / "codemeta.json").write_text(json.dumps(peer | {"softwareVersion": "1.0.0"}, indent=2), encoding="utf-8")
    expected = _positioned_mismatches(reference, root)
    assert [f["term"] for f in expected] == ["version"], expected
    assert _positioned_mismatches(native, root) == expected


def _check_missing_terms(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    (root / "CITATION.cff").write_text(
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\n"
        "authors:\n  - given-names: Ada\n    family-names: Lovelace\n",
        encoding="utf-8",
    )
    (root / "codemeta.json").write_text(
        '{"@context":"https://w3id.org/codemeta/4.0","name":"Old clocks","softwareVersion":"1.0.0"}\n',
        encoding="utf-8",
    )

    def run(executable: Path, *args: str) -> dict:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, "check", "--json", *args], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert result.returncode == 1, (executable, result)
        return json.loads(result.stdout)

    expected = run(reference)
    notes = [f for f in expected["findings"] if f["rule"] == "not-checked"]
    assert notes
    assert not {"version", "author"} & {f["term"] for f in notes}
    native_report = run(native)
    assert native_report.pop("native_scope"), native_report
    assert native_report == expected, (native_report, expected)

    cff = root / "CITATION.cff"
    cff.write_text(cff.read_text(encoding="utf-8") + "version: 1.0.0\n", encoding="utf-8")
    (root / ".git").mkdir()
    (root / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    (root / ".git" / "packed-refs").write_text("a refs/tags/v2.0.0\n", encoding="utf-8")
    native_with_tag = run(native)
    assert native_with_tag.pop("native_scope"), native_with_tag
    assert native_with_tag == run(reference), native_with_tag
    assert any(f["rule"] == "version-behind-tag" for f in native_with_tag["findings"])

    for option, value in (("--target", "codemeta.json"), ("--source", "CITATION.cff"), ("--dataset-license", "MIT")):
        explicit = run(native, option, value)
        assert not any(f["rule"] == "not-checked" for f in explicit["findings"]), option

    manifest = root / "package.json"
    manifest.write_text('{"name":"clock-study","private":true}\n', encoding="utf-8")
    assert not any(f["rule"] == "not-checked" for f in run(native)["findings"])
    manifest.unlink()

    # A configured collection can contain terms outside the strict two-file classifier.
    (root / "citesync.toml").write_text('files = ["codemeta.json"]\n', encoding="utf-8")
    assert not any(f["rule"] == "not-checked" for f in run(native)["findings"])


def _check_required_positions(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    (root / "archive").mkdir()
    (root / "isolated").mkdir()
    (root / "CITATION.cff").write_text(
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\n", encoding="utf-8"
    )
    config = root / "citesync.toml"
    required = """
dataset-codemeta = "archive/data.json"
[required-fields]
"codemeta.json" = ["version", "identifier", "author"]
"archive/data.json" = ["version", "identifier"]
"isolated/codemeta.json" = ["author"]
"missing/codemeta.json" = ["version"]
"""
    config.write_text(required, encoding="utf-8")
    codemeta = root / "codemeta.json"
    original = (
        b'{\r\n  "@context":"https://w3id.org/codemeta/4.0",\r\n'
        b'  "name":"Clock study", "author": [],\r\n  "softwareVersion":""\r\n}\r\n'
    )
    codemeta.write_bytes(original)
    (root / "isolated" / "codemeta.json").write_bytes(original)
    (root / "archive" / "data.json").write_text(
        '{\n "@context":"https://w3id.org/codemeta/4.0", "@type":"Dataset",\n'
        ' "name":"Clock measurements", "identifier": [], "version": null\n}',
        encoding="utf-8",
    )

    def findings(executable: Path) -> list[dict]:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, "check", "--json"], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert result.returncode == 1, (executable, result)
        return [f for f in json.loads(result.stdout)["findings"] if f["rule"] == "required-field-missing"]

    expected = findings(reference)
    assert {(f["file"], f["term"]): (f["line"], f["column"]) for f in expected} == {
        ("archive/data.json", "identifier"): (3, 31),
        ("archive/data.json", "version"): (3, 49),
        ("codemeta.json", "author"): (3, 25),
        ("codemeta.json", "identifier"): (None, None),
        ("codemeta.json", "version"): (4, 3),
        ("isolated/codemeta.json", "author"): (None, None),
        ("missing/codemeta.json", "version"): (None, None),
    }
    assert findings(native) == expected
    config.write_text('source = "codemeta.json"\n' + required, encoding="utf-8")
    assert findings(native) == findings(reference) == expected
    codemeta.write_bytes(original.replace(b'"softwareVersion":""', b'"version":"", "softwareVersion":"2.0.0"'))
    expected = [f for f in expected if (f["file"], f["term"]) != ("codemeta.json", "version")]
    assert findings(native) == findings(reference) == expected


def _check_required_decoding(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    citation = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\n"
    context = {"@context": "https://w3id.org/codemeta/4.0", "name": "Clock study"}
    valid_orcid = "https://orcid.org/0000-0002-1825-0097"
    codemeta_cases = (
        ("author", {"author": {"name": "Timing Lab"}}, False),
        ("author", {"author": [{"@type": "Person"}]}, True),
        ("author", {"author": [{"givenName": "Avery"}]}, False),
        ("author", {"author": [{"@id": "#local-person"}]}, True),
        ("author", {"author": [{"@id": "#local-person", "id": valid_orcid}]}, False),
        ("contributor", {"contributor": {"@type": "Role", "schema:author": valid_orcid}}, True),
        ("identifier", {"identifier": {"@id": "10.1234/only-a-link"}}, True),
        ("identifier", {"identifier": {"url": "10.1234/work"}}, False),
        ("identifier", {"identifier": [{"value": "a label", "url": "https://doi.org/10.1234%2Fwork"}]}, False),
        ("version", {"version": {}, "softwareVersion": "2.0"}, True),
        ("version", {"version": None, "softwareVersion": "2.0"}, False),
        ("keywords", {"keywords": ",\uff0c\u3001"}, True),
    )
    cases = [
        ("codemeta.json", json.dumps(context | record, indent=2), term, absent)
        for term, record, absent in codemeta_cases
    ]
    cases.extend(
        (
            ("CITATION.cff", citation + "authors:\n  - affiliation: Timing Lab\n", "author", True),
            ("CITATION.cff", citation + "authors:\n  - name: Timing Lab\n", "author", False),
            ("CITATION.cff", citation + "authors:\n  - family-names: true\n", "author", False),
            ("CITATION.cff", citation + "authors:\n  - family-names: null\n", "author", True),
            (
                "CITATION.cff",
                citation + 'doi: ""\nidentifiers:\n  - type: doi\n    value: 10.1234/work\n',
                "identifier",
                False,
            ),
            (
                ".zenodo.json",
                '{"related_identifiers":[{"relation":"isSupplementTo","identifier":"10.1234/work"}]}',
                "codeRepository",
                True,
            ),
            (
                "package.json",
                '{"name":"clock-study","repository":{"url":"example/clock-study"}}',
                "codeRepository",
                False,
            ),
            ("package.json", '{"name":"clock-study","author":{"email":"timing@example.org"}}', "author", True),
            ("package.json", '{"name":"clock-study","author":"Avery Example <avery@example.org>"}', "author", False),
            ("pyproject.toml", '[build-system]\n[project]\nversion="1"\ndynamic=["version"]\n', "version", True),
            (
                "pyproject.toml",
                '[build-system]\n[project.urls]\n"Source Code"="https://example.org/study"\n',
                "codeRepository",
                False,
            ),
            ("Cargo.toml", '[workspace.package]\nversion="1"\n[package]\nversion.workspace=true\n', "version", False),
            ("Cargo.toml", '[workspace.package]\nlicense="MIT"\n', "version", True),
            ("Cargo.toml", '[workspace.package]\nversion="1"\n', "version", False),
            (
                "composer.json",
                '{"source":{"url":{"unrelated":"ignored"}},"support":{"source":"example/clock-study"}}',
                "codeRepository",
                True,
            ),
        )
    )
    manifests = {"package.json", "pyproject.toml", "Cargo.toml", "composer.json"}
    for index, (filename, content, term, absent) in enumerate(cases):
        sample = root / str(index)
        sample.mkdir()
        (sample / "CITATION.cff").write_text(citation, encoding="utf-8")
        (sample / filename).write_text(content, encoding="utf-8")
        config = f'[required-fields]\n"{filename}" = ["{term}"]\n'
        if filename in manifests:
            config = f'manifests = ["{filename}"]\n' + config
        (sample / "citesync.toml").write_text(config, encoding="utf-8")

        def required(executable: Path, cwd: Path = sample, file: str = filename) -> list[dict]:
            result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
                [executable, "check", "--json"], cwd=cwd, capture_output=True, check=False, timeout=30
            )
            assert result.returncode in (0, 1), (executable, cwd, result)
            return [
                f
                for f in json.loads(result.stdout)["findings"]
                if f["file"] == file and f["rule"] in {"required-field-missing", "role-dangling"}
            ]

        expected = required(reference)
        assert any(f["rule"] == "required-field-missing" for f in expected) == absent, (index, expected)
        assert required(native) == expected, (index, filename, content, required(native), expected)


def _check_discovery_reports(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    citation = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\nversion: 2.0.0\n"
    (root / "CITATION.cff").write_text(citation, encoding="utf-8")
    (root / "codemeta.json").write_text(
        '{"@context":"https://w3id.org/codemeta/4.0","name":"Clock study","version":"2.0.0"}',
        encoding="utf-8",
    )
    (root / "pyproject.toml").write_text('[project]\nname="clock-study"\nversion="1.0.0"\n', encoding="utf-8")
    (root / "package.json").write_text('{"name":"clock-study","version":"1.0.0","private":true}', encoding="utf-8")
    config_path = root / "citesync.toml"

    def report(executable: Path, status: int) -> dict:
        run = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, "check", "--json"], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert run.returncode == status, (executable, run)
        assert not run.stderr, (executable, run)
        decoded = json.loads(run.stdout)
        if "findings" in decoded:
            decoded.pop("native_scope", None)
            # Absence notes require every configured reader to supply all mapped values.
            decoded["findings"] = [f for f in decoded["findings"] if f["file"] is not None]
            decoded["summary"]["info"] = sum(f["severity"] == "info" for f in decoded["findings"])
        return decoded

    default = report(reference, 0)
    assert default["summary"]["files"] == 2
    assert [f["rule"] for f in default["findings"]] == ["manifest-skipped", "manifest-skipped"]
    assert report(native, 0) == default
    config_path.write_text('manifests = ["pyproject.toml", "package.json"]\n', encoding="utf-8")
    configured = report(reference, 1)
    assert configured["summary"]["files"] == 4
    assert [f["rule"] for f in configured["findings"]] == ["version-mismatch", "version-mismatch"]
    assert report(native, 1) == configured
    config_path.write_text('manifests = ["other/package.json"]\n', encoding="utf-8")
    assert report(native, 3) == report(reference, 3)

    # Repeated underlying files are harmless in check. Write keeps its single-destination rule.
    (root / "archive").mkdir()
    try:
        (root / "archive" / "codemeta.json").symlink_to(root / "codemeta.json")
    except (NotImplementedError, OSError):
        return
    config_path.write_text('files = ["codemeta.json", "archive/codemeta.json"]\nmanifests = []\n', encoding="utf-8")
    aliased = report(reference, 0)
    assert aliased["summary"]["files"] == 3
    assert report(native, 0) == aliased


def _check_julia_source(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    citation = (
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\nversion: 1.0.0\n"
        "authors:\n  - given-names: Riley\n    family-names: Example\n"
    )
    target = root / "CITATION.cff"
    target.write_text(citation, encoding="utf-8")
    config_path = root / "citesync.toml"

    def report(executable: Path, status: int) -> list:
        run = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, "check", "--json"], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert run.returncode == status, (executable, run)
        decoded = json.loads(run.stdout)
        return [f for f in decoded["findings"] if f["file"] is not None]

    cases = (
        ('version = "1.0.0"\nauthors = ["Riley Example <riley@example.org>"]\n', 0, ()),
        ('version = "1.0.0"\nauthors = ["Example, Riley"]\n', 0, ()),
        ('version = "1.0.0"\nauthors = [{name = "Example, Riley"}]\n', 1, ("author-mismatch",)),
        (
            'version = "2.0.0"\nauthors = [{given-names = "Riley", family-names = "Example"}]\n',
            1,
            ("version-mismatch",),
        ),
        (
            'version = "1.0.0"\nauthors = [{given-names = "Gracey", family-names = "Example"}]\n',
            1,
            ("author-mismatch",),
        ),
        ('uuid = "bad"\n', 1, ("unreadable",)),
    )
    for filename in ("Project.toml", "JuliaProject.toml"):
        source = root / filename
        config_path.write_text(
            f'source = "{filename}"\n[required-fields]\n"{filename}" = ["author"]\n', encoding="utf-8"
        )
        for text, status, rules in cases:
            source.write_text(text, encoding="utf-8")
            expected = [f for f in report(reference, status) if f["rule"] != "not-checked"]
            reference_rules = tuple(f["rule"] for f in expected)
            assert reference_rules == rules
            assert [f for f in report(native, status) if f["rule"] != "not-checked"] == expected
            assert target.read_text(encoding="utf-8") == citation

        for text in ('authors = ["<nobody@example.org>"]', "authors = [{given-names = 42}]", "version = 1"):
            source.write_text(text, encoding="utf-8")
            results = []
            for executable in (reference, native):
                linted = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
                    [executable, "lint", "--json", filename], cwd=root, capture_output=True, check=False, timeout=30
                )
                assert linted.returncode == 1, (executable, linted)
                results.append(json.loads(linted.stdout))
            assert results[0] == results[1], (text, results)

        config_path.write_text(f'source = "{filename}"\nfiles = ["codemeta.json"]\n', encoding="utf-8")
        source.write_text('authors = [{given-names = "Ada", orcid = "0000-0002-1825-0097"}]\n', encoding="utf-8")
        for orcid, status in (("0000-0002-1825-0097", 0), ("0000-0002-1825-0098", 1)):
            (root / "codemeta.json").write_text(
                json.dumps(
                    {
                        "@context": "https://w3id.org/codemeta/4.0",
                        "author": [{"@type": "Person", "givenName": "Ada", "@id": f"https://orcid.org/{orcid}"}],
                    }
                ),
                encoding="utf-8",
            )
            expected = report(reference, status)
            assert tuple(f["rule"] for f in expected) == (("author-mismatch",) if status else ())
            assert report(native, status) == expected

        # The next basename must not pick up this fixture's peer.
        (root / "codemeta.json").unlink()


def _check_description(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    path = root / "DESCRIPTION"

    def run(executable: Path, *args: str) -> tuple[int, list[dict]]:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, *args, "--json"], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert not result.stderr or args == ("write",), result
        assert result.returncode in (0, 1), result
        return result.returncode, [f for f in json.loads(result.stdout)["findings"] if f["file"] is not None]

    fixture = (
        "Package: lensgauge\nVersion: 1.0\n"
        "Authors@R: c(person(c('Ada', 'Marie'), 'Example', role = c('aut', 'ctb'),\n"
        "    comment = c(ORCID = '0000-0002-1825-0097')),\n"
        "    person('Riley', 'Example', role = 'ctb'))\n"
    )
    for text, status in (
        (fixture, 0),
        (fixture.replace("\n", "\r\n"), 0),
        ("Package: a\n", 1),
        (" stray continuation\n", 1),
        ("Package: lensgauge\nPackage: other\n", 1),
        ("Package: lensgauge\n\nVersion: 1.0\n", 1),
        ("Package: lensgauge\nEncoding: latin1\n", 1),
        ('Package: lensgauge\nAuthors@R: system("touch marker")\n', 1),
        ('Package: lensgauge\nAuthors@R: person("Ada", given="Riley")\n', 1),
        ('Package: lensgauge\nAuthors@R: person(NULL, NULL, role="aut")\n', 1),
        ('Package: lensgauge\nAuthors@R: c(person("Ada"), "other")\n', 1),
        ('Package: lensgauge\nAuthors@R: person("\\ud800", "Example", role="aut")\n', 1),
        ("Package: lensgauge\nURL: https://[example]/a/b\n", 1),
        ("Package: lensgauge\nDate: yesterday\nAuthor: prose\nLicense: MIT + file LICENSE\n", 0),
    ):
        path.write_bytes(text.encode())
        expected = run(reference, "lint", path.name)
        assert expected[0] == status, (text, expected)
        assert run(native, "lint", path.name) == expected, text
        assert not (root / "marker").exists()

    (root / "citesync.toml").write_text(
        'source = "DESCRIPTION"\nfiles = ["codemeta.json"]\n'
        '[required-fields]\nDESCRIPTION = ["author", "contributor"]\n',
        encoding="utf-8",
    )
    path.write_text(fixture, encoding="utf-8")
    agreeing = {
        "@type": "Person",
        "givenName": "Ada Marie",
        "familyName": "Example",
        "@id": "https://orcid.org/0000-0002-1825-0097",
    }
    for author, status in (
        ([agreeing], 0),
        ([agreeing | {"@id": "https://orcid.org/0000-0002-1825-0098"}], 1),
        (agreeing | {"givenName": "Riley"}, 1),
        ([{"@type": "Organization", "name": "Another Lab"}], 1),
    ):
        (root / "codemeta.json").write_text(
            json.dumps(
                {
                    "@context": "https://w3id.org/codemeta/4.0",
                    "version": "1.0",
                    "author": author,
                }
            ),
            encoding="utf-8",
        )
        expected = run(reference, "check")
        assert expected[0] == status, expected
        assert run(native, "check") == expected

    config = root / "citesync.toml"
    config.write_text(
        'source = "DESCRIPTION"\nfiles = ["codemeta.json"]\nwrite-manifests = ["version"]\n',
        encoding="utf-8",
    )
    original = fixture.replace("Version: 1.0", "Version: 2.0").replace("\n", "\r\n").encode()
    peer = root / "codemeta.json"
    original_peer = peer.read_bytes()
    for executable in (reference, native):
        path.write_bytes(original)
        peer.write_bytes(original_peer)
        run(executable, "write")
        assert path.read_bytes() == original

    path.write_text("Package: lensgauge\nLicense: GPL-2 | MIT\nDate: 2025-02-29\n", encoding="utf-8")
    (root / "codemeta.json").write_text(
        '{"@context":"https://w3id.org/codemeta/4.0","license":"MIT"}', encoding="utf-8"
    )
    expected = run(reference, "check")
    assert expected[0] == 1
    assert run(native, "check") == expected

    path.write_text(
        r"""Package: lensgauge
Authors@R: person("Ada", "Exa\u007fmple", role="aut")
""",
        encoding="utf-8",
    )
    code, report = run(native, "lint", path.name)
    assert code == 1
    assert report[0]["rule"] == "unreadable"


def _check_lint_positions(native: Path, reference: Path, root: Path) -> None:
    root.mkdir()
    (root / "CITATION.cff").write_text(
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\n", encoding="utf-8"
    )
    person = {"@type": "Person", "givenName": "Ada", "familyName": "Lovelace", "na_me": "extra"}
    record = {
        "@context": "https://w3id.org/codemeta/4.0",
        "name": "Clock study",
        "licence": "MIT",
        "author": person,
        "contributor": [person],
        "wrong.foo": "a literal field",
    }
    text = json.dumps(record, indent=2).replace('"na_me":', r'"na_m\u0065":')
    (root / "codemeta.json").write_bytes(text.replace("\n", "\r\n").encode())

    def findings(executable: Path) -> list[dict]:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, "check", "--json"], cwd=root, capture_output=True, check=False, timeout=30
        )
        assert result.returncode == 1, (executable, result)
        return [f for f in json.loads(result.stdout)["findings"] if f["rule"] in {"unknown-term", "foreign-term"}]

    expected = findings(reference)
    assert {f["term"]: (f["line"], f["column"]) for f in expected} == {
        "author.na_me": (9, 5),
        "contributor.na_me": (11, 3),
        "licence": (4, 3),
        "wrong.foo": (None, None),
    }
    assert findings(native) == expected
    (root / "citesync.toml").write_text('source = "codemeta.json"\n', encoding="utf-8")
    assert findings(native) == findings(reference) == expected

    record["author"] = person | {"na[0]": "a bracketed key"}
    record.update({"ex:plus+variant": 1, "broken]": 2, "foo.bar]": 3})
    (root / "codemeta.json").write_text(json.dumps(record, indent=2), encoding="utf-8")
    expected = findings(reference)
    positions = {f["term"]: (f["line"], f["column"]) for f in expected}
    assert all(positions[term][0] for term in ("author.na[0]", "ex:plus+variant", "broken]", "foo.bar]"))
    assert findings(native) == expected

    (root / "codemeta.json").write_text(
        json.dumps({"@context": record["@context"], "name": record["name"], "": "empty key"}), encoding="utf-8"
    )
    expected = findings(reference)
    assert [(f["term"], f["line"], f["column"]) for f in expected] == [("", None, None)]
    assert findings(native) == expected


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        _check_position_reports(native, reference, Path(temp) / "positions")
        _check_missing_terms(native, reference, Path(temp) / "absence")
        _check_required_positions(native, reference, Path(temp) / "required")
        _check_required_decoding(native, reference, Path(temp) / "required-decoding")
        _check_discovery_reports(native, reference, Path(temp) / "discovery")
        _check_julia_source(native, reference, Path(temp) / "julia")
        _check_description(native, reference, Path(temp) / "description")
        _check_lint_positions(native, reference, Path(temp) / "lint")
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
        tagged_rust = _tagged_project(native, Path(temp) / "tagged-rust")
        tagged_python = _tagged_project(reference, Path(temp) / "tagged-python")
        for index, (name, prerelease) in enumerate(
            (("typst.toml", False), ("typst.toml", True), ("composer.json", False), ("package.json", True))
        ):
            native_bytes = _package_project(native, Path(temp) / f"native-{index}", name, prerelease=prerelease)
            python_bytes = _package_project(reference, Path(temp) / f"python-{index}", name, prerelease=prerelease)
            assert native_bytes == python_bytes
    assert tagged_rust == tagged_python, (tagged_rust[:2], tagged_python[:2])
    assert actual == expected, [name for name in FILES if actual[name] != expected[name]]
    print("Repository writes, release tags, CodeMeta locations and package diagnostics match Python")  # noqa: T201


if __name__ == "__main__":
    _main()
