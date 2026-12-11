"""The shared template keeps the repository's guide sources and Pages policy."""

import importlib
import re
from pathlib import Path
from typing import TYPE_CHECKING

import pytest

if TYPE_CHECKING:
    from types import ModuleType

ROOT = Path(__file__).resolve().parent.parent


@pytest.fixture
def docs(monkeypatch: pytest.MonkeyPatch, tmp_path: Path):
    monkeypatch.syspath_prepend(str(ROOT / "playground"))
    builder = importlib.import_module("build_docs")
    monkeypatch.setattr(builder, "SOURCE", tmp_path / "docs")
    return builder


def test_staged_guides_preserve_repository_links_and_legacy_anchors(docs: ModuleType, tmp_path: Path):
    docs.prepare()
    root = tmp_path / "docs"
    home = (root / "README.md").read_text(encoding="utf-8")
    assert "[Playground guide](playground.md)" in home
    assert "(repository.md#pre-commit-hook)" in home
    assert (root / "reference/tests/fixtures/README/index.md").exists()
    assert (root / "files/playground/og.png").is_file()
    assert "img.shields.io" not in (root / "repository.md").read_text(encoding="utf-8")
    changelog = (root / "changelog.md").read_text(encoding="utf-8")
    released = re.search(r"^## \[0\.7\.0\] - (\S+)", (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), re.MULTILINE)
    assert released
    assert f"{{#070---{released[1]}}}" in changelog
    assert "{#added-1}" in changelog
    assert "Edit that file, not this one" not in (root / "rules.md").read_text(encoding="utf-8")
    assert "blob/main/docs/og-card.html" in (root / "playground.md").read_text(encoding="utf-8")
    roadmap = (root / "roadmap.md").read_text(encoding="utf-8")
    assert "## Current release\n" in roadmap
    assert "## Path to v1.0\n" in roadmap


def test_staging_rejects_missing_links_and_raw_html(docs: ModuleType, monkeypatch: pytest.MonkeyPatch, tmp_path: Path):
    monkeypatch.setattr(docs, "ROOT", tmp_path)
    guide = tmp_path / "guide.md"
    guide.write_text("# Guide\n\n[Missing](missing.md)\n", encoding="utf-8")
    with pytest.raises(ValueError, match=r"missing file missing\.md"):
        docs._stage_guide(guide, Path("guide.md"))  # noqa: SLF001
    guide.write_text("# Guide\n\n<script>blocked()</script>\n", encoding="utf-8")
    with pytest.raises(ValueError, match="raw HTML"):
        docs._stage_guide(guide, Path("guide.md"))  # noqa: SLF001


def test_staging_strips_multiline_comments_and_rejects_html_between_comments(
    docs: ModuleType, monkeypatch: pytest.MonkeyPatch, tmp_path: Path
):
    monkeypatch.setattr(docs, "ROOT", tmp_path)
    guide = tmp_path / "guide.md"
    guide.write_text("# Guide\n\n<!-- Internal\neditorial notes -->\n\nPublic text.\n", encoding="utf-8")
    docs._stage_guide(guide, Path("guide.md"))  # noqa: SLF001
    staged = (tmp_path / "docs/guide.md").read_text(encoding="utf-8")
    assert "Public text." in staged
    assert "editorial notes" not in staged
    guide.write_text("# Guide\n\n<!-- A --><aside>Unexpected</aside><!-- B -->\n", encoding="utf-8")
    with pytest.raises(ValueError, match="raw HTML"):
        docs._stage_guide(guide, Path("guide.md"))  # noqa: SLF001


