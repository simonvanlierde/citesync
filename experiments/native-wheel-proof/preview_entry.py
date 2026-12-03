"""Run the bundled Rust executable for commands it can match."""

# ruff: noqa: INP001

import os
import subprocess
import sys
from pathlib import Path
from typing import NoReturn


def entry() -> NoReturn:
    """Run the candidate reader or writer, falling back only before Rust starts the operation."""
    args = sys.argv[1:]
    if os.environ.get("CITESYNC_ENGINE") != "python" and args in (["check"], ["write"]):
        binary = Path(__file__).with_name("citesync-rust.exe" if os.name == "nt" else "citesync-rust")
        try:
            proc = subprocess.run([binary, "--candidate", *args], check=False)  # noqa: S603
        except OSError:
            pass  # The executable did not start, so Python can still run safely.
        else:
            if proc.returncode != 78:  # The candidate returns 78 only before entering check or write.
                raise SystemExit(proc.returncode)
    if os.environ.get("CITESYNC_PREVIEW_TRACE") == "1" and sys.stderr is not None:
        sys.stderr.write("citesync preview: python\n")
    from citesync.cli import entry as python_entry  # noqa: PLC0415 - load the reference only on fallback

    python_entry()
