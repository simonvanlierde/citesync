"""Command line: ``citesync check|lint|write|init|config|rules|explain``.

Exit codes: 0 when the files agree (after ``write``, once it has written), 1 on any error
finding (that ``write`` may not fix), 2 on a usage error, 3 when citesync couldn't run, 130 after
Ctrl-C, 141 when the reader closed the output early. ``write --diff`` exits 1 when it would change
a file or can't read one, as ``ruff format --diff`` does. ``write`` then wrote nothing, unless moving a
written file into place failed: files moved before it stay written.
"""

from __future__ import annotations

import argparse
import errno
import io
import json
import os
import re
import stat
import sys
from dataclasses import replace
from itertools import pairwise
from pathlib import Path
from typing import TYPE_CHECKING, Any, NoReturn

from citesync.check import Finding, check
from citesync.config import Config, as_dict, find_root, git_top, load_config, render
from citesync.errors import CheckError, did_you_mean
from citesync.rules import DOCS_URL, RULES, explain, url

if TYPE_CHECKING:
    from citesync.cite_sources import Identifier

JSON_SCHEMA_VERSION = 1
EXIT_COULD_NOT_RUN = 3
EXIT_INTERRUPTED = 130
EXIT_CLOSED_PIPE = 141  # 128 + SIGPIPE
# the keys of citesync.export._WRITERS, spelled out so the parser needs no import of that module
_EXPORT_FORMATS = ("bibtex", "csl-json", "apa", "jsonld", "datacite", "ris", "endnote")
_RULES_FORMATS = ("text", "json")
_REPORT_FORMATS = (*_RULES_FORMATS, "github", "sarif")
_LINT_FORMATS = (*_REPORT_FORMATS, "jsonl")
# GitHub code scanning shows the top 5,000 results of a SARIF run by severity, and refuses a run over 25,000
_SARIF_SHOWN, _SARIF_LIMIT = 5_000, 25_000
_CITATION_FILES = ("cff", "codemeta", "zenodo")  # made by write's builders, so never under exports
_ANSI = {"error": "1;31", "warning": "1;33", "info": "1;34"}
_GITHUB_LEVEL = {"error": "error", "warning": "warning", "info": "notice"}
_SARIF_LEVEL = {"error": "error", "warning": "warning", "info": "note"}
_CONTROL = re.compile("[\x00-\x1f\x7f-\x9f]")  # C0 and C1: a file's ESC could retitle the terminal or hide lines


# Imports that only `write`, `--version` or the JSON report need wait until they're used:
# importlib.metadata and the writer's tomlkit cost check about a quarter of its run.


def _version() -> str:
    from importlib.metadata import version  # noqa: PLC0415

    return version("citesync")


class _VersionAction(argparse.Action):
    """``--version``, reading the installed version only when asked."""

    def __init__(self, option_strings: list[str], dest: str = argparse.SUPPRESS, **_: object) -> None:
        super().__init__(option_strings, dest, nargs=0, default=argparse.SUPPRESS, help="show the version and exit")

    def __call__(
        self,
        parser: argparse.ArgumentParser,
        namespace: argparse.Namespace,  # noqa: ARG002
        values: object,  # noqa: ARG002
        option_string: str | None = None,  # noqa: ARG002
    ) -> None:
        print(f"{parser.prog} {_version()}")
        parser.exit()


class _Formatter(argparse.RawDescriptionHelpFormatter):
    """argparse's formatter, sized as ``shutil.get_terminal_size`` would size it, without importing shutil.

    Raw, so the epilog's exit-code table keeps its lines.

    argparse builds one for every argument it adds, and shutil's imports cost 3 ms a run.
    """

    def __init__(
        self, prog: str, indent_increment: int = 2, max_help_position: int = 24, width: int | None = None
    ) -> None:
        if width is None:
            try:
                columns = int(os.environ["COLUMNS"])
            except (KeyError, ValueError):
                columns = 0
            if columns <= 0:
                stream = sys.__stdout__  # None when Python runs without a console
                try:
                    columns = os.get_terminal_size(stream.fileno()).columns if stream else 0
                except (AttributeError, ValueError, OSError):
                    columns = 0
            width = (columns if columns > 0 else 80) - 2
        super().__init__(prog, indent_increment, max_help_position, width)


_JSON_ARGV = False  # set by main from the raw arguments: argparse errors before the format is parsed


