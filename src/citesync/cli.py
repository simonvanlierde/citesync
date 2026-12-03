"""Command line: ``citesync check|lint|write|init|config|rules|explain``.

Exit codes: 0 when the files agree (after ``write``, once it has written), 1 on any error
finding (that ``write`` may not fix), 2 on a usage error, 3 when citesync couldn't run, 130 after
Ctrl-C, 141 when the reader closed the output early, 143 after SIGTERM. ``write --diff`` exits 1 when it would change
a file or can't read one, as ``ruff format --diff`` does. ``write`` then wrote nothing, unless moving a
written file into place failed: files moved before it stay written.
"""

from __future__ import annotations

import argparse
import errno
import io
import json
import os
import signal
import stat
import sys
from dataclasses import replace
from functools import cache, partial
from itertools import pairwise
from pathlib import Path
from typing import TYPE_CHECKING, Any, NoReturn

from citesync._text import UNSAFE
from citesync.errors import CheckError, did_you_mean
from citesync.rules import DOCS_URL, RULES, explain, url

if TYPE_CHECKING:
    from collections.abc import Iterator
    from typing import TextIO

    from _typeshed import SupportsWrite

    from citesync.check import Finding
    from citesync.cite_sources import Identifier
    from citesync.config import Config

JSON_SCHEMA_VERSION = 1
EXIT_COULD_NOT_RUN = 3
EXIT_INTERRUPTED = 130
EXIT_TERMINATED = 143  # 128 + SIGTERM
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
_SARIF_LEVEL = {"error": "error", "warning": "warning", "info": "note"}


class _OutputError(Exception):
    """Keep an output failure distinct from an I/O failure reading or writing a repo."""

    def __init__(self, error: OSError, *, stderr: bool) -> None:
        super().__init__(str(error))
        self.error = error
        self.stderr = stderr


class _OutputInterrupted(KeyboardInterrupt):
    """The report might already be partly written, so don't append an error report."""


def _print(text: str, *, end: str = "\n", file: SupportsWrite[str] | None = None) -> None:
    stream = sys.stdout if file is None else file
    try:
        print(text, end=end, file=stream)
    except OSError as err:
        raise _OutputError(err, stderr=stream is sys.stderr) from err
    except KeyboardInterrupt as err:
        raise _OutputInterrupted from err


def _flush(stream: TextIO) -> None:
    try:
        stream.flush()
    except OSError as err:
        raise _OutputError(err, stderr=stream is sys.stderr) from err


@cache  # the lint API builds a report per request, and each metadata lookup scans sys.path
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
        _print(f"{parser.prog} {_version()}")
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
    def print_help(self, file: SupportsWrite[str] | None = None) -> None:
        _print(self.format_help(), file=file, end="")

    def print_usage(self, file: SupportsWrite[str] | None = None) -> None:
        _print(self.format_usage(), file=file, end="")

    def error(self, message: str) -> NoReturn:
        """A usage error: the usage on stderr, or under ``--json`` an error report on stdout; exit 2."""
        if _JSON_ARGV:
            self.exit(_failed(message, 2, as_json=True, help_=f"see `{self.prog} --help`"))
        self.print_usage(sys.stderr)
        _print(f"{self.prog}: error: {_printable(message)}", file=sys.stderr)
        self.exit(2)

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


def _override(key: str, value: str) -> str:
    from citesync.config import parse_override  # noqa: PLC0415

    try:
        return parse_override(key, value)
    except CheckError as err:
        raise argparse.ArgumentTypeError(str(err).removeprefix(f"--{key}: ")) from err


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
_EXIT_CODES = """exit codes:
  0  no error finding (warnings and info don't fail)
  1  an error finding{diff}
  2  usage error: an unknown command, option, option value or rule
  3  citesync couldn't run: a bad config, a missing source file
  130  interrupted with Ctrl-C
  141  the reader closed the output early, as head -1 does
  143  terminated by SIGTERM (non-Windows)"""
