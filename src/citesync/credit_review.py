"""Check citation files against an approved release credit record without changing them."""

import json
from collections.abc import Iterable
from dataclasses import dataclass, replace
from pathlib import Path

from citesync import codecs
from citesync.check import Finding
from citesync.errors import CheckError, UnreadableError
from citesync.formats import CITATION_FILES, Doc, Person, codemeta_orcid, read_text, same_name


@dataclass(frozen=True)
class Review:
    """The release version and people approved by the project."""

    version: str
    authors: tuple[Person, ...]
    acknowledged: tuple[Person, ...]


def _text(value: object, field: str) -> str:
    if not isinstance(value, str) or not value.strip():
        msg = f"{field} must be a non-empty string"
        raise ValueError(msg)
    return value.strip()


def _people(value: object, field: str) -> tuple[Person, ...]:
    if not isinstance(value, list):
        msg = f"{field} must be an array"
        raise TypeError(msg)
    people = []
    for i, item in enumerate(value, 1):
        where = f"{field}[{i}]"
        if not isinstance(item, dict) or set(item) - {"name", "orcid"}:
            msg = f"{where} must contain a name and optional ORCID"
            raise ValueError(msg)
        name = _text(item.get("name"), f"{where}.name")
        orcid = codemeta_orcid(item.get("orcid"))
        if "orcid" in item and orcid is None:
            msg = f"{where}.orcid must be a bare ORCID or its URL"
            raise ValueError(msg)
        people.append(Person(name, orcid=orcid))
    return tuple(people)


def _with_comma_parts(person: Person) -> Person:
    if (
        person.name
        and not person.organization
        and not (person.given and person.family)
        and (parts := codecs.comma_name(person.name))
    ):
        return replace(person, given=parts[0], family=parts[1], name=codecs.display_name(*parts))
    return person


def _credit_name_matches(actual: Person, approved: Person) -> bool:
    return same_name(actual, approved) or same_name(_with_comma_parts(actual), _with_comma_parts(approved))


def _matches(person: Person, people: tuple[Person, ...]) -> list[int]:
    if person.orcid:
        by_id = [i for i, expected in enumerate(people) if expected.orcid == person.orcid]
        if by_id:
            return by_id
    return [
        i
        for i, expected in enumerate(people)
        if not (person.orcid and expected.orcid) and _credit_name_matches(person, expected)
    ]


def _parse(raw: object) -> Review:
    if (
        not isinstance(raw, dict)
        or set(raw) != {"schema_version", "version", "authors", "acknowledged"}
        or type(raw["schema_version"]) is not int
        or raw["schema_version"] != 1
    ):
        msg = "expected schema_version 1 with version, authors and acknowledged"
        raise ValueError(msg)
    version = _text(raw["version"], "version")
    authors = _people(raw["authors"], "authors")
    acknowledged = _people(raw["acknowledged"], "acknowledged")
    if not authors:
        msg = "authors must list at least one approved author"
        raise ValueError(msg)
    everyone = authors + acknowledged
    if any(len(_matches(person, everyone)) != 1 for person in everyone):
        msg = "a person is listed more than once or in both groups"
        raise ValueError(msg)
    return Review(version, authors, acknowledged)


def _unique_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result = {}
    for key, value in pairs:
        if key in result:
            msg = f"duplicate key {key!r}"
            raise ValueError(msg)
        result[key] = value
    return result


def _read(path: Path) -> Review:
    try:
        return _parse(json.loads(read_text(path, str(path)), object_pairs_hook=_unique_keys))
    except (UnreadableError, TypeError, ValueError, RecursionError) as err:
        reason = err.message if isinstance(err, UnreadableError) else str(err)
        msg = f"{path}: cannot read credit review: {reason}"
        raise CheckError(msg) from err


def _label(person: Person) -> str:
    name = person.name or "(no name)"
    return f"{name!r} ({person.orcid})" if person.orcid else repr(name)


def _unmatched(matches: list[int], count: int, term: str) -> str | None:
    if not matches:
        return "has no matching identity in the review"
    if len(matches) > 1:
        return "matches more than one reviewed identity"
    if matches[0] >= count:
        group = "acknowledged contributors" if term == "author" else "authors"
        return f"belongs in the approved {group}"
    return None


def _compare_people(doc: Doc, term: str, expected: tuple[Person, ...], other: tuple[Person, ...]) -> Iterable[Finding]:
    errors = [f"entry {i} has no readable name or ORCID" for field, i in doc.unreadable_people if field == term]
    warnings, seen = [], []
    people = expected + other
    for person in doc.record.get(term, ()):
        label = _label(person)
        matches = _matches(person, people)
        if problem := _unmatched(matches, len(expected), term):
            errors.append(f"{label} {problem}")
            continue
        index = matches[0]
        approved = expected[index]
        if not _credit_name_matches(person, approved):
            errors.append(f"{label} and {_label(approved)} share an ORCID but have different names")
        if approved.orcid and not person.orcid:
            warnings.append(f"{label} is missing the approved ORCID")
        if index in seen:
            errors.append(f"{label} appears more than once")
        else:
            seen.append(index)
    missing = [_label(person) for i, person in enumerate(expected) if i not in seen]
    if missing:
        detail = f"missing from the file: {', '.join(missing)}"
        (errors if term == "author" else warnings).append(detail)
    if term == "author" and seen != sorted(seen):
        errors.append("the approved authors appear in a different order")
    if errors:
        yield Finding(doc.path, term, "credit-review-mismatch", "; ".join(errors))
    if warnings:
        yield Finding(doc.path, term, "credit-review-incomplete", "; ".join(warnings))


def compare_credit_review(path: Path, docs: list[Doc], dataset_path: str | None) -> Iterable[Finding]:
    """Report differences on the software citation files selected by the normal check."""
    review = _read(path)
    citations = [
        doc for doc in docs if doc.format in CITATION_FILES.values() and not doc.is_dataset and doc.path != dataset_path
    ]
    if not citations:
        msg = "credit review needs at least one selected software citation file"
        raise CheckError(msg)
    for doc in citations:
        if not doc.readable:
            continue  # check already reports the parser error
        version = doc.record.get("version")
        if version != review.version and (
            version is None or codecs.version_key(version) != codecs.version_key(review.version)
        ):
            actual = repr(version) if version is not None else "missing"
            yield Finding(doc.path, "version", "credit-review-mismatch", f"{actual}, approved {review.version!r}")
        yield from _compare_people(doc, "author", review.authors, review.acknowledged)
        if "contributor" in doc.slots:
            yield from _compare_people(doc, "contributor", review.acknowledged, review.authors)
        elif review.acknowledged:
            yield Finding(
                doc.path, "contributor", "credit-review-unsupported", "this format has no separate contributor field"
            )
