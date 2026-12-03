"""Check the native Maven lane against the Python CLI."""

# ruff: noqa: INP001, S101, T201

import json
import subprocess
import sys
import tempfile
from pathlib import Path

POM = """<project xmlns="http://maven.apache.org/POM/4.0.0" xmlns:extra="urn:extra">
  <parent><version>2.3.4</version><relativePath>../absent/pom.xml</relativePath></parent>
  <extra:version>8.0.0</extra:version>
  <name>Lens &amp; Gauge</name>
  <developers><developer><name>Ada Example</name></developer></developers>
  <contributors><contributor><name>Riley Example</name></contributor></contributors>
  <scm><url>https://example.org/lens</url></scm>
</project>
"""
CFF = """cff-version: 1.2.0
message: Cite this.
title: Lens & Gauge
version: 1.0.0
repository-code: https://example.org/lens
license: MIT
authors:
  - given-names: Ada
    family-names: Example
"""


def _run(command: list[str], args: list[str], cwd: Path, file: str = "pom.xml") -> tuple[int, list[dict]]:
    process = subprocess.run(  # noqa: S603 - compare explicitly selected local CLIs
        [*command, *args], cwd=cwd, capture_output=True, check=False, timeout=30
    )
    report = json.loads(process.stdout)
    return process.returncode, [item for item in report["findings"] if item["file"] == file]


def _compare_licences(native: list[str], reference: list[str], root: Path) -> None:
    config = root / "citesync.toml"
    pom = root / "pom.xml"
    cff = root / "CITATION.cff"
    config.write_text(
        'manifests = ["pom.xml"]\n[required-fields]\n"pom.xml" = ["license"]\n',
        encoding="utf-8",
    )
    check = ["check", "--json"]
    for urls, held, terms in (
        (["https://example.org/License"], "https://example.org/License", ["version"]),
        (["https://[v1.x]/license"], "https://[v1.x]/license", ["version"]),
        (["https://[v1.AbC]:8443/license"], "https://[v1.AbC]:8443/license", ["version"]),
        (["https://example.org/License"], "https://example.org/license", ["license", "version"]),
        (
            ["https://spdx.org/licenses/apache-2.0.html", "https://spdx.org/licenses/MIT/"],
            "[MIT, Apache-2.0]",
            ["version"],
        ),
        (
            ["https://spdx.org/licenses/apache-2.0.html", "https://example.org/License"],
            "[https://example.org/License, Apache-2.0]",
            ["version"],
        ),
        (
            ["https://spdx.org/licenses/apache-2.0.html", "https://example.org/License"],
            "[https://example.org/other, Apache-2.0]",
            ["license", "version"],
        ),
    ):
        licences = "".join(f"<license><url>{url}</url></license>" for url in urls)
        pom.write_text(POM.replace("</project>", f"<licenses>{licences}</licenses></project>"), encoding="utf-8")
        (root / "CITATION.cff").write_text(CFF.replace("license: MIT", f"license: {held}"), encoding="utf-8")
        expected = _run(reference, check, root)
        assert sorted(finding["term"] for finding in expected[1]) == terms, expected
        actual = _run(native, check, root)
        assert actual == expected, (urls, held, actual, expected)
        original = pom.read_bytes()
        _run(native, ["write", "--json"], root)
        assert pom.read_bytes() == original

    config.write_text('source = "pom.xml"\nfiles = ["CITATION.cff"]\n', encoding="utf-8")
    cff.write_text(
        CFF.replace("license: MIT", "license: https://example.org/other").replace("1.0.0", "2.3.4"),
        encoding="utf-8",
    )
    expected = _run(reference, check, root, file="CITATION.cff")
    assert [finding["term"] for finding in expected[1]] == ["license"], expected
    assert _run(native, check, root, file="CITATION.cff") == expected
    original = cff.read_bytes()
    _run(native, ["write", "--json"], root, file="CITATION.cff")
    assert cff.read_bytes() == original


