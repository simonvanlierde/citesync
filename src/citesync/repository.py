"""Repository operations for a checkout or an explicit set of files."""

from __future__ import annotations

import io
import json
import os
from dataclasses import replace
from pathlib import Path, PurePosixPath, PureWindowsPath
from typing import TYPE_CHECKING, Any

from citesync.errors import CheckError

if TYPE_CHECKING:
    from citesync.check import Finding
    from citesync.config import Config
    from citesync.formats import Doc

# The parser can list output formats without importing the exporters.
EXPORT_FORMATS = ("bibtex", "csl-json", "apa", "jsonld", "datacite", "ris", "endnote")
CITATION_FILES = ("cff", "codemeta", "zenodo")
MAX_INPUT_FILES = 64
MAX_CONFIG_PATHS = 50
MAX_OUTPUT_BYTES = 1_000_000
_MAX_DEPTH = 128  # Keep private directory cleanup below Python's recursion limit.


def target(root: Path, path: str) -> str:
    """The repo-relative file an edit to ``path`` lands in: a symlinked manifest's target, as the diff names it."""
    return _resolved_target(root.resolve(), path)


def _resolved_target(root: Path, path: str) -> str:
    file = (root / path).resolve()
    if not file.is_relative_to(root):
        msg = f"{path}: resolves outside the repo root, so write won't write it"
        raise CheckError(msg)
    return file.relative_to(root).as_posix()


def patch(root: Path, texts: dict[str, str], *, max_bytes: int | None = None) -> str:
    """The unified diff from each file to its new text, with git's ``a/`` and ``b/`` prefixes.

    A file write would create is diffed from ``/dev/null``, as git shows a new file.
    """
    import difflib  # noqa: PLC0415

    if not texts:
        return ""
    root = root.resolve()
    targets: dict[str, str] = {}
    for rel, new in texts.items():
        targets.setdefault(_resolved_target(root, rel), new)
    chunks = []
    size = 0
    for path, new in targets.items():
        file = root / path
        exists = file.exists()
        # A patch line ends at LF, not at an embedded Unicode separator or a bare CR.
        old_lines = io.StringIO(file.read_bytes().decode("utf-8"), newline="\n").readlines() if exists else []
        new_lines = io.StringIO(new, newline="\n").readlines()
        before = _patch_name(f"a/{path}") if exists else "/dev/null"
        after = _patch_name(f"b/{path}")
        for raw_line in difflib.unified_diff(old_lines, new_lines, before, after):
            line = raw_line if raw_line.endswith("\n") else f"{raw_line}\n\\ No newline at end of file\n"
            if max_bytes is not None:
                size += len(line.encode("utf-8"))
                if size > max_bytes:
                    msg = f"diff output exceeds {max_bytes:,} bytes; run citesync locally"
                    raise CheckError(msg)
            chunks.append(line)
    return "".join(chunks)


def _patch_name(path: str) -> str:
    """Keep tabs and other non-printing bytes out of Git patch headers."""
    if path.isprintable() and '"' not in path and "\\" not in path:
        return path
    escaped = {ord('"'): r"\"", ord("\\"): r"\\"}
    encoded = "".join(
        escaped.get(byte, chr(byte) if 32 <= byte < 127 else f"\\{byte:03o}") for byte in os.fsencode(path)
    )
    return f'"{encoded}"'


def export(root: Path, config: Config, fmt: str) -> tuple[str, list[str]]:
    """The source's citation rendered in ``fmt`` and notes about what was left out."""
    from citesync.check import dataset_codemeta_path, read_docs, software_docs  # noqa: PLC0415
    from citesync.export import record, render  # noqa: PLC0415
    from citesync.mapping import load_mapping  # noqa: PLC0415
    from citesync.write import citation_file, merged, skipped_notes, union  # noqa: PLC0415

    mapping = load_mapping()
    if fmt == "cff":  # built as init builds it, so it needs no CITATION.cff to read
        source, left_out = merged(root, config, mapping)
        text, skipped = citation_file(fmt, root, config, source, mapping)
        notes = skipped_notes(skipped) + left_out
    else:
        docs, read = read_docs(root, config, mapping)
        docs = software_docs(docs, dataset_codemeta_path(root, config))
        if not docs[0].readable:
            bad = next(f for f in read if f.file == docs[0].path and f.rule == "unreadable")
            msg = f"{bad.where}: {bad.message}"
            raise CheckError(msg)
        if fmt in CITATION_FILES:
            text, skipped = citation_file(fmt, root, config, replace(docs[0], record=union(docs, config)), mapping)
            notes = skipped_notes(skipped)
        else:
            text, notes = render(fmt, record(docs))
    return text, notes


