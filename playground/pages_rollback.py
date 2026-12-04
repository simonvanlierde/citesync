"""Select a previously deployed Pages artifact and unpack only static files."""

# ruff: noqa: INP001

import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path, PurePosixPath
from typing import Any

type JsonObject = dict[str, Any]

WORKFLOW = ".github/workflows/pages.yml"
LEGACY_RUN = 47236438260
LEGACY_COMMIT = "7749c3345b818845d56987db0d54bfa1a141c451"
LEGACY_ARTIFACT = 15788839564
LEGACY_DIGEST = "sha256:8d17dc5134842ee73d9057e815ff414f39f67c4ecdd891555b1060ffe492e5ca"


def select(run: JsonObject, jobs: list[JsonObject], artifacts: list[JsonObject], repository_id: int) -> int:
    """Return one immutable artifact ID, or refuse to use the run."""
    legacy = run["id"] == LEGACY_RUN
    if (
        run.get("path") != WORKFLOW
        or run.get("event") != "workflow_dispatch"
        or run.get("conclusion") != "success"
        or run["head_repository"]["id"] != repository_id
        or not re.fullmatch(r"[a-f0-9]{40}", run.get("head_sha", ""))
    ):
        msg = "use a successful Pages dispatch from this repository"
        raise ValueError(msg)
    if legacy:
        if run["head_sha"] != LEGACY_COMMIT:
            msg = "the legacy backup must come from its recorded commit"
            raise ValueError(msg)
    elif run.get("head_branch") != "main" or not any(
        job.get("name") == "deploy" and job.get("conclusion") == "success" for job in jobs
    ):
        msg = "use a Pages run that deployed successfully from main"
        raise ValueError(msg)

    matches = [item for item in artifacts if item.get("name") == "github-pages"]
    if len(matches) != 1:
        msg = "expected exactly one github-pages artifact"
        raise ValueError(msg)
    (artifact,) = matches
    source = artifact["workflow_run"]
    artifact_id = artifact["id"]
    if (
        type(artifact_id) is not int
        or artifact_id < 1
        or artifact.get("expired") is not False
        or not re.fullmatch(r"sha256:[a-f0-9]{64}", artifact.get("digest") or "")
        or source["id"] != run["id"]
        or source["head_repository_id"] != repository_id
        or source["head_sha"] != run["head_sha"]
    ):
        msg = "the artifact is expired or does not match the recorded run"
        raise ValueError(msg)
    if legacy and (artifact_id != LEGACY_ARTIFACT or artifact["digest"] != LEGACY_DIGEST):
        msg = "the legacy backup does not match its recorded artifact and digest"
        raise ValueError(msg)
    return artifact_id


def unpack(archive: Path, directory: Path) -> None:
    """Validate all tar members before writing any file."""
    with tarfile.open(archive, "r:") as site:
        entries = {}
        for member in site.getmembers():
            path = PurePosixPath(member.name)
            if (
                path.is_absolute()
                or ".." in path.parts
                or path in entries
                or member.type not in {tarfile.REGTYPE, tarfile.AREGTYPE, tarfile.DIRTYPE}
            ):
                msg = "the Pages artifact contains an invalid entry"
                raise ValueError(msg)
            entries[path] = member
        if not (index := entries.get(PurePosixPath("index.html"))) or not index.isfile():
            msg = "the Pages artifact has no site entry point"
            raise ValueError(msg)
        directory.mkdir()
        site.extractall(directory, entries.values(), filter="data")


def github(path: str) -> JsonObject:
    """Read workflow metadata with the job's read-only token."""
    if (gh := shutil.which("gh")) is None:
        msg = "gh is required to read workflow metadata"
        raise ValueError(msg)
    endpoint = f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"
    return json.loads(subprocess.check_output([gh, "api", endpoint]))  # noqa: S603 - fixed GitHub API command


def find_artifact(run_id: str) -> None:
    """Read the run and its latest attempt, then print the approved artifact ID."""
    if not re.fullmatch(r"[1-9][0-9]{0,19}", run_id):
        msg = "give the numeric ID of a previous Pages run"
        raise ValueError(msg)
    endpoint = f"actions/runs/{run_id}"
    run = github(endpoint)
    if run["id"] != int(run_id):
        msg = "the workflow run does not match the supplied ID"
        raise ValueError(msg)
    jobs = [] if run["id"] == LEGACY_RUN else github(f"{endpoint}/attempts/{run['run_attempt']}/jobs")["jobs"]
    artifacts = github(f"{endpoint}/artifacts?name=github-pages")["artifacts"]
    artifact = select(run, jobs, artifacts, int(os.environ["GITHUB_REPOSITORY_ID"]))
    sys.stdout.write(f"{artifact}\n")


if __name__ == "__main__":
    try:
        match sys.argv[1:]:
            case ["select", run_id]:
                find_artifact(run_id)
            case ["unpack", archive, directory]:
                unpack(Path(archive), Path(directory))
            case _:
                msg = "use select RUN_ID or unpack ARCHIVE DIRECTORY"
                raise SystemExit(msg)
    except (ValueError, KeyError, tarfile.TarError) as error:
        raise SystemExit(str(error)) from error