def _main() -> None:
    native = [str(Path(sys.argv[1]).resolve())]
    reference = [sys.executable, "-m", "citesync"]
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        pom = root / "pom.xml"
        (root / "CITATION.cff").write_text(CFF, encoding="utf-8")
        config = root / "citesync.toml"
        config.write_text('manifests = ["pom.xml"]\nwrite-manifests = ["version", "author"]\n', encoding="utf-8")
        for text, terms in (
            (POM, ["version"]),
            (POM.replace("<name>Lens", "<version>1.0.0</version><name>Lens"), []),
            (POM.replace("<name>Lens", "<version>${revision}</version><name>Lens"), []),
            (POM.replace("4.0.0", "4.1.0").replace("Ada Example", "Grace Example"), ["author", "version"]),
            (POM.replace("https://example.org/lens", "https://example.org/new"), ["codeRepository", "version"]),
            (
                POM.replace(
                    "</project>",
                    "<licenses><license><url>https://spdx.org/licenses/MIT</url></license></licenses></project>",
                ),
                ["version"],
            ),
            (
                POM.replace(
                    "</project>",
                    "<licenses><license><url>https://spdx.org/licenses/Apache-2.0</url></license></licenses></project>",
                ),
                ["license", "version"],
            ),
        ):
            pom.write_text(text, encoding="utf-8")
            check = ["check", "--json"]
            expected = _run(reference, check, root)
            assert sorted(finding["term"] for finding in expected[1]) == terms, expected
            actual = _run(native, check, root)
            assert actual == expected, (text, actual, expected)
            original = pom.read_bytes()
            _run(native, ["write", "--json"], root)
            assert pom.read_bytes() == original

        config.write_text(
            'manifests = ["pom.xml"]\n[required-fields]\n'
            '"pom.xml" = ["author", "contributor", "codeRepository", "license"]\n',
            encoding="utf-8",
        )
        partial = (
            POM.replace("Ada Example", "${author}")
            .replace("Riley Example", "${contributor}")
            .replace("https://example.org/lens", "${scm.url}")
            .replace("</project>", "<licenses><license><url>file:///LICENSE</url></license></licenses></project>")
        )
        pom.write_text(partial, encoding="utf-8")
        expected = _run(reference, ["check", "--json"], root)
        assert sorted(finding["term"] for finding in expected[1] if finding["rule"] == "required-field-missing") == [
            "author",
            "codeRepository",
            "contributor",
            "license",
        ], expected
        assert _run(native, ["check", "--json"], root) == expected

        for invalid in (
            "https://example.org:abc/License",
            "https://example.org:99999/License",
            "https://user@/License",
            "https://exam\uff0fple.org/License",
            "https://user\uff20example.org/License",
            "https://exam\uff1aple.org/License",
            "https://[v.invalid]/License",
            "https://[v1.]/License",
        ):
            pom.write_text(partial.replace("file:///LICENSE", invalid), encoding="utf-8")
            check = ["check", "--json"]
            assert _run(native, check, root) == _run(reference, check, root), invalid

        pom.write_text(POM.replace("Ada Example", "Ada Exam&#127;ple"), encoding="utf-8")
        status, findings = _run(native, ["lint", "--json", "pom.xml"], root)
        assert status == 1
        assert [f["rule"] for f in findings] == ["unreadable"]

        _compare_licences(native, reference, root)

        for text in (
            POM,
            "<project><name>Example</project>",
            "<project>",
            "<!DOCTYPE project><project/>",
            '<!DOCTYPE project SYSTEM "file:///does-not-exist"><project/>',
            '<project xmlns="urn:other"/>',
        ):
            pom.write_text(text, encoding="utf-8")
            lint = ["lint", "--json", "pom.xml"]
            assert _run(native, lint, root) == _run(reference, lint, root), text
    print("Maven lint and configured repository checks match Python; writes leave the POM unchanged")


if __name__ == "__main__":
    _main()