def write_findings(findings: list[Finding], config: Config, skipped: dict[tuple[str, str], str]) -> list[Finding]:
    """Add write's advice to the findings that remain after an edit."""
    from citesync.write import advice  # noqa: PLC0415

    return [
        f if f.severity == "info" else replace(f, message=f"{f.message} ({advice(f, config, skipped)})")
        for f in findings
    ]


def init_data(skipped: dict[str, str], splits: list[tuple[str, str, str]], notes: list[str]) -> dict[str, Any]:
    """The fields and names a caller should review after init."""
    return {
        "written": "CITATION.cff",
        "skipped": [{"term": term, "reason": why} for term, why in skipped.items()],
        "name_splits": [{"name": n, "given": g, "family": f} for n, g, f in splits],
        "notes": notes,
    }


def _relative_path(name: str) -> bool:
    path = PurePosixPath(name)
    return (
        name == path.as_posix()
        and 0 < len(path.parts) <= _MAX_DEPTH
        and not path.is_absolute()
        and "\\" not in name
        and "\0" not in name
        and not PureWindowsPath(name).drive
        and not any(part == ".." or part.casefold() == ".git" for part in path.parts)
    )


def _stage(root: Path, files: dict[str, str]) -> None:
    for name in files:
        if not _relative_path(name):
            msg = f"files must use repo-relative paths with at most {_MAX_DEPTH} segments and no .git or .."
            raise CheckError(msg)
        if any(parent.as_posix() in files for parent in PurePosixPath(name).parents):
            msg = "a supplied path is both a file and a directory"
            raise CheckError(msg)
    try:
        for name, text in files.items():
            destination = root / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_text(text, encoding="utf-8", newline="")
    except (OSError, UnicodeError) as err:
        msg = "a supplied path or file cannot be stored as UTF-8"
        raise CheckError(msg) from err


def _validate_config(config: Config) -> None:
    paths = (config.source, config.dataset_codemeta, *(config.files or ()), *(config.manifests or ()), *config.exports)
    if not all(
        _relative_path(path)
        for path in (*paths, *(name for name, _ in (*config.required_fields, *config.fill_missing)))
        if path is not None
    ):
        msg = "config paths must stay inside the supplied repository and not refer to .git"
        raise CheckError(msg)


def run(operation: str, payload: dict[str, Any]) -> dict[str, Any]:
    """Run a repository operation against explicit files, never against a user's checkout.

    ``files`` maps repo-relative paths to contents. ``source``, ``dataset_codemeta`` and
    ``dataset_license`` override project config. ``tags`` supplies the repo's tag names for check.
    ``report_format="sarif"`` adds a SARIF report to check or write.
    Write and init return edited files and a patch without modifying the inputs.
    """
    from tempfile import TemporaryDirectory  # noqa: PLC0415

    from citesync.config import load_config  # noqa: PLC0415

    files = payload.get("files")
    if not isinstance(files, dict) or not all(
        isinstance(name, str) and isinstance(text, str) for name, text in files.items()
    ):
        msg = "files must be an object mapping repo-relative paths to UTF-8 text"
        raise CheckError(msg)
    if len(files) > MAX_INPUT_FILES:
        msg = f"supply at most {MAX_INPUT_FILES} files, or run citesync locally"
        raise CheckError(msg)
    overrides = {key: payload.get(key) for key in ("source", "dataset_codemeta", "dataset_license")}
    tags = payload.get("tags", [])
    if not all(value is None or isinstance(value, str) for value in overrides.values()):
        msg = "source, dataset_codemeta and dataset_license must be strings"
        raise CheckError(msg)
    if not isinstance(tags, list) or not all(isinstance(tag, str) for tag in tags):
        msg = "tags must be an array of strings"
        raise CheckError(msg)
    report_format = payload.get("report_format", "json")
    if report_format not in ("json", "sarif"):
        msg = "report_format must be json or sarif"
        raise CheckError(msg)
    with TemporaryDirectory(prefix="citesync-repo-") as directory:
        root = Path(directory)
        _stage(root, files)
        try:
            config = load_config(root, path_limit=MAX_CONFIG_PATHS, **overrides)
            _validate_config(config)
            result = _operate(operation, root, config, tags, payload.get("format"), sarif=report_format == "sarif")
            _check_output_size(result)
        except CheckError as err:
            if str(root) in str(err):
                raise CheckError(str(err).replace(str(root), ".")) from None
            raise
    return result


