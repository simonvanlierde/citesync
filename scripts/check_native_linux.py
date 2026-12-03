"""Check the executable's dependencies and glibc ABI floor before tagging its wheel."""

import re
import subprocess
import sys
from pathlib import Path

_SYSTEM_LIBRARIES = {
    "ld-linux-x86-64.so.2",
    "libc.so.6",
    "libdl.so.2",
    "libgcc_s.so.1",
    "libm.so.6",
    "libpthread.so.0",
    "librt.so.1",
    "libutil.so.1",
}


def main(binary: Path, floor: str) -> None:
    """Refuse a wheel tag if the linked executable requires a newer glibc or bundled libraries."""
    report = subprocess.check_output(["readelf", "-W", "-d", "-V", str(binary)], text=True)  # noqa: S603, S607
    dependencies = set(re.findall(r"\(NEEDED\).*\[([^\]]+)\]", report))
    versions = set(re.findall(r"\bName: (GLIBC_[^\s]+)", report))
    if "libc.so.6" not in dependencies or not versions:
        sys.exit("Cannot identify the executable's glibc dependencies.")
    if extra := dependencies - _SYSTEM_LIBRARIES:
        sys.exit(f"Non-system shared libraries: {', '.join(sorted(extra))}")
    maximum = tuple(map(int, floor.split(".")))
    for version in sorted(versions):
        name = version.removeprefix("GLIBC_")
        if not re.fullmatch(r"[0-9]+(?:\.[0-9]+)+", name) or tuple(map(int, name.split("."))) > maximum:
            sys.exit(f"{version} exceeds the wheel's glibc {floor} baseline.")


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2])
