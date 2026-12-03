"""Contract checks that need the console process and its real output streams."""

import io
import json
import os
import select
import signal
import subprocess
import sys
from contextlib import suppress
from pathlib import Path

import jsonschema
import pytest

from citesync import cli
from citesync.cli import _output_failed, _OutputError, _printable, _utf8_streams
from tests.conftest import OUTPUT_SCHEMA

COMMAND = [sys.executable, "-m", "citesync"]
OUTPUT_COMMANDS = [
    ["--help"],
    ["--version"],
    ["lint", "--help"],
    ["check", "--json", "--unknown"],
    ["rules", "--json"],
    ["lint", "--format", "jsonl", "missing.json"],
]


@pytest.mark.skipif(not Path("/dev/full").exists(), reason="requires /dev/full")
@pytest.mark.parametrize("args", OUTPUT_COMMANDS)
def test_full_stdout_is_an_output_error(tmp_path: Path, args: list[str]) -> None:
    with Path("/dev/full").open("wb") as stream:
        result = subprocess.run(  # noqa: S603 - fixed CLI
            [*COMMAND, *args], cwd=tmp_path, stdout=stream, stderr=subprocess.PIPE, check=False, timeout=5
        )
    assert result.returncode == 3
    assert result.stderr.startswith(b"citesync: cannot write stdout:")
    assert len(result.stderr.splitlines()) == 1


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX pipe and exit statuses")
@pytest.mark.parametrize("args", OUTPUT_COMMANDS)
def test_closed_stdout_is_quiet(tmp_path: Path, args: list[str]) -> None:
    reader, writer = os.pipe()
    os.close(reader)
    with os.fdopen(writer, "wb") as stream:
        result = subprocess.run(  # noqa: S603 - fixed CLI
            [*COMMAND, *args], cwd=tmp_path, stdout=stream, stderr=subprocess.PIPE, check=False, timeout=5
        )
    assert (result.returncode, result.stderr) == (141, b"")


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX shell redirections")
@pytest.mark.parametrize(("closed", "args"), [("1", ["rules"]), ("2", ["rules", "--json"]), ("2", ["check", "--x"])])
def test_a_stream_closed_by_the_shell_is_skipped(tmp_path: Path, closed: str, args: list[str]) -> None:
    """``2>&-`` leaves Python a None stream: the command still exits as it would with the stream open."""
    open_ = subprocess.run([*COMMAND, *args], cwd=tmp_path, capture_output=True, check=False, timeout=5)  # noqa: S603
    result = subprocess.run(  # noqa: S603 - fixed shell line, arguments passed as "$@"
        ["/bin/sh", "-c", f'"$@" {closed}>&-', "sh", *COMMAND, *args],
        cwd=tmp_path,
        capture_output=True,
        check=False,
        timeout=5,
    )
    assert result.returncode == open_.returncode
    assert (result.stdout if closed == "1" else result.stderr) == b""
    if closed == "2":
        assert result.stdout == open_.stdout


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX pipe and exit statuses")
def test_closed_stderr_on_a_usage_error_is_quiet(tmp_path: Path) -> None:
    reader, writer = os.pipe()
    os.close(reader)
    with os.fdopen(writer, "wb") as stream:
        result = subprocess.run(  # noqa: S603 - fixed CLI
            [*COMMAND, "check", "--unknown"],
            cwd=tmp_path,
            stdout=subprocess.PIPE,
            stderr=stream,
            check=False,
            timeout=5,
        )
    assert (result.returncode, result.stdout) == (141, b"")


@pytest.mark.parametrize(
    ("text", "shown"),
    [
        ("zahra\u200cmohammadi", "zahra\u200cmohammadi"),  # ZWNJ in a Persian name
        ("\U0001f469\u200d\U0001f52c", "\U0001f469\u200d\U0001f52c"),  # emoji ZWJ sequence
        ("van\xa0Dijk", "van\xa0Dijk"),
        ("a\x1b[31mb", "a\\x1b[31mb"),
        ("a\u2028b", "a\\u2028b"),
        ("evil\u202egnp.json", "evil\\u202egnp.json"),
        ("bad\udcffbyte", "bad\\udcffbyte"),
    ],
)
def test_only_terminal_unsafe_characters_are_escaped(text: str, shown: str) -> None:
    assert _printable(text) == shown