def _json_requested(argv: list[str]) -> bool:
    """Use the last recognized report format before the option terminator."""
    command = argv[0] if argv else ""
    if command == "export":  # Its format selects a citation type. It takes no report options.
        return False
    formats: tuple[str, ...] = ()
    if command in {"check", "write"}:
        formats = _REPORT_FORMATS
    elif command == "lint":
        formats = _LINT_FORMATS
    elif command == "rules":
        formats = _RULES_FORMATS
    output_format = "text"
    for arg, following in pairwise((*argv, "--")):
        if arg == "--":
            break
        if arg == "--json":
            output_format = "json"
        elif arg == "--format" or arg.startswith("--format="):
            value = following if arg == "--format" else arg.removeprefix("--format=")
            if value in formats:
                output_format = value
    return output_format == "json"


class _Parser(argparse.ArgumentParser):
    def error(self, message: str) -> NoReturn:
        """A usage error: the usage on stderr, or under ``--json`` an error report on stdout; exit 2."""
        if _JSON_ARGV:
            self.exit(_failed(message, 2, as_json=True, help_=f"see `{self.prog} --help`"))
        super().error(message)

    def __init__(self, *args: Any, **kwargs: Any) -> None:  # noqa: ANN401
        kwargs.setdefault("formatter_class", _Formatter)
        kwargs.setdefault("allow_abbrev", False)  # --jso must not slip past the raw-argument scan for --json
        if sys.version_info >= (3, 14):
            kwargs.setdefault("suggest_on_error", True)
        super().__init__(*args, **kwargs)


def _directory(value: str) -> Path:
    path = Path(value)
    if not path.is_dir():
        msg = f"not a directory: {value}"
        raise argparse.ArgumentTypeError(msg)
    return path


def _cite_identifier(value: str) -> Identifier:
    from citesync.cite_sources import identifier  # noqa: PLC0415 - network command only

    try:
        return identifier(value)
    except ValueError as err:
        raise argparse.ArgumentTypeError(str(err)) from err


def _openalex_work(value: str) -> str:
    from citesync.cite_evidence import work_id  # noqa: PLC0415 - network command only

    if not work_id(value):
        msg = "use an OpenAlex work ID such as W1234 or https://openalex.org/W1234"
        raise argparse.ArgumentTypeError(msg)
    return value


_DESCRIPTION = """Check that CITATION.cff, codemeta.json, .zenodo.json and the package manifests
(pyproject.toml, Cargo.toml, package.json, typst.toml, _extension.yml) agree, and rewrite them
to match one source file."""
_EPILOG = f"""exit codes:
  0  no error finding (warnings and info don't fail)
  1  an error finding; with write --diff, a change to make or a file it can't read
  2  usage error: an unknown command, option or rule
  3  citesync couldn't run: a bad config, a missing source file
  130  interrupted with Ctrl-C
  141  the reader closed the output early, as head -1 does

examples:
  citesync check --json        one JSON report: findings, summary, errors
  citesync explain version-mismatch --json

config: the first of citesync.toml, .citesync.toml, [tool.citesync] in pyproject.toml,
[workspace.metadata.citesync] or [package.metadata.citesync] in Cargo.toml, or "citesync" in package.json

docs: {DOCS_URL.rstrip("/").rsplit("/", 1)[0] + "/"}"""


_LINT_EPILOG = f"""exit codes:
  0  no error finding (warnings don't fail)
  1  an error finding, such as an unreadable metadata file
  2  usage error
  3  citesync couldn't run: the --files-from list can't be read
  130  interrupted with Ctrl-C
  141  the reader closed the output early, as head -1 does

examples:
  citesync lint CITATION.cff pyproject.toml
  citesync lint corpus/ --format jsonl
  find corpus -name 'record-*.json' | citesync lint --files-from -

docs: {DOCS_URL.rstrip("/").rsplit("/", 1)[0] + "/check/#lint-many-files"}"""


