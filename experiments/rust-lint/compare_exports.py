"""Compare repository export checks, previews and writes with Python."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

FIXTURE = Path(__file__).parent / "tests/fixtures/citation-export/datacite.codemeta.json"
EXPORTS = (
    "citation.bib",
    "docs/citation.datacite.xml",
    "citation.csl.json",
    "citation.enw",
    "citation.ris",
    "citation.apa.txt",
)


def _run(executable: Path, root: Path) -> tuple[list[dict], str, list[dict], dict[str, bytes]]:
    root.mkdir()
    source = FIXTURE.read_text(encoding="utf-8").replace(r"\u0000", "")
    (root / "codemeta.json").write_text(source, encoding="utf-8")
    (root / "citesync.toml").write_text(
        f'source = "codemeta.json"\nexports = {json.dumps(EXPORTS)}\n', encoding="utf-8"
    )
    (root / "citation.ris").write_text("obsolete\n", encoding="utf-8")

    def invoke(*args: str, expected: int) -> subprocess.CompletedProcess[str]:
        result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
            [executable, *args], cwd=root, capture_output=True, text=True, check=False, timeout=30
        )
        assert result.returncode == expected, (executable, args, result.stdout, result.stderr)
        return result

    checked = json.loads(invoke("check", "--json", expected=1).stdout)
    findings = [f for f in checked["findings"] if f["rule"] == "export-stale"]
    assert len(findings) == len(EXPORTS)
    diff = invoke("write", "--diff", expected=1).stdout
    assert all(f"+++ b/{name}" in diff for name in EXPORTS)
    assert not (root / "docs").exists()
    written = json.loads(invoke("write", "--json", expected=0).stdout)
    assert written["written_files"] == sorted(EXPORTS)
    assert written["fixed"] == len(EXPORTS)
    exported = {name: (root / name).read_bytes() for name in EXPORTS}
    repeat = json.loads(invoke("write", "--json", expected=0).stdout)
    assert repeat["written_files"] == []
    return findings, diff, written["findings"], exported


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    with tempfile.TemporaryDirectory() as temp:
        expected = _run(reference, Path(temp) / "python")
        actual = _run(native, Path(temp) / "rust")
    assert actual[:3] == expected[:3], (actual[:3], expected[:3])
    assert actual[3] == expected[3], [name for name in EXPORTS if actual[3][name] != expected[3][name]]
    print(f"{len(EXPORTS)} configured exports match Python findings, preview diff and written bytes")  # noqa: T201


if __name__ == "__main__":
    _main()
