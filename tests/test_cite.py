import json
import os
import stat
from collections.abc import Callable
from pathlib import Path
from typing import Any, NoReturn
from urllib.parse import quote

import jsonschema
import pytest
from hypothesis import given
from hypothesis import strategies as st

from citesync.cite_sources import _given_family, _kind, _preferred, _publication_date, doi
from citesync.cli import main
from citesync.codecs import doi_decode
from citesync.errors import CheckError
from citesync.formats import Person, codemeta_is_dataset
from citesync.mapping import load_mapping
from tests.conftest import OUTPUT_SCHEMA


def test_cite_crossref_cli(monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]):
    url = "https://api.crossref.org/works/10.12345%2FExample"

    def fetch(request_url: str) -> tuple[int, bytes]:
        assert request_url == url
        return 200, json.dumps(
            {
                "message": {
                    "DOI": "10.12345/Example",
                    "title": ["Paper about lens calibration"],
                    "type": "journal-article",
                    "author": [{"given": "Ada", "family": "Valence", "ORCID": "https://orcid.org/0000-0002-1825-0097"}],
                    "published": {"date-parts": [[2025, 4]]},
                }
            }
        ).encode()

    monkeypatch.setattr("citesync.cite_http.fetch", fetch)
    assert main(["cite", "https://doi.org/10.12345%2FExample", "--format", "csl-json"]) == 0
    output = json.loads(capsys.readouterr().out)[0]
    assert output["type"] == "article-journal"
    assert output["DOI"] == "10.12345/Example"
    assert output["issued"] == {"date-parts": [[2025, 4]]}


_ARXIV_DATACITE = "https://api.datacite.org/dois/10.48550%2FarXiv.2510.01234"


def provider_responses() -> dict[str, tuple[int, bytes]]:
    crossref = "https://api.crossref.org/works/"
    datacite = "https://api.datacite.org/dois/"
    work = "https://api.openalex.org/works/W1234"
    revision = "d" * 40
    payloads = {
        crossref + "10.12345%2FPaper": {
            "message": {
                "DOI": "10.12345/Paper",
                "title": ["Lens calibration with open instruments"],
                "type": "journal-article",
                "author": [
                    {
                        "given": "Ada",
                        "family": "Valence",
                        "ORCID": "https://orcid.org/0000-0002-1825-0097",
                        "role": [{"vocabulary": "credit", "role": "software"}],
                    },
                    {"name": "Lens Methods Group"},
                ],
                "contributor": [{"given": "Magda", "family": "Moon"}],
                "editor": [{"family": "Asher"}],
                "license": [
                    {"content-version": "am", "URL": "https://creativecommons.org/licenses/by/4.0/"},
                    {"content-version": "tdm", "URL": "https://example.org/tdm"},
                ],
                "container-title": ["Journal of Lens Methods"],
                "published": {"date-parts": [[2025, 4, 9]]},
            }
        },
        work: {
            "id": "https://openalex.org/W1234",
            "doi": "https://doi.org/10.12345/Paper",
            "authorships": [
                {
                    "author": {"id": "https://openalex.org/A1234", "orcid": "https://orcid.org/0000-0002-1825-0097"},
                    "contributor_roles": [
                        {"id": "https://openalex.org/contributor-roles/software", "display_name": "Software"}
                    ],
                },
                {"author": None, "raw_author_name": "A. Valence", "contributor_roles": []},
            ],
        },
        work + "/references": {
            "references": [
                {"raw_reference_string": "Lens calibration data", "raw_doi": "10.12345/Data", "work_id": None},
                {
                    "raw_reference_string": "Lens software release",
                    "raw_doi": "10.12345/Software",
                    "work_id": "https://openalex.org/W4567",
                },
                {"raw_reference_string": "Laboratory notebook with no identifier", "raw_doi": None, "work_id": None},
            ]
        },
        "https://api.github.com/repos/lens-methods/lens-calibration/commits?per_page=1": [{"sha": revision}],
    }
    for suffix, kind, title in [
        ("Software", "Software", "Lens calibration software"),
        ("Data", "Dataset", "Lens calibration data"),
    ]:
        payloads[datacite + "10.12345%2F" + suffix] = {
            "data": {
                "attributes": {
                    "doi": "10.12345/" + suffix,
                    "types": {"resourceTypeGeneral": kind},
                    "titles": [{"title": title}],
                    "publicationYear": 2025,
                    "version": "1.2.0",
                    "url": "https://example.org/releases/" + suffix,
                    "creators": [{"name": "Lens Methods Group", "nameType": "Organizational"}],
                    "relatedIdentifiers": [
                        {
                            "relatedIdentifier": "10.12345/Concept",
                            "relatedIdentifierType": "DOI",
                            "relationType": "IsVersionOf",
                        }
                    ],
                }
            }
        }

    result = {url: (200, json.dumps(data).encode()) for url, data in payloads.items()}
    result[crossref + "10.12345%2FSoftware"] = (404, b"")
    result[crossref + "10.12345%2FData"] = (404, b"")
    result[f"https://raw.githubusercontent.com/lens-methods/lens-calibration/{revision}/CITATION.cff"] = (
        200,
        b"""cff-version: 1.2.0
message: Please cite this software.
type: software
title: Lens calibration software
doi: 10.12345/Software
authors:
  - name: Lens Methods Group
preferred-citation:
  type: article
  title: Lens calibration with open instruments
  doi: 10.12345/Paper
  journal: Journal of Lens Methods
  volume: 12
  issue: 4
  start: 3
  end: 9
  year: 2025
  authors:
    - given-names: Ada
      family-names: Valence
      orcid: https://orcid.org/0000-0002-1825-0097
""",
    )
    result["https://export.arxiv.org/api/query?id_list=2510.01234v2"] = (
        200,
        b"""<feed xmlns="http://www.w3.org/2005/Atom" xmlns:arxiv="http://arxiv.org/schemas/atom">
<entry><id>http://arxiv.org/abs/2510.01234</id><title>Lens calibration with open instruments</title>
<published>2025-10-09T00:00:00Z</published><author><name>Ada Valence</name></author>
<arxiv:doi>10.12345/Paper</arxiv:doi><arxiv:primary_category term="physics.ins-det"/>
<link rel="alternate" href="https://arxiv.org/abs/2510.01234v2"/></entry></feed>""",
    )
    result[_ARXIV_DATACITE] = (404, b"")
    return result