def _parser() -> argparse.ArgumentParser:
    parser = _Parser(prog="citesync", description=_DESCRIPTION, epilog=_EPILOG)
    parser.add_argument("-V", "--version", action=_VersionAction)
    sub = parser.add_subparsers(dest="command", metavar="command")
    root = _Parser(add_help=False)
    root.add_argument(
        "--root",
        type=_directory,
        help="repo root (default: the nearest directory up with a citation file or config, else the git repo's top)",
    )
    root.add_argument("--source", help="the file the others must agree with; overrides config")
    root.add_argument("--dataset-codemeta", help="path to the dataset CodeMeta file; overrides config")
    root.add_argument("--dataset-license", help="dataset licence (SPDX id, expression, or URL); overrides config")
    json_ = _Parser(add_help=False)
    json_.add_argument("--json", action="store_const", const="json", dest="format", help="print JSON")
    json_.set_defaults(format="text")
    colour = _Parser(add_help=False)
    colour.add_argument(
        "--color",
        choices=("auto", "always", "never"),
        default="auto",
        help="colour the text output (default: auto, on a terminal unless NO_COLOR or FORCE_COLOR say otherwise)",
    )
    output = _Parser(add_help=False, parents=[colour])
    shown = output.add_mutually_exclusive_group()
    shown.add_argument(
        "-v", "--verbose", action="store_true", help="also print info: fields not compared, manifests left out"
    )
    shown.add_argument("-q", "--quiet", action="store_true", help="print only errors, and no summary")
    report_format = _Parser(add_help=False, parents=[json_])
    report_format.add_argument(
        "--format", choices=_REPORT_FORMATS, default="text", help="output format (default: text)"
    )
    report = _Parser(add_help=False, parents=[root, report_format, output])
    lint_format = _Parser(add_help=False, parents=[json_])
    lint_format.add_argument(
        "--format",
        choices=_LINT_FORMATS,
        default="text",
        help="output format (default: text); jsonl prints one line per file as it goes",
    )
    check = "report disagreements with the source and missing configured required-fields"
    sub.add_parser("check", parents=[report], help=check, description=f"{check.capitalize()}.", epilog=_EPILOG)
    lint_ = sub.add_parser(
        "lint",
        parents=[lint_format, colour],
        help="check metadata files on their own, with no source or config",
        description="Check each metadata file offline, with no source or config.\n"
        "Directories are searched for supported metadata filenames, skipping hidden directories and node_modules. "
        "An explicitly named file with any other name is read as CodeMeta.",
        epilog=_LINT_EPILOG,
    )
    lint_.add_argument(
        "-q", "--quiet", action="store_true", help="show only errors and no summary outside JSON and JSONL"
    )
    lint_.set_defaults(verbose=False)  # no lint rule gives info findings
    lint_.add_argument("paths", nargs="*", metavar="PATH", help="files or directories (default: .)")
    lint_.add_argument(
        "--files-from", metavar="FILE", help="read more paths from FILE, one per line; - reads standard input"
    )
    write = "rewrite the files to agree with the source"
    write_ = sub.add_parser(
        "write",
        parents=[report],
        help=write,
        description=f"{write.capitalize()}, changing only what check reports,\nand a manifest only for the fields"
        " in write-manifests.",
        epilog=_EPILOG,
    )
    write_.add_argument("--diff", action="store_true", help="print the changes as a unified diff and write nothing")
    init = "write a CITATION.cff from codemeta.json, .zenodo.json and the manifests"
    init_ = sub.add_parser(
        "init",
        parents=[root, json_],
        help=init,
        description=f"W{init[1:]}, when the repo has none.\nEach field comes from the first file that"
        " holds it: --source, then the files in the order above.",
    )
    init_.add_argument("--diff", action="store_true", help="print the new file as a unified diff and write nothing")
    export = "print a citation or citation file made from the source, writing nothing"
    export_ = sub.add_parser(
        "export",
        parents=[root],
        help=export,
        description=f"{export[0].upper()}{export[1:]}.\n"
        "List bibtex, csl-json, apa, jsonld, datacite, ris or endnote files under exports to keep them in step.",
    )
    export_.add_argument(
        "--format", choices=_EXPORT_FORMATS + _CITATION_FILES, required=True, help="the citation format"
    )
    cite = sub.add_parser("cite", parents=[json_], help="resolve a DOI, arXiv ID or GitHub URL and print a citation")
    cite.add_argument(
        "identifier", type=_cite_identifier, help="a DOI, arXiv ID, public GitHub URL or OpenAlex work ID"
    )
    cite.add_argument(
        "--format",
        dest="citation_format",
        choices=("bibtex", "ris", "csl-json", "cff", "codemeta"),
        default="bibtex",
        help="citation format (default: bibtex)",
    )
    cite.add_argument("--preferred", action="store_true", help="cite the repository's preferred-citation")
    cite.add_argument(
        "--openalex", type=_openalex_work, metavar="WORK", help="include evidence for a matching work in JSON"
    )
    capture = cite.add_mutually_exclusive_group()
    capture.add_argument(
        "--save-responses", type=Path, metavar="DIR", help="save provider responses to a new directory"
    )
    capture.add_argument("--replay", type=_directory, metavar="DIR", help="read recorded responses without the network")
    sub.add_parser("config", parents=[root, json_], help="print the config in use and where it came from")
    rules = sub.add_parser("rules", parents=[json_], help="list the rules")
    rules.add_argument("--format", choices=_RULES_FORMATS, default="text", help="output format (default: text)")
    sub.add_parser("explain", parents=[json_], help="print a rule's documentation").add_argument(
        "rule", help="a rule id"
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    """Run the command line and return its exit code."""
    global _JSON_ARGV  # noqa: PLW0603
    _utf8_streams()
    _JSON_ARGV = _json_requested(sys.argv[1:] if argv is None else argv)
    args = _parse(argv)
    as_json = getattr(args, "format", None) == "json"
    try:
        return {"cite": _cite, "lint": _lint}.get(args.command, _run)(args)
    except CheckError as err:
        message = str(err)
        if args.command == "cite" and not as_json:
            message = _printable(message)
        return _failed(message, EXIT_COULD_NOT_RUN, as_json=as_json)
    except KeyboardInterrupt:
        return _failed("interrupted", EXIT_INTERRUPTED, as_json=as_json)
    except Exception as err:  # a crash is "couldn't check", never exit 1 ("they disagree")
        if _closed_pipe(err):
            raise  # entry() handles a closed reader, which isn't a crash
        where = f"{args.root}: " if getattr(args, "root", None) else ""
        message = f"{where}unexpected error: {type(err).__name__}: {err}"
        if args.command == "cite" and not as_json:
            message = _printable(message)
        return _failed(message, EXIT_COULD_NOT_RUN, as_json=as_json)


def entry() -> NoReturn:
    """The ``citesync`` command: run :func:`main`, and after Ctrl-C die of SIGINT, as the shell expects.

    A shell loop stops on Ctrl-C only when the command was killed by the signal; exit 130 alone doesn't stop it.
    """
    try:
        code = main()
        sys.stdout.flush()  # here, not at exit, where a closed pipe can only be reported as exit 120
    except OSError as err:
        if not _closed_pipe(err):
            raise
        # The reader stopped early ("| head -1"): stop quietly with the status a shell gives a SIGPIPE death.
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        code = EXIT_CLOSED_PIPE
    if code == EXIT_INTERRUPTED and sys.platform != "win32":
        import signal  # noqa: PLC0415

        sys.stdout.flush()
        sys.stderr.flush()
        signal.signal(signal.SIGINT, signal.SIG_DFL)
        os.kill(os.getpid(), signal.SIGINT)
    sys.exit(code)


def _closed_pipe(err: Exception) -> bool:
    """Whether ``err`` is a write to a reader that stopped early: Windows reports that as EINVAL, not EPIPE.

    A bad path (``a?b``) is EINVAL on Windows too, but carries a file name; a write to stdout doesn't.
    """
    if isinstance(err, BrokenPipeError):
        return True
    if sys.platform != "win32" or not isinstance(err, OSError) or err.errno != errno.EINVAL or err.filename:
        return False
    try:
        return stat.S_ISFIFO(os.fstat(sys.stdout.fileno()).st_mode)
    except (OSError, ValueError):
        return False


def _failed(message: str, code: int, *, as_json: bool, help_: str | None = None) -> int:
    """Report a run that couldn't finish: ``citesync: <message>`` on stderr, or with JSON a report of the error."""
    if as_json:
        print(_envelope(errors=[{"message": message, "help": help_}]))
    else:
        print(f"citesync: {message}{f'; {help_}' if help_ else ''}", file=sys.stderr)
    return code


def _envelope(**body: Any) -> str:  # noqa: ANN401
    """One JSON report: the envelope every ``--json`` output shares, then ``body``."""
    errors = body.pop("errors", [])
    return json.dumps({"schema_version": JSON_SCHEMA_VERSION, "tool": _tool(), **body, "errors": errors}, indent=2)


def _tool() -> dict[str, str]:
    return {"name": "citesync", "version": _version()}


def _run(args: argparse.Namespace) -> int:
    """Run the parsed command; :func:`main` turns what it raises into an exit code."""
    if args.command in {"rules", "explain"}:
        return _rules(args)
    args.root = args.root or find_root(Path.cwd())
    config = load_config(
        args.root,
        args.source,
        dataset_codemeta=args.dataset_codemeta,
        dataset_license=args.dataset_license,
    )
    if args.command == "config":
        return _config(args, config)
    if args.command == "init":
        return _init(args.root, config, diff=args.diff, as_json=args.format == "json")
    if args.command == "export":
        return _export(args.root, config, args.format)
    if getattr(args, "diff", False):
        return _write_diff(args.root, config, quiet=args.quiet)
    written, skipped, fixed = _write(args.root, config) if args.command == "write" else ({}, {}, None)
    findings, files, unused = check(args.root, config)
    failed = any(f.severity == "error" for f in findings)
    if args.command == "check" and failed and args.format == "text" and not args.quiet:
        fixed = _fixable(args.root, config, findings)  # only a failing check pays for write's imports
    if not args.quiet:
        for rule in unused:
            print(f"citesync: warning: ignore entry {rule!r} matched no finding", file=sys.stderr)
    if args.command == "write":
        findings = _written(findings, written, skipped, config, args)
    _report(findings, files, args, None if fixed is None else len(fixed))
    return 1 if failed else 0


def _lint_names(args: argparse.Namespace) -> list[str]:
    """The paths on the command line and in ``--files-from``, or ``.`` when there are neither."""
    names = [*args.paths]
    if args.files_from:
        try:
            data = sys.stdin.buffer.read() if args.files_from == "-" else Path(args.files_from).read_bytes()
            # Bytes, so a name that isn't UTF-8 reaches lint as the file system spells it. "\n" alone: splitlines
            # also splits at U+2028 and the like, which a file name may hold. Only an empty line is skipped.
            names += [os.fsdecode(line.removesuffix(b"\r")) for line in data.split(b"\n") if line.strip(b"\r")]
        except (OSError, UnicodeDecodeError) as err:  # Windows decodes file names strictly
            msg = f"{args.files_from}: cannot read the list of paths ({err})"
            raise CheckError(msg) from err
    elif not names:
        names = ["."]
    return names


def _lint(args: argparse.Namespace) -> int:
    """Lint each file in ``args.paths`` and ``--files-from``; exit 1 on any error finding."""
    from citesync.lint import lint  # noqa: PLC0415

    names = _lint_names(args)
    failed, files, findings = False, 0, []
    for path, found in lint(names):
        failed = failed or any(f.severity == "error" for f in found)
        files += 1
        if args.format == "jsonl":  # one line per file, so memory stays flat over any number of files
            print(json.dumps({"file": path, "findings": [f.as_dict() for f in found]}), flush=True)
        else:
            findings += found
    if not files and not args.quiet:
        print("citesync: warning: no supported metadata file found to lint", file=sys.stderr)
    if args.format != "jsonl":
        args.root = git_top(Path.cwd()) or Path.cwd()
        if args.format in {"github", "sarif"}:  # code scanning places a file by its path in the repo
            findings = [replace(f, file=_in_repo(f.file, args.root)) for f in findings]
        _report(sorted(findings, key=Finding.sort_key), files, args, None)
        if args.format == "sarif" and not args.quiet and (note := _sarif_note(len(findings))):
            print(note, file=sys.stderr)
    return 1 if failed else 0


def _sarif_note(results: int) -> str | None:
    """What GitHub code scanning does with a SARIF run of ``results`` results, when it drops some."""
    if results > _SARIF_LIMIT:
        return f"citesync: {results} results; GitHub code scanning refuses a run with more than {_SARIF_LIMIT}"
    if results > _SARIF_SHOWN:
        return f"citesync: {results} results; GitHub code scanning shows only the top {_SARIF_SHOWN} by severity"
    return None


def _in_repo(file: str | None, top: Path) -> str | None:
    """``file`` relative to ``top``, or as given when it is outside the repo or can't be resolved."""
    if not file:
        return file
    try:
        path = Path(file).resolve()
    except (OSError, ValueError):  # ValueError: a NUL byte in a --files-from line
        return file
    return path.relative_to(top).as_posix() if path.is_relative_to(top) else file


def _config(args: argparse.Namespace, config: Config) -> int:
    if args.format == "json":
        print(_envelope(root=str(args.root), origin=config.origin, config=as_dict(config)))
    else:
        print(f"# root: {args.root}\n{render(config)}")
    return 0


def _written(
    findings: list[Finding],
    written: dict[str, str],
    skipped: dict[tuple[str, str], str],
    config: Config,
    args: argparse.Namespace,
) -> list[Finding]:
    """Print what write wrote, and return ``findings`` with what to do about each."""
    from citesync.write import advice  # noqa: PLC0415

    if not args.quiet:  # stdout stays one document in the json and github formats
        shown = {(f.file, f.term) for f in findings}
        for path in written:  # a field left out of a created file has no finding to carry its reason
            left = [f"{t}: {why}" for (p, t), why in sorted(skipped.items()) if p == path and (p, t) not in shown]
            wrote = f"wrote {path}" + (f", leaving out {'; '.join(left)}" if left else "")
            print(wrote, file=sys.stdout if args.format == "text" else sys.stderr)
        explained = shown | {(p, t) for p, t in skipped if p in written}
        _report_unfilled(config, skipped, explained)
    return [
        f if f.severity == "info" else replace(f, message=f"{f.message} ({advice(f, config, skipped)})")
        for f in findings
    ]


def _report_unfilled(
    config: Config, skipped: dict[tuple[str, str], str], explained: set[tuple[str | None, str | None]]
) -> None:
    pending = {(path, term) for path, terms in config.fill_missing for term in terms}
    for (path, term), reason in sorted(skipped.items()):
        if (path, term) in pending and (path, term) not in explained:
            print(f"{path!r}: leaving out {term}: {reason!r}", file=sys.stderr)


def _parse(argv: list[str] | None) -> argparse.Namespace:
    """The parsed command line; with no command, the help on stderr and exit 2."""
    parser = _parser()
    args = parser.parse_args(argv)
    if args.command is None:
        parser.print_help(sys.stderr)
        parser.exit(2)
    if getattr(args, "diff", False) and getattr(args, "format", "text") != "text":
        parser.error(f"--diff prints a unified diff; it takes no {'--json' if args.command == 'init' else '--format'}")
    if args.command == "cite":
        if args.preferred and args.identifier.provider != "github":
            parser.error("--preferred requires a GitHub repository URL")
        if args.openalex and args.format != "json":
            parser.error("--openalex requires --json to include its evidence")
        if args.save_responses is not None and (args.save_responses.exists() or args.save_responses.is_symlink()):
            parser.error("--save-responses requires a new directory")
    return args


def _utf8_streams() -> None:
    """Print UTF-8 whatever the streams were opened with: a Windows pipe is cp1252, which can't print most names."""
    for stream in (sys.stdout, sys.stderr):
        if isinstance(stream, io.TextIOWrapper) and stream.encoding.lower().replace("-", "") != "utf8":
            stream.reconfigure(encoding="utf-8")


def _write(
    root: Path, config: Config, *, dry_run: bool = False
) -> tuple[dict[str, str], dict[tuple[str, str], str], list[Finding]]:
    from citesync.write import write  # noqa: PLC0415

    written, skipped, _, fixed = write(root, config, dry_run=dry_run)
    return written, skipped, fixed


def _fixable(root: Path, config: Config, findings: list[Finding]) -> list[Finding] | None:
    """The findings write would fix, or None when it would fail: the count is a hint, not the check."""
    try:
        reported = {(f.file, f.term, f.rule) for f in findings}
        return [f for f in _write(root, config, dry_run=True)[2] if (f.file, f.term, f.rule) in reported]
    except Exception:  # noqa: BLE001
        return None


def _write_diff(root: Path, config: Config, *, quiet: bool) -> int:
    """Print the edits write would make as a unified diff, and any file it can't read on stderr."""
    from citesync.write import write  # noqa: PLC0415

    texts, skipped, unreadable, fixed = write(root, config, dry_run=True)
    sys.stdout.write(_diff(root, texts))
    if texts and not quiet:
        print(f"would fix {_count(len(fixed), 'finding')} in {_count(len(texts), 'file')}", file=sys.stderr)
    if not quiet:
        _report_unfilled(config, skipped, set())
    for f in unreadable:  # the diff can't show a file write never touches, so say so
        print(f"{f.where}: error[unreadable] {f.message}", file=sys.stderr)
    return 1 if texts or unreadable else 0


def _export(root: Path, config: Config, fmt: str) -> int:
    """Print the source's citation in ``fmt``; what it left out goes to stderr."""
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
        if fmt in _CITATION_FILES:
            text, skipped = citation_file(fmt, root, config, replace(docs[0], record=union(docs, config)), mapping)
            notes = skipped_notes(skipped)
        else:
            text, notes = render(fmt, record(docs))
    sys.stdout.write(text)
    for note in notes:
        print(note, file=sys.stderr)
    return 0


def _cite(args: argparse.Namespace) -> int:
    from citesync.cite import cite  # noqa: PLC0415 - network command only

    text, notes, result = cite(
        args.identifier,
        args.citation_format,
        preferred=args.preferred,
        openalex=args.openalex,
        replay=args.replay,
        save_responses=args.save_responses,
    )
    if args.format == "json":
        print(_envelope(**result))
    else:
        sys.stdout.write(text)
        for note in notes:
            print(_printable(note), file=sys.stderr)
    return 0


def _init(root: Path, config: Config, *, diff: bool, as_json: bool) -> int:
    """Write a new CITATION.cff, or with ``diff`` print it as a diff from nothing."""
    from citesync.write import init, skipped_text  # noqa: PLC0415

    text, skipped, splits, left_out = init(root, config, dry_run=diff)
    if as_json:
        print(
            _envelope(
                written="CITATION.cff",
                skipped=[{"term": term, "reason": why} for term, why in skipped.items()],
                name_splits=[{"name": n, "given": g, "family": f} for n, g, f in splits],
                notes=left_out,
            )
        )
        return 0
    left = skipped_text(skipped)
    notes = [
        f"check the name split: {name!r} became given {given!r}, family {family!r}" for name, given, family in splits
    ] + left_out
    if diff:  # the notes go to stderr, so stdout stays a diff a tool can read
        sys.stdout.write(_diff(root, {"CITATION.cff": text}))
        for line in ([f"leaving out {left}"] if left else []) + notes:
            print(line, file=sys.stderr)
        return 0
    print("wrote CITATION.cff" + (f", leaving out {left}" if left else ""))
    for line in notes:
        print(line)
    return 0


def _report(findings: list[Finding], files: int, args: argparse.Namespace, fixed: int | None) -> None:
    """Print ``findings`` in ``args.format``.

    ``fixed`` counts what write fixed, or what it could fix after a failed check; None when not counted.
    """
    counts = {s: sum(f.severity == s for f in findings) for s in ("error", "warning", "info")}
    if args.format == "json":
        summary = {"files": files, "errors": counts["error"], "warnings": counts["warning"], "info": counts["info"]}
        print(_envelope(summary=summary, findings=[f.as_dict() for f in findings]))
        return
    if args.quiet:
        findings = [f for f in findings if f.severity == "error"]
    elif not args.verbose:
        findings = [f for f in findings if f.severity != "info"]
    # Code scanning and annotations place a file by its path in the repo, not under citesync's root.
    top, root = git_top(args.root), args.root.resolve()
    prefix = f"{root.relative_to(top).as_posix()}/" if top and top != root else ""
    if args.format == "sarif":
        print(json.dumps(_sarif(findings, prefix), indent=2))
        return
    total = _total(counts, files, args.command, fixed)
    if args.format == "github":
        for f in findings:
            where = f"file={_escape(_printable(prefix + f.file, keep='\r\n'), property_=True)}," if f.file else ""
            where += f"line={f.line},col={f.column}," if f.line else ""
            message = _escape(f"{_printable(f.text)}\nhelp: {RULES[f.rule].help}")
            print(f"::{_GITHUB_LEVEL[f.severity]} {where}title=citesync {f.rule}::{message}")
        if not args.quiet:  # GitHub shows only the first 10 annotations of a level, so give the totals
            print(f"::notice::citesync: {total}")
        return
    colour = _colour(args.color)
    for f in findings:
        where = _printable(f"{f.where}: ") if f.file else ""
        severity = f"\033[{_ANSI[f.severity]}m{f.severity}\033[0m" if colour else f.severity
        print(f"{where}{severity}[{f.rule}] {_printable(f.text)}\n  help: {RULES[f.rule].help}")
    if not args.quiet:
        print(total)


def _total(counts: dict[str, int], files: int, command: str, fixed: int | None) -> str:
    """The summary line: what is left, and what write fixed or could fix."""
    if command == "write":
        return f"{fixed} fixed, {counts['error'] + counts['warning']} left in {_count(files, 'file')}"
    total = f"{_count(counts['error'], 'error')}, {_count(counts['warning'], 'warning')} in {_count(files, 'file')}"
    return total if fixed is None else f"{total}\n{fixed} fixable with `citesync write`"


def _sarif(findings: list[Finding], prefix: str) -> dict[str, Any]:
    """One SARIF 2.1.0 log: a rule entry for each rule that appears, a result for each finding on a file.

    ``prefix`` is the root's path in its git repo, ending in ``/``, or empty at the repo's top.
    """
    findings = [f for f in findings if f.file]  # code scanning may refuse a result with no location
    results = []
    for f in findings:
        result: dict[str, Any] = {
            "ruleId": f.rule,
            "level": _SARIF_LEVEL[f.severity],
            "message": {"text": f.text},
        }
        location: dict[str, Any] = {"artifactLocation": {"uri": f"{prefix}{f.file}"}}
        if f.line:
            location["region"] = {"startLine": f.line, "startColumn": f.column or 1}
        result["locations"] = [{"physicalLocation": location}]
        results.append(result)
    driver = {
        "name": "citesync",
        "version": _version(),
        "informationUri": "https://github.com/simonvanlierde/citesync",
        "rules": [
            {
                "id": rule,
                "shortDescription": {"text": RULES[rule].summary},
                "helpUri": url(rule),
                "help": {"text": RULES[rule].help},
                "defaultConfiguration": {"level": _SARIF_LEVEL[RULES[rule].severity]},
            }
            for rule in sorted({f.rule for f in findings})
        ],
    }
    return {
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        # positions counts code points; SARIF would read columns as UTF-16 units
        "runs": [{"tool": {"driver": driver}, "columnKind": "unicodeCodePoints", "results": results}],
    }


def _diff(root: Path, texts: dict[str, str]) -> str:
    """The unified diff from each file to its new text, with git's ``a/`` and ``b/`` prefixes.

    A file write would create is diffed from ``/dev/null``, as git shows a new file.
    """
    import difflib  # noqa: PLC0415

    return "".join(
        line
        for rel, new in texts.items()
        for line in difflib.unified_diff(
            (root / rel).read_bytes().decode("utf-8").splitlines(keepends=True) if (root / rel).exists() else [],
            new.splitlines(keepends=True),
            f"a/{rel}" if (root / rel).exists() else "/dev/null",
            f"b/{rel}",
        )
    )


def _count(n: int, noun: str) -> str:
    return f"{n} {noun}{'' if n == 1 else 's'}"


def _colour(when: str) -> bool:
    """Colour by ``--color``; with ``auto``, on a terminal.

    Under ``auto``, ``NO_COLOR`` turns it off; ``FORCE_COLOR`` turns it on, or off as 0 or false.
    """
    if when != "auto":
        return when == "always"
    if os.environ.get("NO_COLOR"):
        return False
    if force := os.environ.get("FORCE_COLOR"):
        return force.lower() not in {"0", "false"}
    return sys.stdout.isatty()


def _rule_json(rule: str) -> dict[str, str]:
    return {"rule": rule, "severity": RULES[rule].severity, "summary": RULES[rule].summary, "url": url(rule)}


def _rules(args: argparse.Namespace) -> int:
    """``citesync rules`` and ``citesync explain``."""
    if args.command == "explain":
        if args.rule not in RULES:
            hint = did_you_mean(args.rule, RULES)
            help_ = f"`citesync rules` lists them{hint}"  # hint is "" or "; did you mean 'x'?"
            return _failed(f"unknown rule {args.rule!r}", 2, as_json=args.format == "json", help_=help_)
        if args.format == "json":
            r = RULES[args.rule]
            print(_envelope(rule=_rule_json(args.rule) | {"details": r.details, "help": r.help}))
            return 0
        print(explain(args.rule), end="")
        return 0
    if args.format == "json":
        print(_envelope(rules=[_rule_json(rule) for rule in RULES]))
        return 0
    width = max(map(len, RULES))
    for rule, r in RULES.items():
        print(f"{rule:<{width}}  {r.severity:<7}  {r.summary}")
    return 0


def _printable(text: str, keep: str = "") -> str:
    r"""``text`` with each control character but those in ``keep`` written as ``\xNN``."""
    return _CONTROL.sub(lambda m: m[0] if m[0] in keep else f"\\x{ord(m[0]):02x}", text)


def _escape(text: str, *, property_: bool = False) -> str:
    """Escape for a workflow command; a property value also escapes ``:`` and ``,``."""
    text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    return text.replace(":", "%3A").replace(",", "%2C") if property_ else text


if __name__ == "__main__":
    entry()
