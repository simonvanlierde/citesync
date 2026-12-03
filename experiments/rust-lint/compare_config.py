"""Compare the staged Rust config command with the existing Python CLI."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from tests.test_config import LOCATIONS


def _run(executable: Path, cwd: Path, *args: str) -> tuple[int, object, str]:
    result = subprocess.run(  # noqa: S603 - explicit local executables and fixtures
        [executable, "config", "--json", *args],
        cwd=cwd,
        check=False,
        text=True,
        encoding="utf-8",
        capture_output=True,
        timeout=15,
    )
    return result.returncode, json.loads(result.stdout) if result.stdout else None, result.stderr


def _main() -> None:  # noqa: PLR0915 - Keep the repository fixture and precedence sequence together.
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).with_name("citesync").absolute()
    compared = 0

    def compare(cwd: Path, *args: str) -> None:
        nonlocal compared
        expected = _run(reference, cwd, *args)
        actual = _run(native, cwd, *args)
        assert expected == actual, (args, expected, actual)
        compared += 1

    with tempfile.TemporaryDirectory() as temp:
        sandbox = Path(temp)
        root = sandbox / "repo"
        root.mkdir()
        (root / ".git").mkdir()
        (root / ".git/HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
        nested = root / "docs" / "notes"
        nested.mkdir(parents=True)
        for index, (_, name, text) in enumerate(LOCATIONS):
            if index != 4:  # index 3 holds both Cargo tables
                (root / name).write_text(text, encoding="utf-8")

        for index, (_, name, _) in enumerate(LOCATIONS):
            compare(nested)
            if index == 3:
                (root / name).write_text(LOCATIONS[4][2], encoding="utf-8")
            else:
                (root / name).unlink()
        compare(nested)
        compare(root, "--root", ".")
        compare(root, "--root", "")
        compare(root, "--root", "./missing")
        compare(root, "--source", "../codemeta.json")
        compare(root, "--dataset-license", "")

        config = root / "citesync.toml"
        config.write_text(
            """
source = "lab 🧪/CITATION.cff"
codemeta-version = "4.0"
files = ["lab 🧪/codemeta.json"]
manifests = ["lab 🧪/pyproject.toml", "pom.xml"]
write-manifests = "all"
exports = ["lab 🧪/paper.bib", "./lab 🧪/paper.bib"]
required-fields = { "lab 🧪/codemeta.json" = ["name"], "./lab 🧪/codemeta.json" = ["version", "name"] }
fill-missing = { "lab 🧪/codemeta.json" = ["version"] }
zenodo-contributor-type = "Researcher"
keywords-case-sensitive = true
keywords-ignore-separators = true
ignore = ["version-mismatch"]
""",
            encoding="utf-8",
        )
        compare(nested)
        compare(
            nested,
            "--source=package.json",
            "--dataset-codemeta",
            "data/record.json",
            "--dataset-license",
            " MIT ",
        )
        compare(nested, "--dataset-license", "MIT")

        for invalid in (
            'sources = "CITATION.cff"\n',
            'source = "../codemeta.json"\n',
            'files = "codemeta.json"\n',
            'manifests = ["CITATION.cff"]\n',
            'write-manifests = ["keyword"]\n',
            'write-manifests = ["repository"]\n',
            "write-manifests = [1]\n",
            'codemeta-version = "3.2"\n',
            "codemeta-version = 3.0\n",
            'exports = ["article.json"]\n',
            'exports = [".bib"]\n',
            'exports = ["../article.bib"]\n',
            'ignore = ["unreadable"]\n',
            'ignore = ["version"]\n',
            'zenodo-contributor-type = "Invalid"\n',
            'keywords-case-sensitive = "yes"\n',
            'required-fields = { "CITATION.cff" = ["contributor"] }\n',
            'required-fields = { "codemeta.json" = ["not-a-term"] }\n',
            'required-fields = { "codemeta.json" = [] }\n',
            'files = ["CITATION.cff"]\nfill-missing = { "codemeta.json" = ["name"] }\n',
            'dataset-codemeta = "codemeta.json"\n',
            'dataset-license = ""\n',
        ):
            config.write_text(invalid, encoding="utf-8")
            compare(root)

        outside = sandbox / "outside"
        outside.mkdir()
        (outside / "codemeta.json").write_text("{}", encoding="utf-8")
        try:
            (root / "outside").symlink_to(outside, target_is_directory=True)
        except OSError:
            pass  # Some Windows environments deny symlink creation.
        else:
            config.write_text('required-fields = { "outside/codemeta.json" = ["name"] }\n', encoding="utf-8")
            compare(root)

        config.write_text("source = \n", encoding="utf-8")
        for executable in (reference, native):
            code, payload, stderr = _run(executable, root)
            assert code == 3
            assert not stderr
            assert isinstance(payload, dict)
            assert payload["errors"][0]["message"].startswith("citesync.toml:1:")

        config.unlink()
        (root / "pyproject.toml").write_text("broken[", encoding="utf-8")
        (root / "package.json").write_text('{"citesync": {"source": "package.json"}}', encoding="utf-8")
        compare(root)
        (root / "package.json").write_text('{"citesync": "not a table"}', encoding="utf-8")
        compare(root)
        (root / "package.json").write_text('{"citesync": null}', encoding="utf-8")
        compare(root)
    print(f"{compared} config reports match Python, plus malformed-TOML exit and location")  # noqa: T201


if __name__ == "__main__":
    _main()
