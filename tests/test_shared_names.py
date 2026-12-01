import hashlib
import json
import os
import unicodedata
from collections.abc import Callable
from pathlib import Path

import pytest
from hypothesis import given
from hypothesis import strategies as st

from citesync import codecs
from citesync.cli import main
from citesync.codecs import _GIVEN_NAME_ENDS, _PARTICLES, _SUFFIXES, split_name
from citesync.formats import Person, read_doc, same_name
from citesync.mapping import load_mapping

FIXTURE = Path(__file__).parent / "contracts/shared-names"
CORPUS = json.loads((FIXTURE / "people-v4.json").read_text(encoding="utf-8"))
# Where each real name is, not the name: fetch_real_names.py fetches the names into this cache.
REAL_CACHE = FIXTURE / ".cache/real-names-v2.json"


@pytest.mark.parametrize("source", json.loads((FIXTURE / "SOURCE.json").read_text(encoding="utf-8")))
def test_canonical_corpus_pin(source: dict):
    data = (FIXTURE / Path(source["source_path"]).name).read_bytes()
    assert source["source_path"] in {
        "conformance/names/people-v4.json",
        "conformance/names/real-names-v2.json",
        "conformance/names/fetch_real_names.py",
    }
    assert source["source_revision_kind"] == "git-blob"
    assert source["license"] == "MIT"
    assert (FIXTURE / source["license_file"]).is_file()
    assert hashlib.sha256(data).hexdigest() == source["sha256"]
    assert hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest() == source["source_revision"]  # noqa: S324 - Git's content identifier, not a security digest.


def test_split_name_matches_the_shared_rules():
    assert CORPUS["version"] == 4
    assert set(CORPUS["name_parts"]["particles"]) == _PARTICLES
    assert set(CORPUS["name_parts"]["suffixes"]) == _SUFFIXES
    assert set(CORPUS["name_parts"]["given_name_ends"]) == _GIVEN_NAME_ENDS


_FAMILY_KEYS = ("dropping-particle", "non-dropping-particle", "family", "suffix")


@pytest.mark.parametrize(
    "case", [c for c in CORPUS["display_splits"] if not c.get("ambiguous")], ids=lambda case: case["display"]
)
def test_split_name_splits_the_shared_display_names(case: dict):
    family = " ".join(case["csl"][key] for key in _FAMILY_KEYS if case["csl"].get(key))
    assert split_name(case["display"]) == (case["csl"]["given"], family)


@pytest.mark.parametrize(
    ("name", "split"),
    [
        ("", ("", "")),
        ("Cher", ("", "Cher")),
        ("Jacobus van\u2019t Hoff", ("Jacobus", "van\u2019t Hoff")),
        ("John Jr.", ("John", "Jr.")),
        ("Martin Luther King III", ("Martin Luther", "King III")),
        ("John Smith Jr", ("John", "Smith Jr")),
        ("Josiah da Silva Júnior", ("Josiah", "da Silva Júnior")),
        ("Josiah de Sousa Carberry", ("Josiah", "de Sousa Carberry")),
        ("Maria de Fa\u0301tima Carberry", ("Maria de Fa\u0301tima", "Carberry")),
        ("Josiah de C. Carberry", ("Josiah de C.", "Carberry")),
        ("Josiah de Carberry C.", ("Josiah de Carberry", "C.")),
        ("van der Waals, Johannes Diderik", ("Johannes Diderik", "van der Waals")),
        ("Maria da Luz Carberry", ("Maria da Luz", "Carberry")),
        ("Antonie VAN Leeuwenhoek", ("Antonie", "VAN Leeuwenhoek")),
        ("Carberry Jr., Josiah", ("Josiah", "Carberry Jr.")),
        ("Josiah Carberry, Jr.", ("Josiah", "Carberry Jr.")),
        ("Jacobus van\u02bct Hoff", ("Jacobus", "van\u02bct Hoff")),
        ("Carberry, Jr.", ("Carberry", "Jr.")),
        ("Carberry, Josiah, IV", ("Carberry Josiah", "IV")),
        (", Josiah", ("", "Josiah")),
        ("Carberry,", ("", "Carberry")),
    ],
)
def test_split_name_edge_cases(name: str, split: tuple[str, str]):
    """One word is a family name; a suffix needs a family name before it; either apostrophe is a particle's.

    Commas outside the ``"Family, Given"`` form separate words and never end up in a name part.
    """
    assert split_name(name) == split


@pytest.mark.parametrize("decode", [split_name, codecs.zenodo_name_decode])
@pytest.mark.parametrize(
    "case", [c for c in CORPUS["display_splits"] if "," in c["display"]], ids=lambda case: case["display"]
)
def test_comma_names_read_the_same_everywhere(decode: Callable[[str], tuple], case: dict):
    family = " ".join(case["csl"][key] for key in _FAMILY_KEYS if case["csl"].get(key))
    assert decode(case["display"]) == (case["csl"]["given"], family)