def _check_output_size(result: dict[str, Any]) -> None:
    size = 0
    for chunk in json.JSONEncoder().iterencode(result):
        size += len(chunk)  # The HTTP encoder uses ASCII escapes for non-ASCII text.
        if size > MAX_OUTPUT_BYTES:
            msg = f"result output exceeds {MAX_OUTPUT_BYTES:,} bytes; run citesync locally"
            raise CheckError(msg)


def _operate(
    operation: str, root: Path, config: Config, tags: list[str], fmt: object, *, sarif: bool
) -> dict[str, Any]:
    from citesync.check import check  # noqa: PLC0415
    from citesync.cli import output_data  # noqa: PLC0415
    from citesync.config import as_dict, render  # noqa: PLC0415
    from citesync.write import init  # noqa: PLC0415

    if operation == "check":
        return _report(*check(root, config, tags=tags), sarif=sarif)
    if operation == "write":
        return _preview_write(root, config, tags, sarif=sarif)
    if operation == "init":
        text, skipped, splits, notes = init(root, config, dry_run=True)
        files = {"CITATION.cff": text}
        return output_data(
            **init_data(skipped, splits, notes), files=files, diff=patch(root, files, max_bytes=MAX_OUTPUT_BYTES)
        )
    if operation == "config":
        return output_data(root=".", origin=config.origin, config=as_dict(config), text=render(config))
    if operation == "export":
        if not isinstance(fmt, str) or fmt not in (*EXPORT_FORMATS, *CITATION_FILES):
            msg = f"format must be one of {', '.join((*EXPORT_FORMATS, *CITATION_FILES))}"
            raise CheckError(msg)
        text, notes = export(root, config, fmt)
        return {"format": fmt, "text": text, "notes": notes}
    msg = "unknown repository operation"
    raise CheckError(msg)


def _report(
    findings: list[Finding], count: int, unused: list[str], *, sarif: bool, **changes: object
) -> dict[str, Any]:
    from citesync.cli import _sarif, report_data  # noqa: PLC0415

    result = report_data(findings, count, **changes)
    if unused:
        result["unused_ignores"] = unused
    if sarif:
        result["sarif"] = _sarif([f for f in findings if f.severity != "info"], "")
    return result


def _preview_write(root: Path, config: Config, tags: list[str], *, sarif: bool) -> dict[str, Any]:
    from citesync.check import check  # noqa: PLC0415
    from citesync.write import write  # noqa: PLC0415

    parsed: dict[str, Doc] = {}
    files, skipped, unreadable, fixed = write(root, config, dry_run=True, parsed=parsed, output_limit=MAX_OUTPUT_BYTES)
    diff = patch(root, files, max_bytes=MAX_OUTPUT_BYTES)
    # The patch compares the original files. The write report checks the edited copy.
    _stage(root, files)
    cargo_changed = any(PurePosixPath(path).name == "Cargo.toml" for path in files)
    # Cargo members can inherit changed metadata, and adding .zenodo.json changes CFF findings.
    unchanged = {
        path: doc
        for path, doc in parsed.items()
        if path not in files
        and not (doc.format == "cargo" and cargo_changed)
        and not (
            PurePosixPath(path).name == "CITATION.cff"
            and PurePosixPath(path).with_name(".zenodo.json").as_posix() in files
        )
    }
    findings, count, unused = check(root, config, tags=tags, parsed=unchanged)
    return _report(
        write_findings(findings, config, skipped),
        count,
        unused,
        sarif=sarif,
        written_files=list(files),
        fixed=len(fixed),
        files=files,
        diff=diff,
        skipped=[{"file": name, "term": term, "reason": reason} for (name, term), reason in sorted(skipped.items())],
        unreadable=[f.as_dict() for f in sorted(unreadable, key=lambda f: f.sort_key())],
        fixed_findings=[f.as_dict() for f in sorted(fixed, key=lambda f: f.sort_key())],
    )
