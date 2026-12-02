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

from citesync.cli import _utf8_streams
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


def test_diff_usage_names_json_and_points_to_write_help() -> None:
    result = subprocess.run(  # noqa: S603 - fixed CLI
        [*COMMAND, "write", "--diff", "--json"], capture_output=True, check=False, timeout=5
    )
    report = json.loads(result.stdout)
    assert (result.returncode, result.stderr) == (2, b"")
    assert "--json" in report["errors"][0]["message"]
    assert report["errors"][0]["help"] == "see `citesync write --help`"
