"""Citation capture and replay agree across the CLI and JSON adapter."""

import json
from asyncio import run
from base64 import b64decode, b64encode
from pathlib import Path

import pytest
from jsonschema import Draft202012Validator

from citesync.cite import cite_request
from citesync.cli import main
from citesync.errors import CheckError
from tests.conftest import OUTPUT_SCHEMA

_IDENTIFIER = "10.12345/Example"
_URL = "https://api.crossref.org/works/10.12345%2FExample"
_BODY = json.dumps({"message": {"DOI": _IDENTIFIER, "title": ["Lens calibration"], "type": "journal-article"}}).encode()


async def _fetch(url: str) -> tuple[int, bytes]:
    assert url == _URL
    return 200, _BODY


def test_cite_capture_and_replay(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    def no_fetch(url: str) -> tuple[int, bytes]:
        pytest.fail(f"unexpected CLI request to {url}")

    monkeypatch.setattr("citesync.cite_http.fetch", no_fetch)
    options = {"identifier": _IDENTIFIER, "format": "csl-json"}
    result = run(cite_request(options | {"capture": True}, _fetch))
    capture = result.pop("capture")
    assert isinstance(capture, dict)
    assert b64decode(capture["files"]["response-1.bin"]) == _BODY

    # A capture from the API can be used as an ordinary CLI capture directory.
    (tmp_path / "responses.json").write_text(json.dumps(capture["manifest"]), encoding="utf-8")
    (tmp_path / "response-1.bin").write_bytes(_BODY)
    assert main(["cite", _IDENTIFIER, "--json", "--format", "csl-json", "--replay", str(tmp_path)]) == 0
    cli_result = json.loads(capsys.readouterr().out)
    assert cli_result == json.loads(json.dumps(result))

    async def no_async_fetch(url: str) -> tuple[int, bytes]:
        pytest.fail(f"unexpected network request to {url}")

    portable = tmp_path / "citation-capture.json"
    portable.write_text(json.dumps(capture), encoding="utf-8")
    assert main(["cite", _IDENTIFIER, "--json", "--format", "csl-json", "--replay", str(portable)]) == 0
    assert json.loads(capsys.readouterr().out) == cli_result

    assert run(cite_request(options | {"replay": capture}, no_async_fetch)) == result

    capture["files"]["response-1.bin"] = b64encode(_BODY + b" ").decode()
    with pytest.raises(CheckError, match="checksum differs"):
        run(cite_request(options | {"replay": capture}, no_async_fetch))


def test_cite_requires_explicit_transport() -> None:
    with pytest.raises(CheckError, match="replay"):
        run(cite_request({"identifier": _IDENTIFIER}))


@pytest.mark.parametrize(
    ("payload", "message"),
    [
        ({"format": "apa"}, "format"),
        ({"preferred": True}, "GitHub"),
        ({"openalex": "https://example.org/W1"}, "OpenAlex work ID"),
        ({"capture": True, "replay": {}}, "capture or replay"),
        ({"replay": {"manifest": None, "files": {}}}, "read citation capture"),
    ],
)
def test_cite_refuses_invalid_request(payload: dict[str, object], message: str) -> None:
    with pytest.raises(CheckError, match=message):
        run(cite_request({"identifier": _IDENTIFIER} | payload, _fetch))


def test_cite_callback_cannot_redirect() -> None:
    async def redirect(url: str) -> tuple[int, bytes]:
        assert url == _URL
        return 301, b""

    with pytest.raises(CheckError, match="crossref reports the resource moved"):
        run(cite_request({"identifier": _IDENTIFIER}, redirect))


def test_cli_captures_for_browser_replay(monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
    def fetch(url: str) -> tuple[int, bytes]:
        assert url == _URL
        return 200, _BODY

    monkeypatch.setattr("citesync.cite_http.fetch", fetch)
    assert main(["cite", _IDENTIFIER, "--json", "--capture"]) == 0
    cli_result = json.loads(capsys.readouterr().out)
    Draft202012Validator(OUTPUT_SCHEMA).validate(cli_result)
    result = run(cite_request({"identifier": _IDENTIFIER, "replay": cli_result}))
    cli_result.pop("capture")
    assert cli_result == json.loads(json.dumps(result))


@pytest.mark.parametrize(
    ("arguments", "error"),
    [
        (["--capture"], "--capture requires --json"),
        (["--json", "--capture", "--save-responses", "output"], "not allowed with argument"),
        (["--json", "--capture", "--replay", "."], "not allowed with argument"),
        (["--json", "--replay", "missing.json"], "not a capture file or directory"),
    ],
)
def test_cli_cite_capture_usage(arguments: list[str], error: str, capsys: pytest.CaptureFixture[str]) -> None:
    with pytest.raises(SystemExit) as exc:
        main(["cite", _IDENTIFIER, *arguments])
    assert exc.value.code == 2
    captured = capsys.readouterr()
    assert error in (captured.out or captured.err)


def test_cli_refuses_oversized_portable_capture(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setattr("citesync.cite_http.MAX_CAPTURE_BYTES", 10)
    path = tmp_path / "capture.json"
    path.write_text('{"files":{}}', encoding="utf-8")
    assert main(["cite", _IDENTIFIER, "--json", "--replay", str(path)]) == 3
    assert "capture exceeds" in json.loads(capsys.readouterr().out)["errors"][0]["message"]


@pytest.mark.parametrize(
    ("response_files", "message"),
    [
        ({"response-1.bin": "!!!!"}, "cannot read citation capture"),
        ({"response-1.bin": 7}, "expected a base64 citation response"),
        ({}, "cannot read citation capture"),
        ({"response-1.bin": "a" * 100}, "expected a base64 citation response"),
        ({"response-1.bin": b64encode(b"a" * 11).decode()}, "citation response exceeds"),
    ],
)
def test_replay_rejects_bad_response_files(response_files: dict, message: str, monkeypatch: pytest.MonkeyPatch) -> None:
    options = {"identifier": _IDENTIFIER}
    saved = run(cite_request(options | {"capture": True}, _fetch))
    capture = saved["capture"]
    assert isinstance(capture, dict)
    capture["files"] = response_files
    monkeypatch.setattr("citesync.cite_http.MAX_RESPONSE_BYTES", 10)
    with pytest.raises(CheckError, match=message):
        run(cite_request(options | {"replay": capture}))