def test_policy_pins_inline_scripts_and_preserves_canonical_links(docs: ModuleType, tmp_path: Path):
    site = tmp_path / "site/docs/config"
    site.mkdir(parents=True)
    (tmp_path / "playground").mkdir()
    (tmp_path / "playground/footer.html").write_text("citesync {version}", encoding="utf-8")
    (tmp_path / "crates/cli").mkdir(parents=True)
    (tmp_path / "crates/cli/Cargo.toml").write_text('[package]\nversion = "0.7.0"\n', encoding="utf-8")
    html = (
        '<body><meta charset="utf-8">'
        '<link rel="canonical" href="https://simonvanlierde.com/citesync/docs/config/">'
        '<a href="https://simonvanlierde.com/citesync/">Playground</a>'
        '<SCRIPT>first()</SCRIPT><script src="bundle.js"></script><script type="application/json">{}</script>'
        "CITESYNC_COLOPHON</body>"
    )
    page = site / "index.html"
    page.write_text(html, encoding="utf-8")
    policy = importlib.import_module("docs_policy")
    pinned = tmp_path / "playground/docs-script-hashes.txt"
    pinned.write_text("", encoding="utf-8")
    with pytest.raises(ValueError, match="Review changes to docs scripts"):
        docs.secure_docs(site.parent, tmp_path)
    page.write_text(html, encoding="utf-8")
    (digest,) = policy.script_hashes(html)
    pinned.write_text(digest + "\n", encoding="utf-8")
    docs.secure_docs(site.parent, tmp_path)
    output = page.read_text(encoding="utf-8")
    assert f"'{digest}'" in output
    assert output.index("Content-Security-Policy") < output.index("<SCRIPT>")
    assert 'href="https://simonvanlierde.com/citesync/docs/config/"' in output
    assert '<a href="../../">Playground</a>' in output
    assert "citesync 0.7.0" in output
    assert "unsafe-inline" not in output


def test_policy_keeps_old_roadmap_heading_anchors(docs: ModuleType, tmp_path: Path):
    roadmap = tmp_path / "site/docs/roadmap"
    roadmap.mkdir(parents=True)
    (tmp_path / "playground").mkdir()
    (tmp_path / "playground/footer.html").write_text("citesync {version}", encoding="utf-8")
    (tmp_path / "playground/docs-script-hashes.txt").write_text("", encoding="utf-8")
    (tmp_path / "crates/cli").mkdir(parents=True)
    (tmp_path / "crates/cli/Cargo.toml").write_text('[package]\nversion = "0.7.0"\n', encoding="utf-8")
    page = roadmap / "index.html"
    page.write_text(
        '<meta charset="utf-8"><h2 id="current-release">Current release</h2>'
        '<h2 id="path-to-v10">Path to v1.0</h2><h2 id="design-boundaries">Design boundaries</h2>',
        encoding="utf-8",
    )
    docs.secure_docs(roadmap.parent, tmp_path)
    output = page.read_text(encoding="utf-8")
    for anchor in ("before-06", "where-citesync-is-now-v080", "where-citesync-is-now-v090", "after-06", "next"):
        assert f'<span id="{anchor}"></span>' in output
    assert 'id="not-planned"></span><h2 id="design-boundaries">' in output


def test_policy_keeps_the_published_changelog_anchor(docs: ModuleType, tmp_path: Path):
    changelog = tmp_path / "site/docs/changelog"
    changelog.mkdir(parents=True)
    (tmp_path / "playground").mkdir()
    (tmp_path / "playground/footer.html").write_text("citesync {version}", encoding="utf-8")
    (tmp_path / "playground/docs-script-hashes.txt").write_text("", encoding="utf-8")
    (tmp_path / "crates/cli").mkdir(parents=True)
    (tmp_path / "crates/cli/Cargo.toml").write_text('[package]\nversion = "0.7.0"\n', encoding="utf-8")
    page = changelog / "index.html"
    page.write_text('<meta charset="utf-8"><h2 id="070---2026-11-30">[0.7.0] - 2026-11-30</h2>', encoding="utf-8")
    docs.secure_docs(changelog.parent, tmp_path)
    assert '<span id="070---2026-11-20"></span><h2 id="070---2026-11-30">' in page.read_text(encoding="utf-8")
