"""Approved credit is a separate, read-only input to the release check."""

import json
from pathlib import Path

import pytest

from citesync.cli import main

ADA = {"name": "Ada Example", "orcid": "0000-0002-1825-0097"}
SAM = {"name": "Sam Example"}
KIM = {"name": "Kim Example"}
REVIEW = {
    "schema_version": 1,
    "release": "tidepool v1.2.3",
    "version": "v1.2.3",
    "authors": [ADA, SAM],
    "acknowledged": [KIM],
}
CFF = """cff-version: 1.2.0
message: Cite this software
title: tidepool
version: 1.2.3
authors:
  - given-names: Ada
    family-names: Example
    orcid: https://orcid.org/0000-0002-1825-0097
  - given-names: Sam
    family-names: Example
"""


def _put(path: Path, data: object) -> None:
    path.write_text(json.dumps(data), encoding="utf-8")


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    (tmp_path / "CITATION.cff").write_text(CFF, encoding="utf-8")
    _put(
        tmp_path / "codemeta.json",
        {
            "@context": "https://w3id.org/codemeta/3.0",
            "name": "tidepool",
            "version": "1.2.3",
            "author": [
                {"@type": "Person", "name": ADA["name"], "@id": f"https://orcid.org/{ADA['orcid']}"},
                {"@type": "Person", "name": SAM["name"]},
            ],
            "contributor": [{"@type": "Person", "name": KIM["name"]}],
        },
    )
    _put(
        tmp_path / ".zenodo.json",
        {
            "title": "tidepool",
            "version": "1.2.3",
            "creators": [{"name": "Example, Ada", "orcid": ADA["orcid"]}, {"name": "Example, Sam"}],
            "contributors": [{"name": "Example, Kim", "type": "Other"}],
        },
    )
    _put(tmp_path / "review.json", REVIEW)
    return tmp_path


def _check(repo: Path, *, review: bool = True) -> int:
    args = ["check", "--root", str(repo), "--json"]
    if review:
        args += ["--credit-review", str(repo / "review.json")]
    return main(args)


def _findings(capsys: pytest.CaptureFixture[str]) -> list[dict[str, str]]:
    return [
        finding
        for finding in json.loads(capsys.readouterr().out)["findings"]
        if finding["rule"].startswith("credit-review-")
    ]


def _snapshot(repo: Path) -> dict[str, bytes]:
    return {path.name: path.read_bytes() for path in repo.iterdir()}


def test_agreement_and_unsupported_acknowledgements(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    before = _snapshot(repo)
    assert _check(repo) == 0
    assert [(f["file"], f["rule"]) for f in _findings(capsys)] == [("CITATION.cff", "credit-review-unsupported")]
    assert _snapshot(repo) == before


def test_disagreement_with_decision_even_when_files_agree(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    _put(repo / "review.json", REVIEW | {"version": "2.0.0", "authors": [SAM, ADA]})
    assert _check(repo, review=False) == 0
    assert not _findings(capsys)
    before = _snapshot(repo)
    assert _check(repo) == 1
    errors = [f for f in _findings(capsys) if f["severity"] == "error"]
    assert {(f["file"], f["term"]) for f in errors} == {
        (file, term) for file in ("CITATION.cff", "codemeta.json", ".zenodo.json") for term in ("author", "version")
    }
    assert all("different order" in f["message"] for f in errors if f["term"] == "author")
    assert _snapshot(repo) == before


def test_reports_promotion_and_missing_contributor_separately(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    path = repo / ".zenodo.json"
    zenodo = json.loads(path.read_text(encoding="utf-8"))
    zenodo["creators"].append({"name": "Example, Kim"})
    zenodo.pop("contributors")
    _put(path, zenodo)
    assert _check(repo) == 1
    found = {f["term"]: f for f in _findings(capsys) if f["file"] == ".zenodo.json"}
    assert "belongs in the approved acknowledged contributors" in found["author"]["message"]
    assert "missing from the file" in found["contributor"]["message"]
    assert found["contributor"]["severity"] == "warning"


def test_warns_on_missing_orcid_without_requiring_it(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    path = repo / ".zenodo.json"
    data = json.loads(path.read_text(encoding="utf-8"))
    del data["creators"][0]["orcid"]
    _put(path, data)
    assert _check(repo) == 0
    assert [(f["file"], f["rule"]) for f in _findings(capsys) if f["severity"] != "info"] == [
        (".zenodo.json", "credit-review-incomplete")
    ]


def test_does_not_guess_between_two_people_with_the_same_name(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    _put(repo / "review.json", REVIEW | {"acknowledged": [ADA | {"orcid": "0000-0001-5109-3700"}]})
    path = repo / ".zenodo.json"
    data = json.loads(path.read_text(encoding="utf-8"))
    del data["creators"][0]["orcid"]
    _put(path, data)
    assert _check(repo) == 1
    found = {f["term"]: f for f in _findings(capsys) if f["file"] == ".zenodo.json"}
    assert "matches more than one reviewed identity" in found["author"]["message"]


@pytest.mark.parametrize("kind", ["schema:Dataset", "SoftwareSourceCode"])
def test_dataset_codemeta_is_not_checked_for_software_credit(
    repo: Path, capsys: pytest.CaptureFixture[str], kind: str
) -> None:
    _put(
        repo / "dataset.codemeta.json",
        {"@context": "https://w3id.org/codemeta/3.0", "@type": kind, "name": "Tide heights"},
    )
    _check(repo)
    assert [(f["file"], f["rule"]) for f in _findings(capsys)] == [("CITATION.cff", "credit-review-unsupported")]


@pytest.mark.parametrize(
    ("updates", "message"),
    [
        ({"schema_version": True}, "schema_version 1"),
        ({"acknowledged": [ADA]}, "listed more than once"),
        ({"authors": []}, "at least one approved author"),
        ({"authors": [ADA | {"orcid": "not-an-id"}]}, "bare ORCID"),
    ],
)
def test_invalid_review_is_an_operational_error(
    repo: Path, capsys: pytest.CaptureFixture[str], updates: dict[str, object], message: str
) -> None:
    _put(repo / "review.json", REVIEW | updates)
    assert _check(repo) == 3
    assert message in json.loads(capsys.readouterr().out)["errors"][0]["message"]


def test_requires_software_citation_file(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    (tmp_path / "pyproject.toml").write_text('[project]\nname = "tidepool"\nversion = "1.2.3"\n', encoding="utf-8")
    (tmp_path / "citesync.toml").write_text('source = "pyproject.toml"\n', encoding="utf-8")
    _put(tmp_path / "review.json", REVIEW)
    assert _check(tmp_path) == 3
    assert "at least one selected software citation file" in json.loads(capsys.readouterr().out)["errors"][0]["message"]
