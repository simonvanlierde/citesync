"""Compare filesystem-free repository operations with the Python service."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
from pathlib import Path

from citesync.repository import run

SOURCE = "CITATION.cff"
TARGET = "codemeta.json"
CFF = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\nversion: 2.0.0\n"
CODEMETA = """{
  "@context": "https://w3id.org/codemeta/4.0",
  "@type": "SoftwareSourceCode",
  "name": "Clock study",
  "version": "1.0.0"
}
"""


def _payload(cff: str = CFF, codemeta: str = CODEMETA) -> dict[str, dict[str, str]]:
    return {"files": {SOURCE: cff, TARGET: codemeta}}


CASES = (
    _payload(),
    _payload(codemeta=CODEMETA.replace("1.0.0", "v2.0.0")),
    _payload(codemeta=CODEMETA.replace("Clock study", "Clock book")),
    _payload(codemeta=CODEMETA.rstrip().replace("\n", "\r\n")),
    _payload(cff=CFF.replace("version: 2.0.0\n", "")),
    _payload(codemeta=CODEMETA.replace(',\n  "version": "1.0.0"', "")),
    _payload(cff=CFF.replace("Clock study", "Étude des horloges")),
    _payload(
        cff=CFF + "abstract: Updated catalogue\n",
        codemeta=CODEMETA.replace('"version"', '"description": "Old catalogue",\n  "version"'),
    ),
    _payload(codemeta=CODEMETA.replace('  "version"', '  "versi\\u006fn"')),
    _payload(codemeta=CODEMETA.replace('  "version"', '  "softwareVersion"')),
)


def _init_payload(**fields: object) -> dict:
    record = {
        "@context": "https://w3id.org/codemeta/4.0",
        "@type": "SoftwareSourceCode",
        "name": "Clock study",
        "version": "2.0.0",
        "description": "Tools for clocks",
        "author": [{"@type": "Person", "givenName": "Jordan", "familyName": "Example"}],
    } | fields
    return {"source": TARGET, "files": {TARGET: json.dumps(record)}}


def _main(executable: Path) -> None:
    requests = [(operation, data) for data in CASES for operation in ("check", "write")]
    requests.extend(
        ("init", data)
        for data in (
            _init_payload(),
            _init_payload(name="Étude des horloges", author=[{"@type": "Person", "familyName": "Example"}]),
            _init_payload(
                author=[
                    {"@type": "Person", "givenName": "Jordan", "familyName": "Example"},
                    {"@type": "Person", "familyName": "Sample", "@id": "https://orcid.org/0000-0002-1825-0097"},
                ]
            ),
        )
    )
    result = subprocess.run(  # noqa: S603 - explicitly selected local Rust example
        [executable.resolve()],
        input="".join(json.dumps({"operation": operation, "payload": data}) + "\n" for operation, data in requests),
        capture_output=True,
        text=True,
        check=True,
        timeout=30,
    )
    outputs = [json.loads(line) for line in result.stdout.splitlines()]
    for (operation, data), actual in zip(requests, outputs, strict=True):
        expected = run(operation, data)
        assert actual == expected, (operation, data, actual, expected)
    print(f"named-input repository: {len(outputs)} Rust/Python results match")  # noqa: T201


if __name__ == "__main__":
    _main(Path(sys.argv[1]))
