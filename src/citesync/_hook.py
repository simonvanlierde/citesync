"""Run the released wheel for the hook revision when uv is available."""

import os
import shutil
import subprocess
import sys
from importlib.metadata import version
from typing import NoReturn


def entry() -> NoReturn:
    """Use the hook's own CiteSync version rather than the newest PyPI release."""
    if os.environ.get("CITESYNC_ENGINE") != "python" and (uv := shutil.which("uv")):
        package = f"citesync=={version('citesync')}"
        try:
            process = subprocess.Popen([uv, "tool", "run", "--from", package, "citesync", *sys.argv[1:]])  # noqa: S603
        except OSError:
            pass  # The command did not start, so Python can still run safely.
        else:
            with process:
                raise SystemExit(process.wait())
    from citesync.cli import entry as python_entry  # noqa: PLC0415 - load the reference only on fallback

    python_entry()