@pytest.fixture
def responses() -> dict[str, tuple[int, bytes]]:
    return provider_responses()


def test_shared_citation_example(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    library = tmp_path / "capture"
    args = ["cite", "10.12345/Paper", "--json", "--openalex", "W1234"]
    assert main([*args, "--save-responses", str(library)]) == 0
    paper = json.loads(capsys.readouterr().out)
    assert [author["name"] for author in paper["work"]["record"]["author"]] == ["Ada Valence", "Lens Methods Group"]
    assert [person["name"] for person in paper["work"]["record"]["contributor"]] == ["Magda Moon"]
    assert "license" not in paper["work"]["record"]
    author = paper["work"]["record"]["author"][0]
    assert author["orcid"] == "0000-0002-1825-0097"
    assert paper["work"]["attribution"][0]["roles"] == [{"vocabulary": "credit", "role": "software"}]
    observed = paper["openalex"]["authorships"][0]
    assert observed["orcid"].endswith(author["orcid"])
    assert observed["contributor_roles"][0]["display_name"] == "Software"
    matrix_path = Path(__file__).parent / "contracts/contributions/matrix-attribution.json"
    matrix = json.loads(matrix_path.read_text(encoding="utf-8"))
    matrix_claim = next(item for item in matrix["author"] if item.get("schema:author") == observed["orcid"])
    assert matrix_claim["roleName"].rstrip("/").rsplit("/", 1)[-1] == "software"
    assert paper["openalex"]["references"][-1]["work_id"] is None

    for release_doi, kind in [("10.12345/Software", "software"), ("10.12345/Data", "dataset")]:
        assert main(["cite", release_doi, "--json", "--format", "ris"]) == 0
        release = json.loads(capsys.readouterr().out)
        assert release["work"]["kind"] == kind
        assert release["work"]["record"]["version"] == "1.2.0"
        assert release["work"]["record"]["author"][0]["organization"]
        assert release["work"]["related"]["isVersionOf"] == ["10.12345/Concept"]
        assert "openalex" not in release

    assert main(["cite", "https://arxiv.org/abs/2510.01234v2", "--json"]) == 0
    preprint = json.loads(capsys.readouterr().out)
    assert preprint["work"]["kind"] == "preprint"
    assert preprint["work"]["record"]["arxiv"] == "2510.01234v2"
    assert preprint["work"]["related"]["journalDoi"] == "10.12345/Paper"
    assert "identifier" not in preprint["work"]["record"]
    assert "primaryClass = {physics.ins-det}" in preprint["citation"]["text"]
    assert "author = {{Valence}, {Ada}}" in preprint["citation"]["text"]

    def offline(url: str) -> NoReturn:
        pytest.fail(f"offline replay tried to fetch {url}")

    monkeypatch.setattr("citesync.cite_http.fetch", offline)
    assert main([*args, "--replay", str(library)]) == 0
    assert json.loads(capsys.readouterr().out) == paper

    (library / "response-2.bin").write_bytes(b"corrupted")
    assert main([*args, "--replay", str(library)]) == 3
    assert "checksum differs" in json.loads(capsys.readouterr().out)["errors"][0]["message"]


def test_crossref_outage_does_not_fall_back(monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]):
    called = []

    def unavailable(url: str) -> NoReturn:
        called.append(url)
        msg = "crossref unavailable (HTTP 503)"
        raise CheckError(msg)

    monkeypatch.setattr("citesync.cite_http.fetch", unavailable)
    assert main(["cite", "doi:10.12345/Paper", "--json"]) == 3
    assert called == ["https://api.crossref.org/works/10.12345%2FPaper"]
    assert "unavailable" in json.loads(capsys.readouterr().out)["errors"][0]["message"]


