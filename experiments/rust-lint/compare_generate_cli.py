"""Compare complete Rust and Python generation results and ZIP entry bytes."""

# ruff: noqa: INP001, S101

import base64
import io
import json
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

from citesync.playground import generate

CONTEXT = "https://w3id.org/codemeta/4.0"
AUTHOR = {"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}
RECORD = {
    "@context": CONTEXT,
    "@type": "SoftwareSourceCode",
    "name": "lensgrind",
    "version": "2.1.0",
    "description": "Tools for clocks",
    "author": [AUTHOR],
}


def _request(record: dict, **fields: object) -> dict:
    return {"filename": "codemeta.json", "text": json.dumps(record, ensure_ascii=False), **fields}


def _zip_members(value: str) -> list[tuple[str, bytes]]:
    with zipfile.ZipFile(io.BytesIO(base64.b64decode(value, validate=True))) as bundle:
        return [(name, bundle.read(name)) for name in bundle.namelist()]


def _main(executable: Path) -> None:
    supported = [
        _request(RECORD),
        _request(RECORD, archive=True),
        _request(
            RECORD | {"author": [AUTHOR | {"@id": "https://orcid.org/0000-0002-1825-0097"}]},
            archive=True,
        ),
        _request(RECORD | {"description": "Étude des horloges", "name": "clock-study"}),
        _request({key: value for key, value in RECORD.items() if key != "description"}),
    ]
    fallback = [
        _request(RECORD, filename="CITATION.cff"),
        _request(RECORD | {"@context": CONTEXT.replace("4.0", "3.0")}),
        _request(RECORD | {"@type": "Dataset"}),
        _request(RECORD | {"author": [{"@type": "Person", "name": "Ada Lovelace"}]}),
        _request(RECORD, names=[{"given": "Ada", "family": "Lovelace"}]),
        _request(RECORD, text="{"),
        _request(RECORD, archive="invalid"),
        _request(RECORD | {"version": "9999999999999999999999999999.1.1"}),
        _request(RECORD | {"codeRepository": "https://example.com/example/lensgrind"}),
        {"details": {"title": "Clock study"}},
    ]
    exe = executable.resolve()
    for data in supported:
        expected = generate(data)
        result = _run(exe, ["-"], data)
        assert result.returncode == 0, result
        assert not result.stderr, result
        actual = json.loads(result.stdout)
        if data.get("archive"):
            assert _zip_members(actual.pop("zip")) == _zip_members(expected.pop("zip")), data
        else:
            assert result.stdout == json.dumps(expected, ensure_ascii=True, indent=2) + "\n", data
        assert actual == expected, (data, actual, expected)
        assert list(actual["files"]) == list(expected["files"]), data
        assert list(actual["templates"]) == list(expected["templates"]), data
    for data in fallback:
        result = _run(exe, ["-"], data)
        assert result.returncode == 3, result
        assert not result.stderr, result
        [error] = json.loads(result.stdout)["errors"]
        assert error["message"] == "request is outside the Rust generation preview", result
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "request.json"
        request = _request(RECORD)
        path.write_text(json.dumps(request), encoding="utf-8")
        result = _run(exe, [str(path)])
        assert result.returncode == 0, result
        assert json.loads(result.stdout) == generate(request), result
        path.write_text("{", encoding="utf-8")
        result = _run(exe, [str(path)])
        assert result.returncode == 3, result
        assert "cannot read generation request" in result.stdout, result
    usage = _run(exe, [])
    assert usage.returncode == 2, usage
    assert json.loads(usage.stdout)["errors"], usage
    help_result = _run(exe, ["--help"])
    assert help_result.returncode == 0, help_result
    assert "CodeMeta 4.0" in help_result.stdout, help_result
    print(f"generation: {len(supported)} exact Rust/Python results and {len(fallback)} explicit fallbacks")  # noqa: T201


def _run(executable: Path, args: list[str], payload: dict | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(  # noqa: S603 - explicitly selected local Rust command
        [executable, "generate", *args],
        input="" if payload is None else json.dumps(payload),
        capture_output=True,
        text=True,
        check=False,
        timeout=30,
    )


if __name__ == "__main__":
    _main(Path(sys.argv[1]))
