"""The docs that list the compared fields name every one of them."""

from importlib.metadata import version
from pathlib import Path

import pytest

from citesync.mapping import TERMS

DOCS = Path(__file__).parent.parent / "docs"
FIELD_LISTS = ["config.md"]


@pytest.mark.parametrize("name", FIELD_LISTS)
@pytest.mark.parametrize("term", TERMS)
def test_field_list_names_every_term(name: str, term: str) -> None:
    assert f"`{term}`" in (DOCS / name).read_text(encoding="utf-8")


@pytest.mark.parametrize(
    ("name", "pin"),
    [
        ("README.md", "rev: v{version}\n"),
        ("docs/output.md", '"name": "citesync", "version": "{version}"'),
        ("playground/index.html", "rev: v{version}\n"),
        ("playground/index.html", "uvx --from citesync=={version} citesync check"),
    ],
)
def test_examples_pin_the_project_version(name: str, pin: str) -> None:
    assert pin.format(version=version("citesync")) in (DOCS.parent / name).read_text(encoding="utf-8")


@pytest.mark.parametrize("name", ["docs/output.md", "playground/index.html"])
def test_release_checklist_names_files_with_version_pins(name: str) -> None:
    checklist = (DOCS.parent / ".github/CONTRIBUTING.md").read_text(encoding="utf-8")
    assert f"`{name}`" in checklist.split("## Make a release", 1)[1]
