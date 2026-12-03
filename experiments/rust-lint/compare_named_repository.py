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


_CFF_AUTHORS = (
    "authors:\n  - given-names: Jordan\n    family-names: Example\n    orcid: https://orcid.org/0000-0002-1825-0097\n"
)
_PERSON = {
    "@type": "Person",
    "givenName": "Jordan",
    "familyName": "Example",
    "@id": "https://orcid.org/0000-0002-1825-0097",
}


def _author_payload(*authors: dict[str, str], cff: str = CFF + _CFF_AUTHORS) -> dict[str, dict[str, str]]:
    return _payload(cff=cff, codemeta=json.dumps(json.loads(CODEMETA) | {"author": authors}, indent=2) + "\n")


def _author_cases() -> list[dict[str, dict[str, str]]]:
    return [
        _author_payload(_PERSON),
        _author_payload(_PERSON | {"givenName": "Pat"}),
        _author_payload(_PERSON | {"@id": "https://orcid.org/0000-0002-1694-233X"}),
        _author_payload(_PERSON | {"familyName": "example"}),
        _author_payload({key: value for key, value in _PERSON.items() if key != "@id"}),
        _author_payload(_PERSON, {"@type": "Person", "givenName": "Pat", "familyName": "Other"}),
        _author_payload(_PERSON, cff=CFF),
        _author_payload(_PERSON, cff=CFF + _CFF_AUTHORS.replace("given-names: Jordan", "given-names: 0x100")),
        _payload(
            cff=CFF + _CFF_AUTHORS,
            codemeta=_author_payload(_PERSON | {"givenName": "Pat"})["files"][TARGET]
            .replace('"author":', '"auth\\u006fr":')
            .replace("\n", "\r\n"),
        ),
        _payload(cff=CFF + _CFF_AUTHORS),
    ]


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
    requests.extend(("check", data) for data in _author_cases())
    fallback = [
        ("write", _author_payload(_PERSON)),
        ("check", _author_payload(_PERSON | {"givenName": "Élie"})),
        ("check", _author_payload(_PERSON | {"givenName": "Lee Ann"})),
        ("check", _author_payload(_PERSON | {"@id": "#jordan"})),
        ("check", _author_payload(_PERSON | {"@type": "Organization"})),
        ("check", _author_payload(_PERSON, cff=CFF + _CFF_AUTHORS.replace("Jordan", "!!str Jordan"))),
        ("check", _author_payload(_PERSON, cff=CFF + _CFF_AUTHORS.replace("authors:", "authors: &names"))),
    ]
    fallback.extend(
        (operation, _payload(cff=f"{cff}# trailing{separator}title: Other\n"))
        for separator in ("\u2028", "\u2029")
        for operation, cff in (("check", CFF), ("check", CFF + _CFF_AUTHORS), ("write", CFF))
    )
    result = subprocess.run(  # noqa: S603 - explicitly selected local Rust example
        [executable.resolve()],
        input="".join(
            json.dumps({"operation": operation, "payload": data}) + "\n" for operation, data in [*requests, *fallback]
        ),
        capture_output=True,
        text=True,
        check=True,
        timeout=30,
    )
    outputs = [json.loads(line) for line in result.stdout.splitlines()]
    for (operation, data), actual in zip(requests, outputs[: len(requests)], strict=True):
        expected = run(operation, data)
        assert actual == expected, (operation, data, actual, expected)
    for (operation, data), actual in zip(fallback, outputs[len(requests) :], strict=True):
        assert actual is None, (operation, data, actual)
    print(f"named-input repository: {len(requests)} Rust/Python matches, {len(fallback)} fallbacks")  # noqa: T201


if __name__ == "__main__":
    _main(Path(sys.argv[1]))
