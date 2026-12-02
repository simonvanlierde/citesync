"""``citesync lint``: the rules that read one codemeta.json alone, over many files, with no source or config."""

import os
from collections.abc import Iterable, Iterator
from pathlib import Path

from citesync.check import Finding
from citesync.errors import UnreadableError
from citesync.formats import codemeta_rules, detect_version, parse_data, read_text

_WALKED_SYMLINK = "a symlink, not followed in a directory: name it to lint it"


def lint(
    args: Iterable[str], *, explicit: Iterable[str] = (), raw_paths: bool = False
) -> Iterator[tuple[str, list[Finding]]]:
    """(file, findings) for each file in ``args``, and each codemeta.json under a directory there.

    Hidden directories are skipped, and a path named twice is linted once. A directory that
    can't be listed gives an ``unreadable`` finding of its own, so a corpus never looks clean by accident.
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
            findings = [Finding(name, None, "unreadable", problem)] if problem else lint_file(path)
            yield path if raw_paths else name, findings


def _key(path: str, cwd: str) -> str:
    """Match absolute and relative spellings without collapsing ``..`` across a symlink."""
    absolute = os.path.join(cwd, path)  # noqa: PTH118 - no per-file Path object for ordinary names
    return absolute if ".." in absolute and ".." in Path(absolute).parts else os.path.normpath(absolute)


def _files(arg: str) -> Iterator[tuple[str, str | None]]:
    yield from _under(arg) if Path(arg).is_dir() else [(arg, None)]


def _under(top: str) -> Iterator[tuple[str, str | None]]:
    """Each codemeta.json under ``top`` in name order, with what stops it being read, if anything.

    Entry types come from the directory listing, so there is no stat per entry. A symlink isn't followed: it
    could point outside the corpus, and the findings would print that file's keys. It is still reported.
    """
    try:
        with os.scandir(top) as listing:
            entries = sorted(listing, key=lambda e: e.name)
    except OSError as err:
        yield top, f"cannot list: {err.strerror}"
        return
    for entry in entries:
        if entry.name == "codemeta.json" and entry.is_symlink():
            yield Path(entry.path).as_posix(), _WALKED_SYMLINK
        elif entry.name == "codemeta.json" and not entry.is_dir(follow_symlinks=False):
            yield Path(entry.path).as_posix(), None  # lint_file reports a FIFO or device as not a regular file
        elif entry.is_dir(follow_symlinks=False) and not entry.name.startswith("."):
            yield from _under(entry.path)


def shown(path: str) -> str:
    r"""``path`` as printable UTF-8: a byte the file system name doesn't decode becomes ``\xNN``."""
    return os.fsencode(path).decode(errors="backslashreplace")


def lint_file(path: str) -> list[Finding]:
    """The findings for the codemeta.json at ``path``, read as CodeMeta whatever its name.

    A file that can't be read, parsed or used gives one ``unreadable`` finding instead.
    """
    name = shown(path)
    try:
        data = parse_data(read_text(Path(path), name), Path("codemeta.json"), name)  # the name picks the JSON parser
        found = codemeta_rules(data, detect_version("codemeta", data, name) or "", name)
    except UnreadableError as err:
        return [Finding(err.path, None, "unreadable", err.message, err.line, err.column)]
    return [Finding(name, key, rule, message) for key, rule, message in found]