@pytest.mark.skipif(sys.platform == "win32", reason="the console exits 130 rather than dying by SIGINT on Windows")
def test_command_dies_of_sigint_after_ctrl_c(tmp_path: Path) -> None:
    """An open stdin keeps lint running after its first JSONL result so SIGINT reaches the real process."""
    command = [*COMMAND, "lint", "--format", "jsonl", "missing.json", "--files-from", "-"]
    with subprocess.Popen(  # noqa: S603 - fixed CLI
        command, cwd=tmp_path, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    ) as proc:
        assert proc.stdout is not None
        try:
            assert select.select([proc.stdout], [], [], 5)[0]
            assert json.loads(proc.stdout.readline())["file"] == "missing.json"
            proc.send_signal(signal.SIGINT)
            assert proc.wait(timeout=5) == -signal.SIGINT
            out, err = proc.communicate(timeout=5)
        finally:
            if proc.poll() is None:
                proc.kill()
    assert (out, err) == (b"", b"citesync: interrupted\n")


@pytest.mark.skipif(sys.platform == "win32", reason="requires POSIX pipe and SIGINT")
def test_sigint_during_final_flush_abandons_output() -> None:
    reader, writer = os.pipe()
    script = """\
import os
import sys
from citesync import cli

flush = cli._flush
def ready(stream):
    if stream is sys.stdout:
        os.write(2, b"ready\\n")
    flush(stream)

cli._flush = ready
cli.entry()
"""
    try:
        with os.fdopen(writer, "wb") as stream:
            os.set_blocking(writer, False)
            with suppress(BlockingIOError):
                while True:
                    os.write(writer, b"x" * 4096)
            with suppress(BlockingIOError):
                while True:
                    os.write(writer, b"x")
            os.set_blocking(writer, True)
            with subprocess.Popen(  # noqa: S603 - fixed CLI
                [sys.executable, "-c", script, "--version"], stdout=stream, stderr=subprocess.PIPE
            ) as proc:
                assert proc.stderr is not None
                try:
                    assert select.select([proc.stderr], [], [], 5)[0]
                    assert proc.stderr.readline() == b"ready\n"
                    proc.send_signal(signal.SIGINT)
                    assert proc.wait(timeout=5) == -signal.SIGINT
                    assert proc.stderr.read() == b"citesync: interrupted\n"
                finally:
                    if proc.poll() is None:
                        proc.kill()
    finally:
        os.close(reader)


def test_utf8_streams_emit_lf_even_on_a_translating_stream(monkeypatch: pytest.MonkeyPatch) -> None:
    with io.BytesIO() as raw, io.TextIOWrapper(raw, encoding="utf-8", newline="\r\n") as out:
        monkeypatch.setattr(sys, "stdout", out)
        _utf8_streams()
        out.write("citesync 🧪\n")
        out.flush()
        assert raw.getvalue() == "citesync 🧪\n".encode()


@pytest.mark.parametrize(
    ("flag", "value"),
    [("--source", "notes.txt"), ("--dataset-codemeta", "codemeta.json"), ("--dataset-license", " ")],
)
def test_invalid_override_is_json_usage_error_before_config(tmp_path: Path, flag: str, value: str) -> None:
    (tmp_path / "citesync.toml").write_text("bad TOML }", encoding="utf-8")
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, "check", "--json", flag, value], cwd=tmp_path, capture_output=True, check=False, timeout=5
    )
    report = json.loads(result.stdout)
    jsonschema.validate(report, OUTPUT_SCHEMA)
    assert (result.returncode, result.stderr) == (2, b"")
    assert flag in report["errors"][0]["message"]
    assert report["errors"][0]["help"] == "see `citesync check --help`"


@pytest.mark.parametrize(("args", "code"), [(["check", "--root"], 2), (["lint", "--files-from"], 3)])
def test_bad_path_is_escaped_in_display_diagnostics(tmp_path: Path, args: list[str], code: int) -> None:
    path = "bad\nname\u202e.json"
    proc = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, *args, path], cwd=tmp_path, capture_output=True, check=False, timeout=5
    )
    assert proc.returncode == code
    assert b"bad\\x0aname\\u202e.json" in proc.stderr


