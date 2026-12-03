"""Compare the native lookup CLI with Python at the current mapping pin."""

# ruff: noqa: INP001, S101

import subprocess
import sys
from pathlib import Path


def _lookup(executable: Path, args: tuple[str, ...]) -> tuple[int, bytes, bytes]:
    result = subprocess.run(  # noqa: S603 - compare two explicitly selected local CLIs
        [executable, "lookup", *args],
        capture_output=True,
        check=False,
        timeout=30,
    )
    return result.returncode, result.stdout, result.stderr


def _main() -> None:
    native = Path(sys.argv[1]).resolve()
    reference = Path(sys.executable).absolute().with_name("citesync")
    cases = (
        (),
        ("",),
        ("author",),
        ("  GiVeN-NaMeS  ",),
        ("repository",),
        ("author[].@id",),
        ("unmapped-field",),
        ("résumé",),
        ("--", "--unmapped-field"),
        ("author", "extra"),
        ("--help",),
    )
    for args in cases:
        actual = _lookup(native, args)
        expected = _lookup(reference, args)
        assert actual == expected, (args, actual, expected)
    print(f"{len(cases)} lookup commands match Python byte for byte")  # noqa: T201


if __name__ == "__main__":
    _main()
