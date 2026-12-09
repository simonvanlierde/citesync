"""Install the citesync wheel from PyPI for the hooks in .pre-commit-hooks.yaml.

pre-commit and prek install a `language: python` hook repository as a package. This
placeholder installs nothing itself: it requires the wheel built from the same commit,
so the hook revision selects the executable. The version comes from the CLI crate.
"""

import re
from pathlib import Path

from setuptools import setup  # ty: ignore[import-not-found]  # only in the build environment

# Hook environments may run Python 3.9, which has no tomllib.
CARGO = (Path(__file__).parent / "crates/cli/Cargo.toml").read_text(encoding="utf-8")
VERSION = re.findall(r'^version = "([^"]+)"$', CARGO, re.MULTILINE)[0]

setup(
    name="citesync-pre-commit-hooks",
    version="0.0.0",
    # A Cargo pre-release such as 0.11.0-alpha.1 normalises to the wheel's 0.11.0a1.
    install_requires=[f"citesync=={VERSION}"],
    packages=[],
    py_modules=[],
)