@pytest.mark.parametrize(
    ("command", "example"),
    [
        ("check", "--json"),
        ("lint", "corpus/ --format jsonl"),
        ("write", "--diff"),
        ("init", "--diff"),
        ("export", "--format bibtex"),
        ("cite", "arXiv:1706.03762"),
        ("config", "--json"),
        ("rules", "--json"),
        ("explain", "version-mismatch"),
    ],
)
def test_leaf_help_has_its_own_example(tmp_path: Path, command: str, example: str) -> None:
    env = os.environ | {"HOME": str(tmp_path), "XDG_CONFIG_HOME": str(tmp_path), "NO_COLOR": "1", "COLUMNS": "80"}
    env["TERM"] = "dumb"
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, command, "--help"], cwd=tmp_path, env=env, capture_output=True, check=False, timeout=5
    )
    assert (result.returncode, result.stderr) == (0, b"")
    assert f"  citesync {command} {example}".encode() in result.stdout


@pytest.mark.parametrize("command", ["write", "init"])
def test_diff_usage_names_json_and_points_to_the_command_help(command: str) -> None:
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, command, "--diff", "--json"], capture_output=True, check=False, timeout=5
    )
    report = json.loads(result.stdout)
    assert (result.returncode, result.stderr) == (2, b"")
    assert "--json" in report["errors"][0]["message"]
    assert report["errors"][0]["help"] == f"see `citesync {command} --help`"


@pytest.mark.parametrize("fmt", ["github", "sarif"])
def test_diff_with_a_non_text_format_is_a_usage_error(fmt: str) -> None:
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, "write", "--diff", "--format", fmt], capture_output=True, check=False, timeout=5
    )
    assert (result.returncode, result.stdout) == (2, b"")
    assert b"cannot be combined with --json or a non-text --format" in result.stderr


def test_write_help_keeps_exit_codes_config_and_docs() -> None:
    result = subprocess.run([*COMMAND, "write", "--help"], capture_output=True, check=True, timeout=5)  # noqa: S603
    for line in (b"exit codes:", b"with write --diff", b"config: the first of citesync.toml", b"docs: https://"):
        assert line in result.stdout


@pytest.mark.parametrize("as_json", [False, True])
def test_an_unknown_option_points_to_its_subcommand(*, as_json: bool) -> None:
    args = ["check", "--unknown", *(["--json"] if as_json else [])]
    result = subprocess.run([*COMMAND, *args], capture_output=True, check=False, timeout=5)  # noqa: S603
    assert result.returncode == 2
    if as_json:
        assert json.loads(result.stdout)["errors"][0]["help"] == "see `citesync check --help`"
    else:
        assert result.stderr.startswith(b"usage: citesync check ")


@pytest.mark.parametrize("as_json", [False, True])
def test_an_unknown_root_option_points_to_the_root_command(*, as_json: bool) -> None:
    args = ["--unknown", "check", *(["--json"] if as_json else [])]
    result = subprocess.run([*COMMAND, *args], capture_output=True, check=False, timeout=5)  # noqa: S603
    assert result.returncode == 2
    if as_json:
        assert json.loads(result.stdout)["errors"][0]["help"] == "see `citesync --help`"
    else:
        assert result.stderr.startswith(b"usage: citesync [-h]")


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX shell redirection")
def test_files_from_reports_stdin_closed_by_the_shell() -> None:
    result = subprocess.run(  # noqa: S603
        ["/bin/sh", "-c", '"$@" <&-', "sh", *COMMAND, "lint", "--files-from", "-", "--json"],
        capture_output=True,
        check=False,
        timeout=5,
    )
    assert (result.returncode, result.stderr) == (3, b"")
    assert "-: cannot read the list of paths" in json.loads(result.stdout)["errors"][0]["message"]