_CONFIG = f"""config: the first of citesync.toml, .citesync.toml, [tool.citesync] in pyproject.toml,
[workspace.metadata.citesync] or [package.metadata.citesync] in Cargo.toml, or "citesync" in package.json

docs: {DOCS_URL.rstrip("/").rsplit("/", 1)[0] + "/"}"""
_WRITE_EXIT_CODES = _EXIT_CODES.format(diff="; with write --diff, a change to make or a file it can't read")
_EPILOG = f"""{_WRITE_EXIT_CODES}

examples:
  citesync check --json        one JSON report: findings, summary, errors
  citesync explain version-mismatch --json

{_CONFIG}"""
_CHECK_EPILOG = f"""{_EXIT_CODES.format(diff="")}

example:
  citesync check --json        one JSON report: findings, summary, errors

{_CONFIG}"""


_LINT_EPILOG = f"""exit codes:
  0  no error finding (warnings don't fail)
  1  an error finding, such as an unreadable metadata file
  2  usage error
  3  citesync couldn't run: the --files-from list can't be read
  130  interrupted with Ctrl-C
  141  the reader closed the output early, as head -1 does
  143  terminated by SIGTERM (non-Windows)

examples:
  citesync lint CITATION.cff pyproject.toml
  citesync lint corpus/ --format jsonl
  find corpus -name 'record-*.json' | citesync lint --files-from -

docs: {DOCS_URL.rstrip("/").rsplit("/", 1)[0] + "/check/#lint-many-files"}"""


