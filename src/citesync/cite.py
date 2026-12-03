"""Build citations from public metadata while keeping source evidence available."""

import re
from asyncio import run
from dataclasses import asdict
from functools import cache
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

from citesync import CITATION_FORMATS
from citesync.cite_evidence import openalex_evidence, work_id
from citesync.cite_http import FetchOne, Responses, fetch_cli
from citesync.cite_sources import Identifier, Work, arxiv_id, doi, identifier, resolve_work
from citesync.config import Config
from citesync.errors import CheckError
from citesync.export import render
from citesync.formats import Doc
from citesync.mapping import Mapping, load_mapping, source_pin
from citesync.write import citation_file, skipped_notes


def _render(work: Work, fmt: str, mapping: Mapping) -> tuple[str, list[str]]:
    if fmt not in {"cff", "codemeta"}:
        return render(fmt, work.record, kind=work.kind, split=False)
    if work.kind not in {"software", "dataset"}:
        msg = f"{fmt} is available for software and dataset citations"
        raise CheckError(msg)
    if fmt == "cff" and not work.record.get("author"):
        msg = f"{work.source}: CFF requires at least one named author"
        raise CheckError(msg)
    doc = Doc(work.source, "", work.record, frozenset(), None, release=True)
    with TemporaryDirectory() as root:
        text, skipped = citation_file(fmt, Path(root), Config(), doc, mapping, resource_type=work.kind)
    return text, skipped_notes(skipped)


def _unversioned(arxiv: str) -> str:
    return re.sub(r"v\d+$", "", arxiv, flags=re.IGNORECASE).casefold()


def _check_evidence(work: Work, evidence: dict[str, object]) -> None:
    source_doi = doi(evidence.get("doi"))
    work_doi = doi(work.record.get("identifier"))
    if source_doi and work_doi and source_doi.casefold() == work_doi.casefold():
        return
    location = evidence.get("primary_location")
    landing = location.get("landing_page_url") if isinstance(location, dict) else None
    if (
        isinstance(landing, str)
        and (source_arxiv := arxiv_id(landing))
        and work.record.get("arxiv")
        and _unversioned(source_arxiv) == _unversioned(work.record["arxiv"])
    ):
        return
    msg = "OpenAlex work does not match the citation's DOI or arXiv ID"
    raise CheckError(msg)


def cite(
    query: Identifier,
    fmt: str,
    *,
    preferred: bool,
    openalex: str | None,
    replay: Path | None,
    save_responses: Path | None,
    capture: bool = False,
) -> tuple[str, list[str], dict[str, object]]:
    """Resolve and render one citation with its exact source and optional evidence."""
    http = Responses(_mapping_hash(), fetch_cli if replay is None else None)
    if replay is not None:
        if replay.is_dir():
            http.load_directory(replay)
        else:
            http.load_file(replay)
    text, notes, result = run(_cite(query, fmt, preferred=preferred, openalex=openalex, http=http))
    if save_responses is not None:
        http.save(save_responses)
    if capture:
        result["capture"] = http.capture()
    return text, notes, result


async def cite_request(payload: object, fetch_one: FetchOne | None = None) -> dict[str, object]:  # noqa: C901
    """Resolve and render a public identifier, or replay a recorded lookup without network I/O.

    The request takes an identifier and optional format, preferred, openalex, capture or replay.
    A replay bundles the parsed responses.json as manifest and the base64 response files as files.
    A request with capture enabled returns the same bundle as capture.
    """
    from citesync.cli import output_data  # noqa: PLC0415 - cli imports cite only for that command

    if not isinstance(payload, dict) or not isinstance(value := payload.get("identifier"), str):
        msg = "give a citation identifier"
        raise CheckError(msg)
    try:
        query = identifier(value)
    except ValueError as err:
        raise CheckError(str(err)) from err
    fmt = payload.get("format", "bibtex")
    if fmt not in CITATION_FORMATS:
        msg = f"choose a citation format: {', '.join(CITATION_FORMATS)}"
        raise CheckError(msg)
    capture = payload.get("capture", False)
    preferred = payload.get("preferred", False)
    if not isinstance(capture, bool) or not isinstance(preferred, bool):
        msg = "capture and preferred must be true or false"
        raise CheckError(msg)
    if preferred and query.provider != "github":
        msg = "preferred requires a GitHub repository URL"
        raise CheckError(msg)
    openalex = payload.get("openalex")
    if openalex is not None and (not isinstance(openalex, str) or work_id(openalex) is None):
        msg = "use an OpenAlex work ID such as W1234 or https://openalex.org/W1234"
        raise CheckError(msg)
    replay = "replay" in payload
    if replay and capture:
        msg = "choose capture or replay, not both"
        raise CheckError(msg)
    if not replay and fetch_one is None:
        msg = "supply a replay capture to cite without network access"
        raise CheckError(msg)
    http = Responses(_mapping_hash(), None if replay else fetch_one)
    if replay:
        http.load_json(payload["replay"])
    _, _, result = await _cite(query, fmt, preferred=preferred, openalex=openalex, http=http)
    if capture:
        result["capture"] = http.capture()
    return output_data(**result)


@cache
def _mapping_hash() -> str:
    return sha256(Path(__file__).with_name("mapping-local.json").read_bytes()).hexdigest()


async def _cite(
    query: Identifier, fmt: str, *, preferred: bool, openalex: str | None, http: Responses
) -> tuple[str, list[str], dict[str, object]]:
    mapping = load_mapping()
    work = await resolve_work(query, http, mapping)
    selected = work
    if preferred:
        if work.preferred is None:
            msg = work.preferred_issue or f"{work.source}: no preferred citation"
            raise CheckError(msg)
        selected = work.preferred

    text, notes = _render(selected, fmt, mapping)
    evidence = await openalex_evidence(openalex, http.required) if openalex else None
    if evidence is not None:
        _check_evidence(selected, evidence)
    result: dict[str, object] = {
        "input": asdict(query),
        "work": asdict(work),
        "selected": "preferred" if preferred else "main",
        "citation": {"format": fmt, "text": text},
        "notes": notes,
        "provenance": {**http.manifest(), "mapping": source_pin()},
    }
    if evidence is not None:
        result["openalex"] = evidence
    return text, notes, result
