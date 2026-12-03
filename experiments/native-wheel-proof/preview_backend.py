"""Use the normal backend unless the proof supplies an already built candidate wheel."""

# ruff: noqa: INP001

import os
import shutil
from pathlib import Path

# uv installs the backend in its isolated build environment.
from uv_build import build_editable, build_sdist  # ty: ignore[import-not-found]
from uv_build import build_wheel as _build_wheel  # ty: ignore[import-not-found]

__all__ = ["build_editable", "build_sdist", "build_wheel"]


def build_wheel(wheel_directory: str, config_settings=None, metadata_directory=None) -> str:  # noqa: ANN001
    """Give the Git hook installer the same wheel as the candidate package index."""
    if not (candidate := os.environ.get("CITESYNC_PREVIEW_WHEEL")):
        return _build_wheel(wheel_directory, config_settings, metadata_directory)
    wheel = Path(candidate)
    shutil.copyfile(wheel, Path(wheel_directory) / wheel.name)
    return wheel.name