def _parser() -> _Parser:
    parser = _Parser(prog="citesync", description=_DESCRIPTION, epilog=_EPILOG)
    parser.add_argument("-V", "--version", action=_VersionAction)
    sub = parser.add_subparsers(dest="command", metavar="command")

    def command(name: str, example: str = "", **kwargs: Any) -> _Parser:  # noqa: ANN401
        if example:
            kwargs["epilog"] = "\n\n".join(
                filter(None, (f"example:\n  citesync {name} {example}", kwargs.get("epilog")))
            )
        leaf = sub.add_parser(name, **kwargs)
        leaf.set_defaults(command_parser=leaf)
        return leaf

    root = _Parser(add_help=False)
    root.add_argument(
        "--root",
        type=_directory,
        help="repo root (default: the nearest directory up with a citation file or config, else the git repo's top)",
    )
    root.add_argument(
        "--source", type=partial(_override, "source"), help="the file the others must agree with; overrides config"
    )
    root.add_argument(
        "--dataset-codemeta",
        type=partial(_override, "dataset-codemeta"),
        help="path to the dataset CodeMeta file; overrides config",
    )
    root.add_argument(
        "--dataset-license",
        type=partial(_override, "dataset-license"),
        help="dataset licence (SPDX id, expression, or URL); overrides config",
    )
    json_ = _Parser(add_help=False)
    json_.add_argument("--json", action="store_const", const="json", dest="format", help="print JSON")
    json_.set_defaults(format="text")
    colour = _Parser(add_help=False)
    colour.add_argument(
        "--color",
        choices=("auto", "always", "never"),
        default="auto",
        help="colour the text output (default: auto, using the terminal and colour environment variables)",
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
    command("check", parents=[report], help=check, description=f"{check.capitalize()}.", epilog=_CHECK_EPILOG)
    lint_ = command(
        "lint",
        parents=[lint_format, colour],
        help="check metadata files on their own, with no source or config",
        description="Check each metadata file offline, with no source or config.\n"
        "Directory searches skip hidden directories, node_modules and Python virtual environments. "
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
    write_ = command(
        "write",
        "--diff",
        parents=[report],
        help=write,
        description=f"{write.capitalize()}, changing only what check reports,\nand a manifest only for the fields"
        " in write-manifests.",
        epilog=f"{_WRITE_EXIT_CODES}\n\n{_CONFIG}",
    )
    write_.add_argument("--diff", action="store_true", help="print the changes as a unified diff and write nothing")
    init = "write a CITATION.cff from codemeta.json, .zenodo.json and the manifests"
    init_ = command(
        "init",
        "--diff",
        parents=[root, json_],
        help=init,
        description=f"W{init[1:]}, when the repo has none.\nEach field comes from the first file that"
        " holds it: --source, then the files in the order above.",
    )
    init_.add_argument("--diff", action="store_true", help="print the new file as a unified diff and write nothing")
    export = "print a citation or citation file made from the source, writing nothing"
    export_ = command(
        "export",
        "--format bibtex",
        parents=[root],
        help=export,
        description=f"{export[0].upper()}{export[1:]}.\n"
        "List bibtex, csl-json, apa, jsonld, datacite, ris or endnote files under exports to keep them in step.",
    )
    export_.add_argument(
        "--format", choices=_EXPORT_FORMATS + _CITATION_FILES, required=True, help="the citation format"
    )
    cite = command(
        "cite", "arXiv:1706.03762", parents=[json_], help="resolve a DOI, arXiv ID or GitHub URL and print a citation"
    )
    _add_cite_options(cite)
    command("config", "--json", parents=[root, json_], help="print the config in use and where it came from")
    rules = command("rules", "--json", parents=[json_], help="list the rules")
    rules.add_argument("--format", choices=_RULES_FORMATS, default="text", help="output format (default: text)")
    command("explain", "version-mismatch", parents=[json_], help="print a rule's documentation").add_argument(
        "rule", help="a rule id"
    )
    return parser


def _add_cite_options(cite: _Parser) -> None:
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


def main(argv: list[str] | None = None) -> int:
    """Run the command line and return its exit code."""
    global _JSON_ARGV  # noqa: PLW0603
    argv = sys.argv[1:] if argv is None else argv
    _JSON_ARGV = _json_requested(argv)
    as_json = _JSON_ARGV
    args = None
    try:
        _utf8_streams()
        args = _parse(argv)
        as_json = getattr(args, "format", None) == "json"
        return {"cite": _cite, "lint": _lint}.get(args.command, _run)(args)
    except CheckError as err:
        return _failed(str(err), EXIT_COULD_NOT_RUN, as_json=as_json)
    except (_OutputError, _OutputInterrupted):
        raise
    except KeyboardInterrupt:
        return _failed("interrupted", EXIT_INTERRUPTED, as_json=as_json)
    except Exception as err:  # noqa: BLE001 - a crash is "couldn't check", never exit 1 ("they disagree")
        root = getattr(args, "root", None)
        where = f"{root}: " if root else ""
        message = f"{where}unexpected error: {type(err).__name__}: {err}"
        return _failed(message, EXIT_COULD_NOT_RUN, as_json=as_json)


def _terminated(_signum: int, _frame: object) -> NoReturn:
    """Let file staging clean up before the CLI exits on SIGTERM."""
    raise SystemExit(EXIT_TERMINATED)


def entry() -> NoReturn:
    """The ``citesync`` command: run :func:`main`, and after Ctrl-C die of SIGINT, as the shell expects.

    A shell loop stops on Ctrl-C only when the command was killed by the signal; exit 130 alone doesn't stop it.
    """
    if sys.platform != "win32":
        signal.signal(signal.SIGTERM, _terminated)
    # The shell closed the stream (`2>&-`): Python gives None, so write it nowhere instead of crashing.
    sys.stdout = sys.stdout or Path(os.devnull).open("w", encoding="utf-8")  # noqa: SIM115
    sys.stderr = sys.stderr or Path(os.devnull).open("w", encoding="utf-8")  # noqa: SIM115
    try:
        try:
            code = main()
        except SystemExit as exc:
            code = exc.code  # argparse exits for help, version and usage errors
        # A flush at interpreter shutdown would overwrite the command's status with 120.
        _flush(sys.stdout)
        _flush(sys.stderr)
    except _OutputError as failure:
        code = _output_failed(failure)
    except KeyboardInterrupt:
        _discard(sys.stdout)
        try:
            _failed("interrupted", EXIT_INTERRUPTED, as_json=False)
            _flush(sys.stderr)
        except _OutputError:
            _discard(sys.stderr)
        code = EXIT_INTERRUPTED
    if code == EXIT_INTERRUPTED and sys.platform != "win32":
        signal.signal(signal.SIGINT, signal.SIG_DFL)
        os.kill(os.getpid(), signal.SIGINT)
    sys.exit(code)


def _output_failed(failure: _OutputError) -> int:
    """Prevent retries on a failed output stream during interpreter shutdown."""
    broken, other = (sys.stderr, sys.stdout) if failure.stderr else (sys.stdout, sys.stderr)
    code = EXIT_CLOSED_PIPE if _closed_pipe(failure.error, broken) else EXIT_COULD_NOT_RUN
    _discard(broken)
    try:
        if code == EXIT_COULD_NOT_RUN and not failure.stderr:
            reason = _printable(failure.error.strerror or str(failure.error))
            _print(f"citesync: cannot write stdout: {reason}", file=sys.stderr)
        _flush(other)
    except _OutputError:
        _discard(other)
    return code


def _closed_pipe(error: OSError, stream: TextIO) -> bool:
    """Whether the reader stopped early: Windows reports that as EINVAL on the pipe, not EPIPE."""
    if isinstance(error, BrokenPipeError):
        return True
    if sys.platform != "win32" or error.errno != errno.EINVAL:
        return False
    try:
        return stat.S_ISFIFO(os.fstat(stream.fileno()).st_mode)
    except (OSError, ValueError):
        return False


def _discard(stream: TextIO) -> None:
    with Path(os.devnull).open("wb") as sink:
        os.dup2(sink.fileno(), stream.fileno())


def _failed(message: str, code: int, *, as_json: bool, help_: str | None = None) -> int:
    """Report a run that couldn't finish: ``citesync: <message>`` on stderr, or with JSON a report of the error."""
    if as_json:
        _print(_envelope(errors=[{"message": message, "help": help_}]))
    else:
        detail = f"{message}; {help_}" if help_ else message
        _print(f"citesync: {_printable(detail)}", file=sys.stderr)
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
    from citesync.check import check  # noqa: PLC0415
    from citesync.config import find_root, load_config  # noqa: PLC0415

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
            _print(f"citesync: warning: ignore entry {rule!r} matched no finding", file=sys.stderr)
    if args.command == "write":
        findings = _written(findings, written, skipped, config, args)
    _report(
        findings,
        files,
        args,
        None if fixed is None else len(fixed),
        written_files=list(dict.fromkeys(_target(args.root, p) for p in written)) if args.command == "write" else None,
    )
    return 1 if failed else 0


def _lint_names(args: argparse.Namespace) -> Iterator[str]:
    """The paths on the command line and in ``--files-from``, or ``.`` when there are neither."""
    from contextlib import nullcontext  # noqa: PLC0415

    files_from = args.files_from
    if not files_from:
        yield from args.paths or ["."]
        return
    if files_from == "-" and sys.stdin is None:
        msg = "-: cannot read the list of paths (standard input is closed)"
        raise CheckError(msg)
    try:
        with nullcontext(sys.stdin.buffer) if files_from == "-" else Path(files_from).open("rb") as lines:
            yield from args.paths
            for raw_line in lines:  # binary iteration splits only on LF and preserves file system bytes
                line = raw_line.removesuffix(b"\n")
                if line.strip(b"\r"):
                    yield os.fsdecode(line.removesuffix(b"\r"))
    except (OSError, UnicodeDecodeError) as err:  # Windows decodes file names strictly
        msg = f"{files_from}: cannot read the list of paths ({err})"
        raise CheckError(msg) from err


def _lint(args: argparse.Namespace) -> int:
    """Lint each file in ``args.paths`` and ``--files-from``; exit 1 on any error finding."""
    from citesync.check import Finding  # noqa: PLC0415
    from citesync.lint import lint, scan_path, shown  # noqa: PLC0415

    cwd = Path.cwd() if args.format in {"github", "sarif"} else None
    top = _git_top_or_cwd(cwd) if cwd is not None else None
    args.root = top  # each artifact is located against it as it is found, so the scanning prefix is empty
    failed, files, findings = False, 0, []
    for path, found in lint(_lint_names(args), explicit=args.paths, raw_paths=top is not None):
        failed = failed or any(f.severity == "error" for f in found)
        files += 1
        if args.format == "jsonl":
            _print(json.dumps({"file": path, "findings": [f.as_dict() for f in found]}))
            _flush(sys.stdout)
        elif top is not None and cwd is not None and found:
            scanning_path = scan_path(path, cwd, top, absolute_external=args.format == "sarif")
            if args.format == "github":
                scanning_path = shown(scanning_path)
            findings.extend(replace(f, file=scanning_path) for f in found)
        else:
            findings += found
    if not files and not args.quiet:
        _print("citesync: warning: no supported metadata file found to lint", file=sys.stderr)
    if args.format != "jsonl":
        _report(sorted(findings, key=Finding.sort_key), files, args, None)
        if args.format == "sarif" and not args.quiet and (note := _sarif_note(len(findings))):
            _print(note, file=sys.stderr)
    return 1 if failed else 0


def _sarif_note(results: int) -> str | None:
    """What GitHub code scanning does with a SARIF run of ``results`` results, when it drops some."""
    if results > _SARIF_LIMIT:
        return f"citesync: {results} results; GitHub code scanning refuses a run with more than {_SARIF_LIMIT}"
    if results > _SARIF_SHOWN:
        return f"citesync: {results} results; GitHub code scanning shows only the top {_SARIF_SHOWN} by severity"
    return None


def _config(args: argparse.Namespace, config: Config) -> int:
    from citesync.config import as_dict, render  # noqa: PLC0415

    if args.format == "json":
        _print(_envelope(root=args.root.as_posix(), origin=config.origin, config=as_dict(config)))
    else:
        _print(f"# root: {_printable(args.root.as_posix())}\n{render(config)}")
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
        reported = set()
        for path in written:  # a field left out of a created file has no finding to carry its reason
            target = _target(args.root, path)
            if target in reported:
                continue
            reported.add(target)
            left = [f"{t}: {why}" for (p, t), why in sorted(skipped.items()) if p == path and (p, t) not in shown]
            wrote = f"wrote {target}" + (f", leaving out {'; '.join(left)}" if left else "")
            _print(_printable(wrote), file=None if args.format == "text" else sys.stderr)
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
            _print(f"{path!r}: leaving out {term}: {reason!r}", file=sys.stderr)


def _parse(argv: list[str]) -> argparse.Namespace:
    """The parsed command line; with no command, the help on stderr and exit 2."""
    parser = _parser()
    args, unrecognized = parser.parse_known_args(argv)
    command = getattr(args, "command_parser", parser)
    if unrecognized:
        target = command if argv[0] == args.command else parser
        target.error(f"unrecognized arguments: {' '.join(unrecognized)}")
    if args.command is None:
        parser.print_help(sys.stderr)
        parser.exit(2)
    if getattr(args, "diff", False) and getattr(args, "format", "text") != "text":
        other = "--json" if args.command == "init" else "--json or a non-text --format"
        command.error(f"--diff prints a unified diff and cannot be combined with {other}")
    if args.command == "cite":
        if args.preferred and args.identifier.provider != "github":
            command.error("--preferred requires a GitHub repository URL")
        if args.openalex and args.format != "json":
            command.error("--openalex requires --json to include its evidence")
        if args.save_responses is not None and (args.save_responses.exists() or args.save_responses.is_symlink()):
            command.error("--save-responses requires a new directory")
    return args


def _utf8_streams() -> None:
    """Keep console output UTF-8 and prevent Windows from translating report and patch line ends."""
    for stream in (sys.stdout, sys.stderr):
        if isinstance(stream, io.TextIOWrapper):
            try:
                stream.reconfigure(encoding="utf-8", errors=stream.errors, newline="\n")
            except OSError as err:
                raise _OutputError(err, stderr=stream is sys.stderr) from err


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
    _print(_diff(root, texts), end="")
    if texts and not quiet:
        files = len({_target(root, path) for path in texts})
        _print(f"would fix {_count(len(fixed), 'finding')} in {_count(files, 'file')}", file=sys.stderr)
    if not quiet:
        _report_unfilled(config, skipped, set())
    for f in unreadable:  # the diff can't show a file write never touches, so say so
        _print(f"{_printable(str(f.where))}: error[unreadable] {_printable(f.message)}", file=sys.stderr)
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
    _print(text, end="")
    for note in notes:
        _print(_printable(note), file=sys.stderr)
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
        _print(_envelope(**result))
    else:
        _print(text, end="")
        for note in notes:
            _print(_printable(note), file=sys.stderr)
    return 0


def _init(root: Path, config: Config, *, diff: bool, as_json: bool) -> int:
    """Write a new CITATION.cff, or with ``diff`` print it as a diff from nothing."""
    from citesync.write import init, skipped_text  # noqa: PLC0415

    text, skipped, splits, left_out = init(root, config, dry_run=diff)
    if as_json:
        _print(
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
        _print(_diff(root, {"CITATION.cff": text}), end="")
        for line in ([f"leaving out {left}"] if left else []) + notes:
            _print(_printable(line), file=sys.stderr)
        return 0
    _print(_printable("wrote CITATION.cff" + (f", leaving out {left}" if left else "")))
    for line in notes:
        _print(_printable(line))
    return 0


def json_report(findings: list[Finding], files: int, **changes: object) -> str:
    """The ``--format json`` report of ``check``, ``lint`` or ``write`` over ``files`` files."""
    counts = {s: sum(f.severity == s for f in findings) for s in ("error", "warning", "info")}
    summary = {"files": files, "errors": counts["error"], "warnings": counts["warning"], "info": counts["info"]}
    return _envelope(summary=summary, findings=[f.as_dict() for f in findings], **changes)


def rules_report() -> str:
    """The ``citesync rules --format json`` report."""
    return _envelope(rules=[_rule_json(rule) for rule in RULES])


def _report(
    findings: list[Finding],
    files: int,
    args: argparse.Namespace,
    fixed: int | None,
    *,
    written_files: list[str] | None = None,
) -> None:
    """Print ``findings`` in ``args.format``.

    ``fixed`` counts what write fixed, or what it could fix after a failed check; None when not counted.
    """
    if args.format == "json":
        changes = {} if written_files is None else {"written_files": written_files, "fixed": fixed}
        _print(json_report(findings, files, **changes))
        return
    counts = {s: sum(f.severity == s for f in findings) for s in ("error", "warning", "info")}
    if args.quiet:
        findings = [f for f in findings if f.severity == "error"]
    elif not args.verbose:
        findings = [f for f in findings if f.severity != "info"]
    if args.format == "sarif":
        _print(json.dumps(_sarif(findings, _scanning_prefix(args)), indent=2))
        return
    total = _total(counts, files, args.command, fixed)
    if args.format == "github":
        prefix = _scanning_prefix(args)
        for f in findings:
            where = f"file={_escape(_printable(prefix + f.file, keep='\r\n'), property_=True)}," if f.file else ""
            where += f"line={f.line},col={f.column}," if f.line else ""
            message = _escape(f"{_printable(f.text)}\nhelp: {f.help}")
            level = "notice" if f.severity == "info" else f.severity
            _print(f"::{level} {where}title=citesync {f.rule}::{message}")
        if not args.quiet:  # GitHub shows only the first 10 annotations of a level, so give the totals
            _print(f"::notice::citesync: {total}")
        return
    colour = _colour(args.color)
    for f in findings:
        where = _printable(f"{f.where}: ") if f.file else ""
        severity = f"\033[{_ANSI[f.severity]}m{f.severity}\033[0m" if colour else f.severity
        _print(f"{where}{severity}[{f.rule}] {_printable(f.text)}\n  help: {f.help}")
    if not args.quiet:
        _print(total)


def _git_top_or_cwd(directory: Path) -> Path:
    from citesync.config import git_top  # noqa: PLC0415

    return git_top(directory) or directory


def _scanning_prefix(args: argparse.Namespace) -> str:
    """Code scanning uses paths relative to the git root, not to the check root."""
    root = args.root.resolve()
    top = _git_top_or_cwd(root)
    return f"{root.relative_to(top).as_posix()}/" if top != root else ""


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
    from urllib.parse import quote_from_bytes  # noqa: PLC0415

    results = []
    for f in findings:
        if not f.file:  # code scanning may refuse a result with no location
            continue
        result: dict[str, Any] = {
            "ruleId": f.rule,
            "level": _SARIF_LEVEL[f.severity],
            "message": {"text": f"{f.text}\nHelp: {f.hint}" if f.hint else f.text},
        }
        path = Path(f.file)
        uri = path.as_uri() if path.is_absolute() else quote_from_bytes(os.fsencode(prefix + path.as_posix()), safe="/")
        location: dict[str, Any] = {"artifactLocation": {"uri": uri}}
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
            for rule in sorted({r["ruleId"] for r in results})
        ],
    }
    return {
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        # positions counts code points; SARIF would read columns as UTF-16 units
        "runs": [{"tool": {"driver": driver}, "columnKind": "unicodeCodePoints", "results": results}],
    }


def _target(root: Path, path: str) -> str:
    """The repo-relative file an edit to ``path`` lands in: a symlinked manifest's target, as the diff names it."""
    root = root.resolve()
    file = (root / path).resolve()
    if not file.is_relative_to(root):
        msg = f"{path}: resolves outside the repo root, so write won't write it"
        raise CheckError(msg)
    return file.relative_to(root).as_posix()


def _diff(root: Path, texts: dict[str, str]) -> str:
    """The unified diff from each file to its new text, with git's ``a/`` and ``b/`` prefixes.

    A file write would create is diffed from ``/dev/null``, as git shows a new file.
    """
    import difflib  # noqa: PLC0415

    targets: dict[str, str] = {}
    for rel, new in texts.items():
        targets.setdefault(_target(root, rel), new)
    chunks = []
    for path, new in targets.items():
        file = root.resolve() / path
        exists = file.exists()
        # A patch line ends at LF, not at an embedded Unicode separator or a bare CR.
        old_lines = io.StringIO(file.read_bytes().decode("utf-8"), newline="\n").readlines() if exists else []
        new_lines = io.StringIO(new, newline="\n").readlines()
        before = _patch_name(f"a/{path}") if exists else "/dev/null"
        after = _patch_name(f"b/{path}")
        chunks.extend(
            line if line.endswith("\n") else f"{line}\n\\ No newline at end of file\n"
            for line in difflib.unified_diff(old_lines, new_lines, before, after)
        )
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


def _count(n: int, noun: str) -> str:
    return f"{n} {noun}{'' if n == 1 else 's'}"


def _colour(when: str) -> bool:
    """Colour by ``--color``, environment overrides, then whether stdout is a terminal."""
    if when != "auto":
        return when == "always"
    if os.environ.get("NO_COLOR"):
        return False
    if force := os.environ.get("FORCE_COLOR"):
        return force.lower() not in {"0", "false"}
    if os.environ.get("CLICOLOR_FORCE", "") not in {"", "0"}:
        return True
    if os.environ.get("CLICOLOR") == "0" or os.environ.get("TERM") == "dumb":
        return False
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
            _print(_envelope(rule=_rule_json(args.rule) | {"details": r.details, "help": r.help}))
            return 0
        _print(explain(args.rule), end="")
        return 0
    if args.format == "json":
        _print(rules_report())
        return 0
    width = max(map(len, RULES))
    for rule, r in RULES.items():
        _print(f"{rule:<{width}}  {r.severity:<7}  {r.summary}")
    return 0


# C0, C1, line separators, bidi overrides and lone surrogates (undecodable filename bytes): a file's ESC could
# retitle the terminal, and a bidi override could make a path read differently. Joiners and spaces stay, so names
# with ZWNJ, emoji ZWJ sequences or NBSP print as written.
def _printable(text: str, keep: str = "") -> str:
    """Escape terminal-unsafe characters in a diagnostic, except those the format escapes itself."""
    return UNSAFE.sub(lambda m: m[0] if m[0] in keep else _escape_char(m[0]), text)


def _escape_char(char: str) -> str:
    return f"\\x{ord(char):02x}" if ord(char) <= 0xFF else repr(char)[1:-1]


def _escape(text: str, *, property_: bool = False) -> str:
    """Escape for a workflow command; a property value also escapes ``:`` and ``,``."""
    text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    return text.replace(":", "%3A").replace(",", "%2C") if property_ else text


if __name__ == "__main__":
    entry()
