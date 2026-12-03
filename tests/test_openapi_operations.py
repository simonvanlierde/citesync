"""Requests and responses for each new operation match the published schemas."""

import json
from asyncio import run

import pytest
from jsonschema import Draft202012Validator
from lint_api import openapi

from citesync.surface import OPERATIONS, run_local

_CFF = """cff-version: 1.2.0
title: Lens Calibration
version: 1.2.1
message: Please cite this software.
authors:
  - family-names: Valence
"""
_REPO = {"files": {"CITATION.cff": _CFF, "package.json": '{"name":"lens-calibration","version":"1.0.0"}'}}
_GENERATE = {"details": {"title": "Lens Calibration", "authors": [{"family": "Valence"}]}}


def _validate(document: dict, schema: dict, value: object) -> None:
    Draft202012Validator({**schema, "components": document["components"]}).validate(value)


@pytest.mark.parametrize(
    ("operation", "payload"),
    [
        ("generate", _GENERATE | {"archive": True, "edit": True}),
        ("generate", {"details": {"title": "Lens Calibration"}, "draft": True}),
        ("generate", {"filename": "CITATION.cff", "text": _CFF}),
        ("generate", {"filename": "package.json", "text": '{"name":"lens-calibration"}', "edit": True}),
        ("validate", {"files": {"example.json": "not JSON"}}),
        ("validate", {"files": {"example.json": "not JSON"}, "format": "jsonl"}),
        ("validate", {"files": {"example.json": "not JSON"}, "format": "sarif"}),
        ("check", _REPO | {"tags": ["v1.2.2"], "report_format": "sarif"}),
        ("write", _REPO),
        ("init", {"files": {"package.json": '{"name":"lens-calibration","author":"Ada Valence"}'}}),
        ("export", _REPO | {"format": "bibtex"}),
        ("config", _REPO),
        ("explain", {"rule": "name-mismatch"}),
        ("lookup", {"query": "version"}),
    ],
)
def test_operation_schemas_match_payloads(operation: str, payload: dict) -> None:
    document = json.loads(openapi())
    post = document["paths"][f"/{operation}"]["post"]
    _validate(document, post["requestBody"]["content"]["application/json"]["schema"], payload)
    _validate(
        document, post["responses"]["200"]["content"]["application/json"]["schema"], run_local(operation, payload)
    )


def test_openapi_lists_operations_and_problem_responses() -> None:
    document = json.loads(openapi())
    for name in OPERATIONS:
        post = document["paths"][f"/{name}"]["post"]
        assert post["requestBody"]["required"]
        status = {"200", "400", "413", "415", "429", "500"}
        assert set(post["responses"]) == (status | {"502", "504"} if name == "cite" else status)
        assert post["responses"]["429"]["headers"]["Retry-After"]
        problem = post["responses"]["400"]["content"]["application/problem+json"]["schema"]
        assert problem["$ref"] == "#/components/schemas/Problem"
    assert {"/lint", "/rules", "/", "/openapi.json"} <= set(document["paths"])


def test_citation_schema_accepts_live_capture_and_replay() -> None:
    from citesync.cite import cite_request  # noqa: PLC0415

    async def fetch(url: str) -> tuple[int, bytes]:
        assert url == "https://api.crossref.org/works/10.12345%2FExample"
        return 200, b'{"message":{"DOI":"10.12345/Example","title":["Lens Calibration"],"type":"journal-article"}}'

    document = json.loads(openapi())
    post = document["paths"]["/cite"]["post"]
    request = post["requestBody"]["content"]["application/json"]["schema"]
    response = post["responses"]["200"]["content"]["application/json"]["schema"]
    payload = {"identifier": "10.12345/Example", "capture": True}
    _validate(document, request, payload)
    result = run(cite_request(payload, fetch))
    _validate(document, response, json.loads(json.dumps(result)))
    replay = {"identifier": payload["identifier"], "replay": result["capture"]}
    _validate(document, request, replay)
    _validate(document, response, json.loads(json.dumps(run(cite_request(replay)))))
    _validate(document, request, replay | {"replay": json.loads(json.dumps(result))})


def test_each_openapi_component_is_valid_json_schema() -> None:
    document = json.loads(openapi())
    for schema in document["components"]["schemas"].values():
        Draft202012Validator.check_schema(schema)


@pytest.mark.parametrize("operation", ["check", "init", "write", "config", "export", "validate"])
def test_openapi_documents_explicit_input_file_cap(operation: str) -> None:
    from citesync.repository import MAX_INPUT_FILES  # noqa: PLC0415

    document = json.loads(openapi())
    post = document["paths"][f"/{operation}"]["post"]
    schema = post["requestBody"]["content"]["application/json"]["schema"]
    options = {"format": "bibtex"} if operation == "export" else {}
    files = {f"{index}.json": "{}" for index in range(MAX_INPUT_FILES)}
    validator = Draft202012Validator({**schema, "components": document["components"]})
    assert validator.is_valid({"files": files, **options})
    assert not validator.is_valid({"files": files | {"extra.json": "{}"}, **options})
