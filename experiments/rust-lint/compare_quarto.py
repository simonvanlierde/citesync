"""Compare Quarto reads and version edits against the Python CLI."""

# ruff: noqa: INP001, S101, T201

import json
import subprocess
import sys
import tempfile
from collections.abc import Callable
from pathlib import Path

CFF = """cff-version: 1.2.0
message: Cite this.
title: Lens finder
version: 1.0.0
authors:
  - given-names: Ada
    family-names: Example
  - given-names: Riley
    family-names: Example
"""
QUARTO = """# Extension metadata
title: Lens gauge
author: Ada Example
version: 2.0.0
quarto-required: ">=1.8"
contributes:
  filters: [lens.lua]
"""


def _run(command: list[str], args: list[str], root: Path) -> tuple[int, list[dict]]:
    process = subprocess.run(  # noqa: S603 - compare explicitly selected local CLIs
        [*command, *args], cwd=root, capture_output=True, check=False, timeout=30
    )
    report = json.loads(process.stdout)
    assert not report["errors"], report
    return process.returncode, [item for item in report["findings"] if item["file"]]


def _check_malformed(extension: Path, agree: Callable[[list[str], list[str]], None]) -> None:
    for text in (
        "title: Lens\nauthor: [Ada Example]\n",
        "title: Lens\nversion: [",
        "title: Lens\nversion: *missing\n",
        "title: Lens\n---\ntitle: Gauge\n",
        "title: Lens\ntitle: Gauge\n",
        "title: Lens\n? &v version\n: '2.0.0'\n? *v\n: '1.0.0'\n",
        "title: Lens\n? {a: b}\n: thing\n",
        "extra:\n  x: one\n  x: two\nother:\n  y: three\n  y: four\n",
        "- not a mapping\n",
    ):
        extension.write_text(text, encoding="utf-8")
        agree(["lint", "--json", extension.name], ["unreadable"])
        agree(["check", "--json"], ["unreadable"])


def _check_key_forms(extension: Path, agree: Callable[[list[str], list[str]], None]) -> None:
    for version in (
        "x: &mapped version\n? *mapped\n: '2.0.0'\n",
        "? &mapped version\n: '2.0.0'\n",
        "? !!str version\n: '2.0.0'\n",
    ):
        extension.write_text(f"title: Lens\nauthor: Ada Example\n{version}", encoding="utf-8")
        agree(["check", "--json"], ["version-mismatch"])

    extension.write_text(
        "version: 1.0.0\noptions: {true: one, True: two, 1: three, 0x1: four}\n? [a, b]\n: thing\n",
        encoding="utf-8",
    )
    agree(["check", "--json"], [])


def _check_writes(extension: Path, config: Path, native: list[str], reference: list[str]) -> None:
    root = extension.parent
    cff = root / "CITATION.cff"
    source = CFF.replace("1.0.0", "1.3.0rc1").encode()
    version = b"1.3.0-rc.1"
    cff.write_bytes(source)
    config.write_text(f'manifests = ["{extension.name}"]\nwrite-manifests = ["version"]\n', encoding="utf-8")

    def write(command: list[str], flag: str) -> subprocess.CompletedProcess[bytes]:
        return subprocess.run(  # noqa: S603 - compare explicitly selected local CLIs
            [*command, "write", flag], cwd=root, capture_output=True, check=False, timeout=30
        )

    def preview(command: list[str]) -> tuple[int, bytes]:
        result = write(command, "--diff")
        return result.returncode, result.stdout

    def use_python() -> None:
        needs_python = "Python writer"
        before = {path: path.read_bytes() for path in root.iterdir() if path.is_file()}
        diff = write(native, "--diff")
        assert (diff.returncode, diff.stdout) == (3, b""), diff
        assert needs_python in diff.stderr.decode()
        result = write(native, "--json")
        assert result.returncode == 3, result
        assert needs_python in json.loads(result.stdout)["errors"][0]["message"]
        assert all(path.read_bytes() == text for path, text in before.items())
        assert _run(reference, ["write", "--json"], root) == (0, [])

    for quote, bom, newline in (("", "", "\n"), ("'", "\ufeff", "\r\n"), ('"', "", "\n")):
        initial = (
            bom
            + QUARTO.replace("version: 2.0.0", f"version: {quote}2.0.0{quote}    # Release version").replace(
                "\n", newline
            )
        ).encode()
        expected = initial.replace(b"2.0.0", version)
        for command in (reference, native):
            extension.write_bytes(initial)
            code, diff = preview(command)
            assert code == 1, (command, code, diff)
            assert version in diff, (command, diff)
            assert extension.read_bytes() == initial
            for _ in range(2):
                assert _run(command, ["write", "--json"], root) == (0, [])
                assert extension.read_bytes() == expected
            assert preview(command) == (0, b"")
        assert cff.read_bytes() == source

    for form in (
        "fixture: &old '2.0.0'\nversion: *old",
        "version: !!str 2.0.0",
        "version: |-\n  2.0.0",
        "version: 2.0.0\r\n# Mixed newline",
    ):
        initial = QUARTO.replace("version: 2.0.0", form).encode()
        extension.write_bytes(initial)
        use_python()
        assert version in extension.read_bytes()

    codemeta = root / "codemeta.json"
    codemeta.write_text(
        '{"@context": "https://w3id.org/codemeta/4.0", "@type": "SoftwareSourceCode", "version": "2.0.0"}\n',
        encoding="utf-8",
    )
    config.write_text(f'manifests = ["{extension.name}"]\nwrite-manifests = ["version", "author"]\n', encoding="utf-8")
    extension.write_text(QUARTO.replace("Ada Example", "Grace Example"), encoding="utf-8")
    use_python()
    assert extension.read_bytes() == QUARTO.encode().replace(b"2.0.0", version)
    assert json.loads(codemeta.read_bytes())["version"] == "1.3.0rc1"
    codemeta.unlink()

    cff.write_text(CFF, encoding="utf-8")


