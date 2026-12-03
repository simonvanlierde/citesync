"""Compare the Rust citation-generation core with the Python playground."""

# ruff: noqa: INP001, S101

import json
import subprocess
import sys
from pathlib import Path
from typing import Any

from citesync.playground import generate

CONTEXT = "https://w3id.org/codemeta/4.0"
AUTHOR = {"@type": "Person", "givenName": "Jordan", "familyName": "Example"}
ORCID = "https://orcid.org/0000-0002-1825-0097"


def _request(**fields: object) -> dict[str, Any]:
    document = {"@context": CONTEXT, "@type": "SoftwareSourceCode", "name": "Clock study", "author": [AUTHOR]} | fields
    return {"filename": "codemeta.json", "text": json.dumps(document)}


def _main(executable: Path) -> None:
    base = _request()
    simple = {"filename": base["filename"], "text": base["text"].replace(", ", ",\r\n  ") + "\r\n"}
    accepted = [
        base,
        simple,
        {"text": base["text"]},
        _request(name="clock-study", version="2.0.0", description="Tools for clocks"),
        _request(name="Étude des horloges", author=[AUTHOR | {"givenName": "Élie", "familyName": "Testé"}]),
        _request(
            name="Clock study - edition",
            version="5.10.0",
            author=[AUTHOR, AUTHOR | {"givenName": "Lee Ann", "familyName": "Van Example"}],
        ),
        _request(
            name="clock-study",
            version="2.0.0",
            description="Local draft Zürich",
            license="MIT",
            keywords=["Clock study", "Timing"],
        ),
        _request(license="https://spdx.org/licenses/MIT"),
        _request(author=[AUTHOR | {"@id": ORCID}]),
        _request(
            author=[
                AUTHOR | {"@id": ORCID},
                AUTHOR | {"givenName": "Lee Ann", "@id": ORCID},
                AUTHOR | {"@id": "https://orcid.org/0000-0002-1694-233X"},
                AUTHOR | {"familyName": "Other"},
            ],
        )
        | {"archive": True},
        base | {"archive": True},
        base | {"draft": False, "edit": False, "archive": False},
    ]
    declined = [
        base | {"names": []},
        base | {"edit": True},
        base | {"draft": True},
        base | {"details": {}},
        base | {"archive": 1},
        base | {"filename": "CITATION.cff"},
        base | {"filename": False},
        base | {"text": base["text"].replace('"name":', '"name": "first name", "name":')},
        base | {"text": base["text"].replace('"givenName":', '"givenName": "Pat", "givenName":')},
        base | {"text": "{broken"},
        _request(**{"@context": "https://w3id.org/codemeta/3.0"}),
        _request(**{"@type": "Dataset"}),
        _request(version="v2.0"),
        _request(version="9999999999999999999999999999.1.1"),
        _request(description="Tools   for clocks"),
        _request(license="Apache-2.0"),
        _request(license="https://spdx.org/licenses/MIT.html"),
        _request(codeRepository="https://example.com/example/clock-study"),
        _request(codeRepository="https://example.com/example/clock-study.git"),
        _request(codeRepository="ssh://git@example.com:2222/example/clock-study"),
        _request(keywords=["Clock Study", "clock study"]),
        _request(keywords=[]),
        _request(author=[{"@type": "Person", "name": "Jordan Example"}]),
        _request(author=[AUTHOR | {"@id": ORCID.replace("https:", "http:")}]),
        _request(author=[AUTHOR | {"@id": "https://orcid.org/0000-0002-1694-233x"}]),
        _request(author=[AUTHOR | {"@id": ORCID.rsplit("/", 1)[-1]}]),
        _request(author=[AUTHOR | {"@id": "#author"}]),
        _request(author=[AUTHOR | {"@id": "https://orcid.org/not-an-id"}]),
    ]
    result = subprocess.run(  # noqa: S603 - explicitly selected local Rust example
        [executable.resolve()],
        input="".join(json.dumps(case) + "\n" for case in [*accepted, *declined]),
        capture_output=True,
        text=True,
        check=True,
        timeout=30,
    )
    outputs = [json.loads(line) for line in result.stdout.splitlines()]
    assert len(outputs) == len(accepted) + len(declined), outputs
    for request, actual in zip(accepted, outputs[: len(accepted)], strict=True):
        expected = generate(request)
        expected.pop("zip", None)
        assert actual == expected, (request, actual, expected)
        assert list(actual["files"]) == list(expected["files"]), request
    for request, actual in zip(declined, outputs[len(accepted) :], strict=True):
        assert actual is None, (request, actual)
    print(f"generation core: {len(accepted)} exact Python results, {len(declined)} fallbacks")  # noqa: T201


if __name__ == "__main__":
    _main(Path(sys.argv[1]))
