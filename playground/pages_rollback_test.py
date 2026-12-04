"""Exercise the Pages provenance check without GitHub or deployment."""

# ruff: noqa: INP001, PT009, PT027  # The workflow runs this with the standard library only.

import io
import tarfile
import tempfile
import unittest
from pathlib import Path

from pages_rollback import (
    LEGACY_ARTIFACT,
    LEGACY_COMMIT,
    LEGACY_DIGEST,
    LEGACY_RUN,
    WORKFLOW,
    JsonObject,
    select,
    unpack,
)


def metadata(
    run_id: int = 1234,
    commit: str = "1" * 40,
    artifact_id: int = 5678,
    digest: str = "sha256:" + "2" * 64,
) -> tuple[JsonObject, JsonObject]:
    """Make a successful Pages run with one matching artifact."""
    run = {
        "id": run_id,
        "head_sha": commit,
        "path": WORKFLOW,
        "event": "workflow_dispatch",
        "conclusion": "success",
        "head_repository": {"id": 42},
        "head_branch": "main",
    }
    artifact = {
        "id": artifact_id,
        "name": "github-pages",
        "expired": False,
        "digest": digest,
        "workflow_run": {"id": run_id, "head_sha": commit, "head_repository_id": 42},
    }
    return run, artifact


class PagesRollbackTest(unittest.TestCase):
    """Check that the restore job accepts only approved static sites."""

    def test_only_pages_deployments_from_main(self) -> None:
        """Reject previews and incomplete, failed or mismatched deployments."""
        jobs = [{"name": "deploy", "conclusion": "success"}]
        run, artifact = metadata()
        self.assertEqual(select(run, jobs, [artifact], 42), 5678)
        for override in [
            {"head_branch": "preview"},
            {"path": ".github/workflows/test.yml"},
            {"event": "pull_request"},
            {"conclusion": "failure"},
            {"head_repository": {"id": 99}},
        ]:
            with self.subTest(override=override), self.assertRaises(ValueError):
                select(run | override, jobs, [artifact], 42)
        with self.assertRaises(ValueError):
            select(run, [{"name": "deploy", "conclusion": "skipped"}], [artifact], 42)
        with self.assertRaises(ValueError):
            select(run, jobs, [artifact | {"expired": True}], 42)

    def test_legacy_requires_recorded_artifact_and_digest(self) -> None:
        """Accept exactly the pinned migration backup."""
        run, artifact = metadata(LEGACY_RUN, LEGACY_COMMIT, LEGACY_ARTIFACT, LEGACY_DIGEST)
        run["head_branch"] = "preview"
        self.assertEqual(select(run, [], [artifact], 42), LEGACY_ARTIFACT)
        with self.assertRaises(ValueError):
            select(run, [], [artifact | {"id": 999}], 42)

    def test_only_regular_static_files_are_unpacked(self) -> None:
        """Reject special files before creating the destination."""
        for kind in (tarfile.REGTYPE, tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.FIFOTYPE):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                archive = root / "site.tar"
                with tarfile.open(archive, "w") as site:
                    index = tarfile.TarInfo("./index.html")
                    index.size = 2
                    site.addfile(index, io.BytesIO(b"ok"))
                    entry = tarfile.TarInfo("sample")
                    entry.type = kind
                    entry.linkname = "index.html"
                    site.addfile(entry)
                if kind == tarfile.REGTYPE:
                    unpack(archive, root / "site")
                    self.assertEqual((root / "site/index.html").read_bytes(), b"ok")
                else:
                    with self.assertRaises(ValueError):
                        unpack(archive, root / "site")
                    self.assertFalse((root / "site").exists())