@pytest.mark.skipif(sys.platform == "win32", reason="requires POSIX SIGTERM")
def test_sigterm_runs_cleanup_before_exit(tmp_path: Path) -> None:
    original = tmp_path / "codemeta.json"
    original.write_text("before", encoding="utf-8")
    script = """\
import os
import signal
import sys
from pathlib import Path
from citesync import cli, write

def stop(*args):
    os.kill(os.getpid(), signal.SIGTERM)

def work():
    write.shutil.copymode = stop
    write._replace(Path(sys.argv[1]), {"codemeta.json": "after"})

cli.main = work
cli.entry()
"""
    result = subprocess.run(  # noqa: S603
        [sys.executable, "-c", script, str(tmp_path)], capture_output=True, check=False, timeout=5
    )
    assert result.returncode == 143
    assert list(tmp_path.iterdir()) == [original]
    assert original.read_text(encoding="utf-8") == "before"


@pytest.mark.parametrize(
    ("option", "value", "as_json", "message"),
    [
        ("--preferred", None, True, "requires a GitHub repository URL"),
        ("--openalex", "W1234", False, "requires --json"),
        ("--save-responses", ".", True, "requires a new directory"),
    ],
)
def test_cite_usage_errors(
    option: str,
    value: str | None,
    message: str,
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
    monkeypatch: pytest.MonkeyPatch,
    *,
    as_json: bool,
) -> None:
    monkeypatch.chdir(tmp_path)

    def unexpected_citation(_args: object) -> int:
        pytest.fail("invalid options should not reach citation lookup")

    monkeypatch.setattr(cli, "_cite", unexpected_citation)
    args = [option, *([] if value is None else [value]), *(["--json"] if as_json else [])]
    with pytest.raises(SystemExit) as exc:
        cli.main(["cite", "10.12345/Paper", *args])
    assert exc.value.code == 2
    out, err = capsys.readouterr()
    if as_json:
        report = json.loads(out)
        jsonschema.validate(report, OUTPUT_SCHEMA)
        assert f"{option} {message}" in report["errors"][0]["message"]
        assert report["errors"][0]["help"] == "see `citesync cite --help`"
        assert not err
    else:
        assert f"{option} {message}" in err
        assert not out


def test_output_failure_also_flushes_and_discards_the_other_stream(monkeypatch: pytest.MonkeyPatch) -> None:
    discarded: list[object] = []
    flushed: list[object] = []

    def fail_flush(stream: object) -> None:
        flushed.append(stream)
        raise _OutputError(BrokenPipeError(), stderr=stream is sys.stderr)

    monkeypatch.setattr(cli, "_flush", fail_flush)
    monkeypatch.setattr(cli, "_discard", discarded.append)
    assert _output_failed(_OutputError(BrokenPipeError(), stderr=True)) == 141
    assert flushed == [sys.stdout]
    assert discarded == [sys.stderr, sys.stdout]


@pytest.mark.parametrize("args", [["--help"], ["--version"], ["rules", "--json"]])
def test_lightweight_commands_do_not_import_metadata_readers(args: list[str]) -> None:
    script = """
import sys
from citesync.cli import main
try:
    main(sys.argv[1:])
finally:
    assert "citesync.check" not in sys.modules
    assert "citesync.formats" not in sys.modules
    assert "ruamel.yaml" not in sys.modules
"""
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [sys.executable, "-c", script, *args], capture_output=True, check=False, timeout=5
    )
    assert result.returncode == 0, result.stderr.decode()


@pytest.mark.skipif(sys.platform == "win32", reason="POSIX shell redirection")
def test_generate_reports_stdin_closed_by_the_shell() -> None:
    result = subprocess.run(  # noqa: S603 - fixed CLI
        ["/bin/sh", "-c", '"$@" <&-', "sh", *COMMAND, "generate", "-"],
        capture_output=True,
        check=False,
        timeout=5,
    )
    assert (result.returncode, result.stderr) == (3, b"")
    assert json.loads(result.stdout)["errors"][0]["message"] == (
        "cannot read generation request: standard input is closed"
    )


def test_generate_reads_utf8_stdin_independently_of_the_locale() -> None:
    payload = '{"details": {"title": "Métodos"}, "draft": true}'.encode()
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, "generate", "-"],
        input=payload,
        env=os.environ | {"PYTHONIOENCODING": "latin1"},
        capture_output=True,
        check=False,
        timeout=5,
    )
    assert (result.returncode, result.stderr) == (0, b"")
    assert json.loads(json.loads(result.stdout)["draft"])["name"] == "Métodos"