@pytest.mark.parametrize(
    "value", ["file:///etc/passwd", "https://github.com/a/b/issues", "not-a-doi", "https://example.org/a/b"]
)
def test_unsupported_identifier_is_usage_error(value: str, capsys: pytest.CaptureFixture[str]):
    with pytest.raises(SystemExit, match="2"):
        main(["cite", value, "--json"])
    assert json.loads(capsys.readouterr().out)["errors"]


@given(st.text(alphabet="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789%/", min_size=1, max_size=80))
def test_bare_doi_keeps_literal_percent_and_case(suffix: str):
    bare = "10.12345/" + suffix
    assert doi(bare) == bare
    assert doi("https://doi.org/" + quote(bare, safe="/")) == bare


def test_repository_preferred_article(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    repo = "https://github.com/lens-methods/lens-calibration"
    assert main(["cite", repo, "--preferred", "--json"]) == 0
    github = json.loads(capsys.readouterr().out)
    assert github["selected"] == "preferred"
    assert github["work"]["record"]["identifier"] == "10.12345/Software"
    assert github["work"]["preferred"]["record"]["identifier"] == "10.12345/Paper"
    assert github["work"]["preferred"]["record"]["pages"] == "3-9"
    assert github["work"]["preferred"]["record"]["volume"] == "12"
    assert github["work"]["preferred"]["record"]["issue"] == "4"
    assert github["work"]["revision"] == "d" * 40
    assert main(["cite", repo, "--preferred", "--format", "ris"]) == 0
    assert {"VL  - 12", "IS  - 4"} <= set(capsys.readouterr().out.splitlines())


def test_preferred_citation_accepts_parsed_numbers():
    data = {"preferred-citation": {"type": "article", "title": "Lens methods", "volume": 12, "issue": 4.5}}
    work, error = _preferred(data, "CITATION.cff", "a" * 40, load_mapping())
    assert error is None
    assert work is not None
    assert work.record["volume"] == "12"
    assert work.record["issue"] == "4.5"


def test_preferred_citation_ignores_boolean_pages():
    data = {"preferred-citation": {"type": "article", "title": "Lens methods", "start": True, "end": 19}}
    work, _ = _preferred(data, "CITATION.cff", "a" * 40, load_mapping())
    assert work is not None
    assert "True" not in str(work.record)


def test_repository_preferred_dataset(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    cff = next(url for url in responses if url.endswith("CITATION.cff"))
    responses[cff] = (200, responses[cff][1].replace(b"type: article", b"type: data"))
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    args = ["cite", "https://github.com/lens-methods/lens-calibration", "--preferred", "--json"]
    assert main(args) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["work"]["kind"] == "software"
    assert result["work"]["preferred"]["kind"] == "dataset"
    assert result["work"]["preferred"]["record"]["identifier"] == "10.12345/Paper"


def test_repository_main_survives_unsupported_preferred(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    cff = next(url for url in responses if url.endswith("CITATION.cff"))
    responses[cff] = (200, responses[cff][1].replace(b"type: article", b"type: book"))
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    args = ["cite", "https://github.com/lens-methods/lens-calibration", "--json"]
    assert main(args) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["work"]["kind"] == "software"
    assert result["work"]["preferred"] is None
    assert result["work"]["preferred_issue"]
    assert main([*args, "--preferred"]) == 3


def test_cite_codemeta_preserves_literal_percent_in_doi(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    raw_doi = "10.12345/a%2Fb"
    url = quote(raw_doi, safe="")
    payload = {"doi": raw_doi, "titles": [{"title": "Lens data"}], "types": {"resourceTypeGeneral": "Dataset"}}
    requests = {
        f"https://api.crossref.org/works/{url}": (404, b""),
        f"https://api.datacite.org/dois/{url}": (200, json.dumps({"data": {"attributes": payload}}).encode()),
    }
    monkeypatch.setattr("citesync.cite_http.fetch", requests.__getitem__)
    assert main(["cite", raw_doi, "--format", "codemeta"]) == 0
    codemeta = json.loads(capsys.readouterr().out)
    assert codemeta["identifier"] == "https://doi.org/10.12345/a%252Fb"
    assert doi(codemeta["identifier"]) == raw_doi
    assert doi_decode(codemeta["identifier"]) == raw_doi
    assert codemeta_is_dataset(codemeta)


def test_cite_repository_reads_codemeta_dataset(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    cff = next(url for url in responses if url.endswith("CITATION.cff"))
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "@type": "schema:Dataset", "name": "Lens data"}
    responses[cff] = (404, b"")
    responses[cff.removesuffix("CITATION.cff") + "codemeta.json"] = (200, json.dumps(codemeta).encode())
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "https://github.com/lens-methods/lens-calibration", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["work"]["kind"] == "dataset"


def test_capture_refuses_linked_response(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    capture = tmp_path / "capture"
    args = ["cite", "10.12345/Paper", "--json"]
    assert main([*args, "--save-responses", str(capture)]) == 0
    capsys.readouterr()
    response = capture / "response-1.bin"
    saved = tmp_path / "body"
    response.rename(saved)
    try:
        response.symlink_to(saved)
    except OSError:
        pytest.skip("symlinks unavailable")
    assert main([*args, "--replay", str(capture)]) == 3
    assert "expected a regular file" in json.loads(capsys.readouterr().out)["errors"][0]["message"]


def test_cite_reviewed_openalex_match(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "https://openalex.org/W1234", "--json"]) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["input"] == {"provider": "openalex", "value": "W1234"}
    assert result["work"]["record"]["identifier"] == "10.12345/Paper"
    assert [row["provider"] for row in result["provenance"]["responses"]] == ["openalex", "crossref"]


def test_cite_rejects_nonfinite_provider_json(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    url = "https://api.crossref.org/works/10.12345%2FPaper"
    payload = json.loads(responses[url][1])
    payload["message"]["author"][0]["role"][0]["weight"] = float("nan")
    responses[url] = (200, json.dumps(payload).encode())
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)

    assert main(["cite", "10.12345/Paper", "--json"]) == 3
    result = json.loads(capsys.readouterr().out)
    assert "invalid JSON metadata" in result["errors"][0]["message"]


@pytest.mark.parametrize("error", [CheckError, RuntimeError])
def test_cite_plain_error_stays_on_one_line_for_any_error(
    error: type[Exception], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    def unavailable(_url: str) -> NoReturn:
        msg = "provider unavailable\ntry again later"
        raise error(msg)

    monkeypatch.setattr("citesync.cite_http.fetch", unavailable)
    assert main(["cite", "10.12345/Paper"]) == 3
    err = capsys.readouterr().err
    assert err.count("\n") == 1
    assert "provider unavailable\\x0atry again later" in err


def test_preferred_citation_drops_boolean_and_nonfinite_numbers():
    data = {"preferred-citation": {"type": "article", "title": "Lens methods", "volume": True, "issue": float("nan")}}
    work, error = _preferred(data, "CITATION.cff", "a" * 40, load_mapping())
    assert error is None
    assert work is not None
    assert "volume" not in work.record
    assert "issue" not in work.record


def test_cite_keywords_drop_control_characters(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    url = "https://api.datacite.org/dois/10.12345%2FData"
    payload = json.loads(responses[url][1])
    payload["data"]["attributes"]["subjects"] = [{"subject": "lens\x07calibration"}, {"subject": "\x1b"}]
    responses[url] = (200, json.dumps(payload).encode())
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "10.12345/Data", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["work"]["record"]["keywords"] == ["lens calibration"]


def test_cite_datacite_does_not_infer_a_repository_or_licence_from_untyped_links(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    url = "https://api.datacite.org/dois/10.12345%2FSoftware"
    payload = json.loads(responses[url][1])
    attributes = payload["data"]["attributes"]
    attributes["url"] = "https://github.com/example/releases"
    attributes["relatedIdentifiers"] = [
        {
            "relatedIdentifier": "https://github.com/example/supplement",
            "relatedIdentifierType": "URL",
            "relationType": "IsSupplementTo",
        },
        {"relatedIdentifier": "swh:1:rev:" + "0" * 40, "relatedIdentifierType": "SWHID", "relationType": "Requires"},
    ]
    attributes["rightsList"] = [
        {"rightsUri": "https://rightsstatements.org/vocab/InC/1.0/"},
        {"rightsUri": "https://spdx.org/licenses/MIT.html", "rightsIdentifierScheme": "SPDX"},
    ]
    responses[url] = (200, json.dumps(payload).encode())
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "10.12345/Software", "--json"]) == 0
    record = json.loads(capsys.readouterr().out)["work"]["record"]
    assert record["url"] == attributes["url"]
    assert "codeRepository" not in record
    assert "swhid" not in record
    assert record["license"] == "MIT"


def test_replay_refuses_response_swapped_after_inspection(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    capture = tmp_path / "capture"
    args = ["cite", "10.12345/Paper", "--json"]
    assert main([*args, "--save-responses", str(capture)]) == 0
    capsys.readouterr()
    response = capture / "response-1.bin"
    lstat = Path.lstat

    def swap_after_lstat(path: Path) -> object:
        # Inspection sees the regular file; a same-sized regular file replaces it before open.
        result = lstat(path)
        if path == response:
            replacement = tmp_path / "replacement"
            replacement.write_bytes(path.read_bytes())
            replacement.replace(path)
        return result

    monkeypatch.setattr(Path, "lstat", swap_after_lstat)
    assert main([*args, "--replay", str(capture)]) == 3
    assert "expected a regular file" in json.loads(capsys.readouterr().out)["errors"][0]["message"]


def test_replay_refuses_a_fifo_swapped_in_after_inspection(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    if not hasattr(os, "mkfifo"):
        pytest.skip("FIFOs unavailable")
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    capture = tmp_path / "capture"
    args = ["cite", "10.12345/Paper", "--json"]
    assert main([*args, "--save-responses", str(capture)]) == 0
    capsys.readouterr()
    response = capture / "response-1.bin"
    lstat = Path.lstat

    def swap_after_lstat(path: Path) -> object:
        # Without O_NONBLOCK, opening a FIFO with no writer blocks forever.
        result = lstat(path)
        if path == response:
            path.unlink()
            os.mkfifo(path)
        return result

    monkeypatch.setattr(Path, "lstat", swap_after_lstat)
    assert main([*args, "--replay", str(capture)]) == 3
    assert "expected a regular file" in json.loads(capsys.readouterr().out)["errors"][0]["message"]


def _datacite_software(responses: dict[str, tuple[int, bytes]], creators: list[dict[str, str]]) -> None:
    url = "https://api.datacite.org/dois/10.12345%2FSoftware"
    payload = json.loads(responses[url][1])
    payload["data"]["attributes"]["creators"] = creators
    responses[url] = (200, json.dumps(payload).encode())


def test_datacite_personal_name_splits_family_given(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    _datacite_software(responses, [{"name": "Example, Ada", "nameType": "Personal"}, {"name": "Lens, Group"}])
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "10.12345/Software", "--format", "cff"]) == 0
    cff = capsys.readouterr().out
    assert "  - given-names: Ada\n    family-names: Example\n" in cff
    assert main(["cite", "10.12345/Software", "--format", "bibtex"]) == 0
    # Without nameType "Personal" a comma may belong to an organisation, so the name stays whole.
    assert "author = {{Example}, {Ada} and {Lens, Group}}" in capsys.readouterr().out


def _cite_error(args: list[str], capsys: pytest.CaptureFixture[str]) -> str:
    assert main([*args, "--json"]) == 3
    return json.loads(capsys.readouterr().out)["errors"][0]["message"]


@pytest.mark.parametrize(
    ("args", "creators", "message"),
    [
        (["10.12345/Paper", "--format", "cff"], None, "cff is available for software and dataset citations"),
        (["10.12345/Paper", "--format", "codemeta"], None, "codemeta is available for software and dataset citations"),
        (["10.12345/Software", "--format", "cff"], [], "CFF requires at least one named author"),
    ],
)
def test_cite_refuses_unsupported_output(
    args: list[str],
    creators: list[dict[str, str]] | None,
    message: str,
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
):
    if creators is not None:
        _datacite_software(responses, creators)
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert message in _cite_error(["cite", *args], capsys)


def _openalex(responses: dict[str, tuple[int, bytes]], landing: str, doi_url: str | None = None) -> None:
    location = {"landing_page_url": landing}
    work = {"id": "https://openalex.org/W5678", "doi": doi_url, "primary_location": location, "authorships": []}
    responses["https://api.openalex.org/works/W5678"] = (200, json.dumps(work).encode())
    responses["https://api.openalex.org/works/W5678/references"] = (200, b'{"references": []}')


def test_openalex_resolves_through_arxiv_landing_page(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    _openalex(responses, "https://arxiv.org/abs/2510.01234v2")
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "W5678", "--json"]) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["work"]["kind"] == "preprint"
    assert result["work"]["record"]["arxiv"] == "2510.01234v2"


@pytest.mark.parametrize(
    ("query", "landing", "doi_url", "code"),
    [
        ("10.12345/Software", "https://example.org/paper", "https://doi.org/10.12345/Paper", 3),
        ("arxiv:2510.01234v2", "https://arxiv.org/abs/2510.01234v1", None, 0),
        ("arxiv:2510.01234v2", "https://arxiv.org/abs/2510.01234V1", None, 0),
        ("arxiv:2510.01234v2", "https://arxiv.org/abs/2510.09999v2", None, 3),
    ],
)
def test_openalex_evidence_must_match_the_citation(
    query: str,
    landing: str,
    doi_url: str | None,
    code: int,
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
):
    _openalex(responses, landing, doi_url)
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", query, "--json", "--openalex", "W5678"]) == code
    if code:
        message = json.loads(capsys.readouterr().out)["errors"][0]["message"]
        assert message == "OpenAlex work does not match the citation's DOI or arXiv ID"


def test_arxiv_version_matches_any_case(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    responses["https://export.arxiv.org/api/query?id_list=2510.01234V2"] = responses[
        "https://export.arxiv.org/api/query?id_list=2510.01234v2"
    ]
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "arXiv:2510.01234V2", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["work"]["record"]["version"] == "v2"


def test_github_repository_keeps_the_given_casing(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    cased = {
        url.replace("lens-methods/lens-calibration", "Lens-Methods/Lens-Calibration"): r for url, r in responses.items()
    }
    monkeypatch.setattr("citesync.cite_http.fetch", cased.__getitem__)
    assert main(["cite", "https://github.com/Lens-Methods/Lens-Calibration", "--json"]) == 0
    record = json.loads(capsys.readouterr().out)["work"]["record"]
    assert record["codeRepository"] == "https://github.com/Lens-Methods/Lens-Calibration"


@pytest.mark.parametrize(("parts", "expected"), [([2020, None], "2020"), ([2020, 4, None], "2020-04"), ([None], None)])
def test_crossref_date_keeps_known_parts(parts: list[int | None], expected: str | None):
    assert _publication_date([parts]) == expected


def test_cite_report_matches_output_schema(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    for args in (["10.12345/Paper", "--openalex", "W1234"], ["https://github.com/lens-methods/lens-calibration"]):
        assert main(["cite", *args, "--json"]) == 0
        jsonschema.validate(json.loads(capsys.readouterr().out), OUTPUT_SCHEMA)


def _break(key: str, value: object) -> Callable[[dict[str, Any]], None]:
    def edit(manifest: dict[str, Any]) -> None:
        manifest[key] = value

    return edit


def _break_row(key: str, value: object) -> Callable[[dict[str, Any]], None]:
    def edit(manifest: dict[str, Any]) -> None:
        manifest["responses"][0][key] = value

    return edit


def _duplicate(manifest: dict[str, Any]) -> None:
    manifest["responses"].append({**manifest["responses"][0], "file": "response-2.bin"})


@pytest.mark.parametrize(
    ("edit", "message"),
    [
        (_break("schema_version", 2), "citation capture uses a different schema or mapping"),
        (_break("mapping_sha256", "0" * 64), "citation capture uses a different schema or mapping"),
        (lambda m: m.update(responses=m["responses"] * 11), "citation capture has an invalid response list"),
        (_break_row("file", "paper.bin"), "invalid response at position 1"),
        (_break_row("provider", "datacite"), "invalid response at position 1"),
        (_break_row("url", "https://api.example.org/works/10.12345%2FPaper"), "invalid response at position 1"),
        (lambda m: m["responses"][0].update(url=m["responses"][0]["url"] + "#x"), "invalid response at position 1"),
        (_duplicate, "invalid response at position 2"),
        (_break_row("status", 500), "invalid response at position 1"),
        (_break_row("status", value=True), "invalid response at position 1"),
        (_break_row("retrieved_at", "2025-04-09T12:00:00+02:00"), "invalid response at position 1"),
        (_break("responses", []), "citation capture lacks a response for crossref"),
    ],
    ids=[
        "schema",
        "mapping",
        "too-many",
        "file",
        "provider",
        "host",
        "fragment",
        "duplicate",
        "status",
        "bool-status",
        "timezone",
        "missing",
    ],
)
def test_replay_refuses_a_broken_manifest(
    edit: Callable[[dict[str, Any]], None],
    message: str,
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    capture = tmp_path / "capture"
    assert main(["cite", "10.12345/Paper", "--json", "--save-responses", str(capture)]) == 0
    capsys.readouterr()
    manifest_path = capture / "responses.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    edit(manifest)
    manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
    assert message in _cite_error(["cite", "10.12345/Paper", "--replay", str(capture)], capsys)


def test_save_responses_reports_a_missing_parent(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    capture = tmp_path / "missing" / "capture"
    message = _cite_error(["cite", "10.12345/Paper", "--save-responses", str(capture)], capsys)
    with pytest.raises(FileNotFoundError) as missing:  # the OS's own words, which differ on Windows
        capture.mkdir()
    assert message == f"{capture}: can't save responses: {missing.value.strerror}"


def test_interrupted_response_capture_cleans_staging(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
) -> None:
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    original = Path.write_bytes

    def interrupt_after_write(path: Path, data: bytes) -> NoReturn:
        original(path, data)
        raise KeyboardInterrupt

    monkeypatch.setattr(Path, "write_bytes", interrupt_after_write)
    capture = tmp_path / "capture"
    assert main(["cite", "10.12345/Paper", "--json", "--save-responses", str(capture)]) == 130
    captured = capsys.readouterr()
    report = json.loads(captured.out)
    jsonschema.validate(report, OUTPUT_SCHEMA)
    assert (report["errors"], captured.err) == ([{"message": "interrupted", "help": None}], "")
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize(
    ("name", "given", "family"),
    [
        ("Ada Valence", "Ada", "Valence"),
        ("ATLAS Collaboration", None, None),
        ("Google Brain", None, None),
        ("Meta AI", None, None),
        ("CMS Experiment", None, None),
        ("Weiwei Ai", "Weiwei", "Ai"),
        ("John Smith Jr.", None, None),
        ("Maria del Carmen Ruiz", None, None),
        ("Plato", None, None),
    ],
)
def test_arxiv_splits_only_two_word_personal_names(name: str, given: str | None, family: str | None):
    p = _given_family(Person(name, None, None, None))
    assert (p.name, p.given, p.family) == (name, given, family)


def test_arxiv_names_come_from_its_datacite_record(
    responses: dict[str, tuple[int, bytes]], monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    """DataCite keeps given and family apart; a creator with only one part, such as a group, is not used."""
    arxiv = "https://export.arxiv.org/api/query?id_list=2510.01234v2"
    names = ("Johannes Diderik van der Waals", "Lens Methods Group", "Zooniverse", "Ada Valence")
    authors = "".join(f"<author><name>{n}</name></author>" for n in names)
    responses[arxiv] = (
        200,
        responses[arxiv][1].replace(b"<author><name>Ada Valence</name></author>", authors.encode()),
    )
    creators = [
        {
            "name": "van der Waals, Johannes Diderik",
            "nameType": "Personal",
            "givenName": "Johannes Diderik",
            "familyName": "van der Waals",
        },
        {"name": "Zooniverse", "nameType": "Personal", "familyName": "Zooniverse"},
        {"name": "Valence, Ada", "nameType": "Personal", "givenName": "Ada", "familyName": "Valence"},
    ]
    data = {"data": {"attributes": {"doi": "10.48550/arxiv.2510.01234", "creators": creators}}}
    responses[_ARXIV_DATACITE] = (200, json.dumps(data).encode())
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)

    assert main(["cite", "arxiv:2510.01234v2", "--json"]) == 0
    people = json.loads(capsys.readouterr().out)["work"]["record"]["author"]
    assert [(p["name"], p.get("given"), p.get("family")) for p in people] == [
        (names[0], "Johannes Diderik", "van der Waals"),
        (names[1], None, None),
        (names[2], None, None),
        (names[3], "Ada", "Valence"),
    ]


@pytest.mark.parametrize("reply", [b"not json", b"[]", b'{"data": null}', None], ids=["text", "list", "null", "down"])
def test_arxiv_cite_survives_a_bad_datacite_reply(
    reply: bytes | None,
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
):
    """The DataCite names are an extra: without them the arXiv record falls back to the two-word split."""

    def fetch(url: str) -> tuple[int, bytes]:
        if url == _ARXIV_DATACITE and reply is None:
            msg = "datacite unavailable (HTTP 500)"
            raise CheckError(msg)
        return (200, reply) if url == _ARXIV_DATACITE and reply is not None else responses[url]

    monkeypatch.setattr("citesync.cite_http.fetch", fetch)
    assert main(["cite", "arxiv:2510.01234v2", "--json"]) == 0
    author = json.loads(capsys.readouterr().out)["work"]["record"]["author"][0]
    assert (author["given"], author["family"]) == ("Ada", "Valence")


@pytest.mark.skipif(os.name != "posix", reason="Windows has no POSIX file modes")
def test_saved_responses_follow_the_umask(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    capture = tmp_path / "capture"
    old = os.umask(0o022)
    try:
        assert main(["cite", "10.12345/Paper", "--save-responses", str(capture)]) == 0
    finally:
        os.umask(old)
    capsys.readouterr()
    assert stat.S_IMODE(capture.stat().st_mode) == 0o755


@pytest.mark.parametrize(
    "work",
    [
        "10.12345/Paper",
        "10.12345/Software",
        "https://openalex.org/W1234",
        "arxiv:2510.01234v2",
        "https://github.com/lens-methods/lens-calibration",
    ],
)
def test_a_lone_surrogate_from_any_provider_never_crashes(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    work: str,
):
    """The sibling of tests/test_bad_text.py for provider responses: every provider gets the same bad escape."""

    def spoil(body: bytes) -> bytes:  # the escape each format decodes to a lone surrogate
        return body.replace(b"Lens", b"Lens&#xD800;" if body.lstrip().startswith(b"<") else b"Lens\\ud800")

    bad = {url: (status, spoil(body)) for url, (status, body) in responses.items()}
    monkeypatch.setattr("citesync.cite_http.fetch", bad.__getitem__)
    main(["cite", work, "--json"])
    assert "unexpected error" not in capsys.readouterr().out


@pytest.mark.skipif(os.name != "posix", reason="Windows has no POSIX file modes")
def test_saved_responses_keep_a_setgid_parent(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
    tmp_path: Path,
):
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    shared = tmp_path / "shared"
    shared.mkdir()
    shared.chmod(0o2775)
    old = os.umask(0o022)
    try:
        assert main(["cite", "10.12345/Paper", "--save-responses", str(shared / "capture")]) == 0
    finally:
        os.umask(old)
    capsys.readouterr()
    assert stat.S_IMODE((shared / "capture").stat().st_mode) == 0o2755


_CROSSREF = "https://api.crossref.org/works/10.5555%2Fexample"
_DATACITE = "https://api.datacite.org/dois/10.5555%2Fexample"
_COMMITS = "https://api.github.com/repos/lens-methods/lens-calibration/commits?per_page=1"
_RAW = "https://raw.githubusercontent.com/lens-methods/lens-calibration/" + "e" * 40
_REPO = "https://github.com/lens-methods/lens-calibration"
_ATOM = '<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>http://arxiv.org/abs/2510.09999</id></entry></feed>'


def _crossref(**message: object) -> tuple[int, bytes]:
    base = {"DOI": "10.5555/example", "title": ["Lens notes"], "type": "journal-article"}
    return 200, json.dumps({"message": {**base, **message}}).encode()


def _commit() -> tuple[int, bytes]:
    return 200, json.dumps([{"sha": "e" * 40}]).encode()


@pytest.mark.parametrize(
    ("query", "provider", "message"),
    [
        ("10.5555/example", {_CROSSREF: (404, b""), _DATACITE: (404, b"")}, "no record at Crossref or DataCite"),
        ("10.5555/example", {_CROSSREF: _crossref(DOI="10.5555/other")}, "returned DOI does not match"),
        ("10.5555/example", {_CROSSREF: _crossref(title=[])}, "has no title"),
        (_REPO, {_COMMITS: (200, b"[]")}, "did not return a commit"),
        (
            _REPO,
            {_COMMITS: _commit(), _RAW + "/CITATION.cff": (404, b""), _RAW + "/codemeta.json": (404, b"")},
            "no root",
        ),
        (_REPO, {_COMMITS: _commit(), _RAW + "/CITATION.cff": (200, b"\xff\xfe")}, "is not UTF-8"),
        (
            "arxiv:2510.01234",
            {"https://export.arxiv.org/api/query?id_list=2510.01234": (200, _ATOM.encode())},
            "no matching record",
        ),
        (
            "arxiv:2510.01234",
            {"https://export.arxiv.org/api/query?id_list=2510.01234": (200, b"<!DOCTYPE feed><feed/>")},
            "unexpected XML declaration",
        ),
        (
            "W9999",
            {
                "https://api.openalex.org/works/W9999": (
                    200,
                    b'{"id": "https://openalex.org/W9999", "authorships": []}',
                ),
                "https://api.openalex.org/works/W9999/references": (200, b'{"references": []}'),
            },
            "no DOI or arXiv identifier",
        ),
    ],
)
def test_cite_refuses_a_provider_response_that_cannot_be_cited(
    query: str,
    provider: dict[str, tuple[int, bytes]],
    message: str,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
):
    monkeypatch.setattr("citesync.cite_http.fetch", provider.__getitem__)
    assert message in _cite_error(["cite", query], capsys)


@pytest.mark.parametrize(
    ("type_", "kind"),
    [(["SoftwareSourceCode", "schema:Thing"], "software"), ("SoftwareSourceCode", "software")],
)
def test_cite_repository_reads_codemeta_software_type(
    type_: str | list[str], kind: str, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "@type": type_, "name": "Lens calibration"}
    provider = {
        _COMMITS: _commit(),
        _RAW + "/CITATION.cff": (404, b""),
        _RAW + "/codemeta.json": (200, json.dumps(codemeta).encode()),
    }
    monkeypatch.setattr("citesync.cite_http.fetch", provider.__getitem__)
    assert main(["cite", _REPO, "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["work"]["kind"] == kind


def test_cite_repository_without_preferred_citation(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
):
    cff = (
        b"cff-version: 1.2.0\nmessage: Please cite this software.\ntype: software\n"
        b"title: Lens calibration\nauthors:\n  - name: Lens Methods Group\n"
    )
    provider = {_COMMITS: _commit(), _RAW + "/CITATION.cff": (200, cff)}
    monkeypatch.setattr("citesync.cite_http.fetch", provider.__getitem__)
    assert main(["cite", _REPO, "--json"]) == 0
    work = json.loads(capsys.readouterr().out)["work"]
    assert work["preferred"] is None
    assert work["preferred_issue"] is None


@pytest.mark.parametrize(
    ("raw", "kind"),
    [(["Software", "https://schema.org/SoftwareSourceCode"], "software"), (["Software", "Dataset"], None), ([], None)],
)
def test_kind_needs_one_known_type_in_a_list(raw: list[str], kind: str | None):
    if kind is None:
        with pytest.raises(CheckError, match="supported resource type"):
            _kind(raw, "src")
    else:
        assert _kind(raw, "src") == kind


def test_cite_cleans_terminal_unsafe_provider_text(
    responses: dict[str, tuple[int, bytes]],
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    url = "https://api.crossref.org/works/10.12345%2FPaper"
    payload = json.loads(responses[url][1])
    payload["message"]["title"] = ["Lens\u202eCalibrator\u2069Notes\u2029Today"]
    payload["message"]["author"][0]["given"] = "A\u200cda"
    responses[url] = (200, json.dumps(payload).encode())
    monkeypatch.setattr("citesync.cite_http.fetch", responses.__getitem__)
    assert main(["cite", "10.12345/Paper", "--format", "csl-json"]) == 0
    record = json.loads(capsys.readouterr().out)[0]
    assert record["title"] == "Lens Calibrator Notes Today"
    assert record["author"][0]["given"] == "A\u200cda"