@given(
    given_names=st.sampled_from(["Josiah Quincy", "Ada", "Eve"]),
    family=st.sampled_from(["Carberry Lane", "van der Waals", "García"]),
    suffix=st.sampled_from(["Jr.", "Júnior", "III"]),
    gap=st.sampled_from(["", " ", "\t"]),
)
def test_split_inverted_name_keeps_each_part(given_names: str, family: str, suffix: str, gap: str):
    assert split_name(f"{family},{gap}{given_names}") == (given_names, family)
    assert split_name(f"{family},{gap}{given_names},{gap}{suffix}") == (given_names, f"{family} {suffix}")


def test_split_name_splits_98_percent_of_real_names():
    """Names the publishers marked up. A compound family name not led by a particle can't be told from the string."""
    if not REAL_CACHE.exists():
        assert not os.environ.get("REQUIRE_REAL_NAMES"), f"run: uv run --script {FIXTURE / 'fetch_real_names.py'}"
        pytest.skip("real names not fetched")
    real = json.loads(REAL_CACHE.read_text(encoding="utf-8"))
    places = json.loads((FIXTURE / "real-names-v2.json").read_text(encoding="utf-8"))["names"]
    assert [n["id"] for n in real["names"]] == [n["id"] for n in places]
    authors = [(n["given"], n["family"]) for n in real["names"] if n["sample"] == "random" and n["given"]]
    right = sum(split_name(f"{given} {family}") == (given, family) for given, family in authors)
    assert right / len(authors) >= 0.98


@pytest.mark.parametrize("case", CORPUS["cases"], ids=lambda case: case["id"])
def test_structured_names_and_cff_fold(tmp_path: Path, case: dict):
    if case["id"] == "nfd":
        assert case["display"] != unicodedata.normalize("NFC", case["display"])
    expected = case["codemeta"]
    given, family = expected["givenName"], expected["familyName"]
    cff = "cff-version: 1.2.0\nmessage: Test metadata\ntitle: Example Lab\nauthors: " + json.dumps([case["cff"]]) + "\n"
    (tmp_path / "CITATION.cff").write_text(cff, encoding="utf-8")
    codemeta = {"@context": "https://w3id.org/codemeta/3.0", "author": [expected]}
    (tmp_path / "codemeta.json").write_text(json.dumps(codemeta), encoding="utf-8")
    expected_person = Person(f"{given} {family}", given, family)
    cff_family = " ".join(
        case["cff"][key] for key in ("name-particle", "family-names", "name-suffix") if case["cff"].get(key)
    )
    cff_person = read_doc(tmp_path, "CITATION.cff", load_mapping()).record["author"][0]
    assert cff_person == Person(f"{case['cff']['given-names']} {cff_family}", case["cff"]["given-names"], cff_family)
    assert same_name(cff_person, expected_person)
    assert read_doc(tmp_path, "codemeta.json", load_mapping()).record["author"] == (expected_person,)
    if "zenodo_name" in case:
        (tmp_path / ".zenodo.json").write_text(
            json.dumps({"creators": [{"name": case["zenodo_name"]}]}), encoding="utf-8"
        )
        assert read_doc(tmp_path, ".zenodo.json", load_mapping()).record["author"] == (expected_person,)
    assert not same_name(expected_person, Person(f"{family} {given}", family, given))
    for display in case["equivalent_names"]:
        assert same_name(expected_person, Person(display))
        assert same_name(Person(display), expected_person)


@pytest.mark.parametrize("case", CORPUS["orcid_cases"])
def test_orcid_normalization_is_not_checksum_validation(case: dict):
    assert codecs.orcid_decode(case["input"]) == case["normalized"]


@pytest.mark.parametrize("case", CORPUS["cases"], ids=lambda case: case["id"])
def test_write_preserves_structured_parts(tmp_path: Path, case: dict):
    cff = "cff-version: 1.2.0\nmessage: Test metadata\ntitle: Example Lab\nauthors: " + json.dumps([case["cff"]]) + "\n"
    (tmp_path / "CITATION.cff").write_text(cff, encoding="utf-8")
    target = tmp_path / "codemeta.json"
    target.write_text(
        json.dumps(
            {
                "@context": "https://w3id.org/codemeta/3.0",
                "author": [{"givenName": "Rosalind", "familyName": "Franklin"}],
            }
        ),
        encoding="utf-8",
    )
    assert main(["write", "--root", str(tmp_path), "--source", "CITATION.cff"]) == 0
    person = json.loads(target.read_text(encoding="utf-8"))["author"][0]
    assert person["@type"] == "Person"
    assert {key: unicodedata.normalize("NFC", person[key]) for key in case["codemeta"]} == case["codemeta"]
    if case["id"] == "nfd":
        assert person["familyName"] == case["cff"]["family-names"]
    before = target.read_bytes()
    assert main(["write", "--root", str(tmp_path), "--source", "CITATION.cff"]) == 0
    assert target.read_bytes() == before
