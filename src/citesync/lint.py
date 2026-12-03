"""``citesync lint``: the rules that read one metadata file alone, over many files, with no source or config."""

import os
from collections.abc import Iterable, Iterator
from pathlib import Path

from citesync.check import Finding
from citesync.errors import UnreadableError
from citesync.formats import (
    FORMAT_OF,
    IMPORTS,
    MAX_IMPORT_BYTES,
    codemeta_rules,
    detect_version,
    parse_data,
    read_standalone_text,
    read_text,
)
from citesync.mapping import load_mapping

_WALK_NAMES = FORMAT_OF.keys() | {"dataset.codemeta.json"}
_CODEMETA = Path("codemeta.json")

_WALKED_SYMLINK = "a symlink, not followed in a directory"
_SYMLINK_HINT = "Name the symlink explicitly to lint it."


def lint(
    args: Iterable[str], *, explicit: Iterable[str] = (), raw_paths: bool = False
) -> Iterator[tuple[str, list[Finding]]]:
    """(file, findings) for each file in ``args`` and each known metadata filename under a directory there.

    Directory walks skip hidden directories, ``node_modules`` and Python virtual environments.
    A path named twice is linted once.
    A directory that can't be listed gives an ``unreadable`` finding, so a corpus never looks clean by accident.
    Symlinks in ``explicit``, the command-line subset of ``args``, are opened only when reached as operands.
    With ``raw_paths``, the outer file name retains the file-system spelling for code scanning.
    """
    cwd = str(Path.cwd())
    explicit_keys = {_key(arg, cwd) for arg in explicit}
    seen = set()
    for arg in args:
        for path, problem in _files(arg):
            key = _key(path, cwd)
            if key in seen or (problem == _WALKED_SYMLINK and key in explicit_keys):
                continue
            seen.add(key)
            name = shown(path)
            hint = _SYMLINK_HINT if problem == _WALKED_SYMLINK else None
            findings = [Finding(name, None, "unreadable", problem, hint=hint)] if problem else lint_file(path)
            yield path if raw_paths else name, findings


def _key(path: str, cwd: str) -> str:
    """Match absolute and relative spellings without collapsing ``..`` across a symlink."""
    absolute = os.path.join(cwd, path)  # noqa: PTH118 - no per-file Path object for ordinary names
    if "\0" in absolute:  # an invalid list entry still gets its own unreadable finding
        return absolute
    if ".." not in absolute or ".." not in Path(absolute).parts:
        return os.path.normpath(absolute)
    # Resolve the directory, so `..` follows symlinks as the OS does, but keep a final symlink unresolved.
    head, name = os.path.split(absolute)
    return os.path.realpath(absolute) if name == ".." else os.path.join(os.path.realpath(head), name)  # noqa: PTH118


def scan_path(file: str, cwd: Path, top: Path, *, absolute_external: bool) -> str:
    """Locate a scan artifact without replacing a symlink with its target."""
    try:
        path = Path(_key(file, str(cwd)))
    except (OSError, ValueError):
        return file
    if path.is_relative_to(top):
        return path.relative_to(top).as_posix()
    return path.as_posix() if absolute_external else file


def _files(arg: str) -> Iterator[tuple[str, str | None]]:
    try:
        directory = Path(arg).is_dir()
    except OSError:  # Python 3.13 can raise for paths the current user cannot traverse
        directory = False
    yield from _under(arg) if directory else [(arg, None)]


def _under(top: str) -> Iterator[tuple[str, str | None]]:
    """Each known metadata filename under ``top`` in name order, with what stops it being read, if anything.

    Entry types come from the directory listing, so there is no stat per entry. A symlink isn't followed: it
    could point outside the corpus, and the findings would print that file's keys. It is still reported.
    """
    try:
        with os.scandir(top) as listing:
            entries = sorted(listing, key=lambda e: e.name)
    except OSError as err:
        yield top, f"cannot list: {err.strerror}"
        return
    if any(
        entry.name == "pyvenv.cfg" and (entry.is_symlink() or entry.is_file(follow_symlinks=False)) for entry in entries
    ):
        return
    for entry in entries:
        if entry.name in _WALK_NAMES and not entry.is_dir(follow_symlinks=False):
            problem = _WALKED_SYMLINK if entry.is_symlink() else None
            yield Path(entry.path).as_posix(), problem
        elif entry.name != "node_modules" and not entry.name.startswith(".") and entry.is_dir(follow_symlinks=False):
            yield from _under(entry.path)


def shown(path: str) -> str:
    r"""``path`` with slash separators and undecodable bytes written as ``\xNN``."""
    return os.fsencode(path.replace(os.sep, "/")).decode(errors="backslashreplace")


def lint_file(path: str) -> list[Finding]:
    """The findings for the metadata at ``path``, read as CodeMeta if its name is unrecognized.

    A file that can't be read, parsed or used gives one ``unreadable`` finding instead.
    """
    file, name = Path(path), shown(path)
    try:
        return lint_text(read_text(file, name, size_limited=file.name in IMPORTS), name, filename=file.name)
    except UnreadableError as err:
        return [Finding(err.path, None, "unreadable", err.message, err.line, err.column)]


def lint_text(text: str, name: str, *, filename: str | None = None, file_input: bool = True) -> list[Finding]:
    """The findings for metadata ``text``, named ``name`` in them, for callers that hold no file.

    When ``filename`` is omitted, the format is inferred from ``name``'s basename if recognised,
    or CodeMeta otherwise. Line endings follow the file reader unless ``file_input=False`` keeps
    the existing URL and raw POST diagnostics. Text that can't be parsed gives an unreadable finding.
    """
    target = filename or Path(name).name or "codemeta.json"
    fmt = FORMAT_OF.get(target, "codemeta")
    try:
        if target in IMPORTS and len(text.encode("utf-8")) > MAX_IMPORT_BYTES:
            return [Finding(name, None, "unreadable", "use a metadata file smaller than 1 MB")]
        if file_input:
            text = text.replace("\r\n", "\n").replace("\r", "\n")
        if fmt == "codemeta":
            # The vocabulary rules don't need to extract a record with the field mapping.
            data = parse_data(text, _CODEMETA, name)
            found = codemeta_rules(data, detect_version("codemeta", data, name, schema_fallback=True) or "", name)
        else:
            doc = read_standalone_text(text, target, name, load_mapping(), fmt=fmt)
            found = (*doc.file_rules, *((term, "metadata-omitted", message) for term, message in doc.import_notes))
    except UnreadableError as err:
        return [Finding(err.path, None, "unreadable", err.message, err.line, err.column)]
    except UnicodeEncodeError:
        return [Finding(name, None, "unreadable", "contains an invalid Unicode escape")]
    return [Finding(name, key, rule, message) for key, rule, message in found]