def _main() -> None:
    native = [str(Path(sys.argv[1]).resolve())]
    reference = [sys.executable, "-m", "citesync"]
    check = ["check", "--json"]
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        (root / "CITATION.cff").write_text(CFF, encoding="utf-8")
        config = root / "citesync.toml"

        def agree(args: list[str], rules: list[str]) -> None:
            expected = _run(reference, args, root)
            assert [item["rule"] for item in expected[1]] == rules, expected
            actual = _run(native, args, root)
            assert actual == expected, (args, actual, expected)

        for name in ("_extension.yml", "_extension.yaml"):
            extension = root / name
            extension.write_text(QUARTO, encoding="utf-8")
            config.write_text(f'source = "{name}"\nfiles = ["CITATION.cff"]\n', encoding="utf-8")
            agree(check, ["version-mismatch"])
            extension.write_text(QUARTO.replace("Ada Example", "Grace Example"), encoding="utf-8")
            agree(check, ["author-mismatch", "version-mismatch"])
            extension.write_text("author: [Ada Example]\n", encoding="utf-8")
            agree(check, ["not-checked", "not-checked", "unreadable"])
            extension.write_text(QUARTO, encoding="utf-8")
            config.unlink()
            agree(check, ["version-mismatch"])

            config.write_text(f'manifests = ["{name}"]\n', encoding="utf-8")
            extension.write_bytes(
                "\ufeff".encode() + QUARTO.replace("Ada Example", "Grace Example").replace("\n", "\r\n").encode()
            )
            agree(check, ["author-mismatch", "version-mismatch"])
            original = extension.read_bytes()
            _run(native, ["write", "--json"], root)
            assert extension.read_bytes() == original
            preview = subprocess.run(  # noqa: S603 - compare explicitly selected local CLIs
                [*native, "write", "--diff"], cwd=root, capture_output=True, check=False, timeout=30
            )
            assert (preview.returncode, preview.stdout) == (0, b""), preview
            assert extension.read_bytes() == original
            _check_writes(extension, config, native, reference)

            config.write_text(
                f'manifests = ["{name}"]\n[required-fields]\n"{name}" = ["author", "name", "version"]\n',
                encoding="utf-8",
            )
            extension.write_text("title: null\nauthor: {}\nversion: ~\n", encoding="utf-8")
            agree(check, ["required-field-missing"] * 3)

            config.write_text(f'manifests = ["{name}"]\n', encoding="utf-8")
            _check_malformed(extension, agree)
            _check_key_forms(extension, agree)
            extension.write_text(
                'fixture: &old "2.0.0"\nversion: *old\nother: &old 3.0.0\nauthor: !!str Ada Example\nlicense: MIT\n',
                encoding="utf-8",
            )
            agree(check, ["version-mismatch"])
            extension.unlink()

        short = root / "_extension.yml"
        long = root / "_extension.yaml"
        short.write_text(QUARTO, encoding="utf-8")
        long.write_text(QUARTO.replace("2.0.0", "3.0.0"), encoding="utf-8")
        (root / "CITATION.cff").write_text(CFF.replace("version: 1.0.0\n", ""), encoding="utf-8")
        for names in ('"_extension.yml", "_extension.yaml"', '"_extension.yaml", "_extension.yml"'):
            config.write_text(f"manifests = [{names}]\n", encoding="utf-8")
            agree(check, ["version-mismatch"])
    print("Both Quarto extension filenames match Python on reads and guarded version edits")


if __name__ == "__main__":
    _main()
