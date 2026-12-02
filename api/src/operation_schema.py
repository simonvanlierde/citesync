"""OpenAPI contracts for operations on explicit inputs."""

from collections.abc import Callable, Iterable, Mapping

_SUMMARIES = {
    "check": "Check files against a source",
    "cite": "Look up a public citation or replay a capture",
    "config": "Show the config in use",
    "explain": "Explain a rule",
    "export": "Render a citation from a repository snapshot",
    "generate": "Generate citation files and package templates",
    "init": "Preview a new CITATION.cff",
    "lookup": "Find fields by CodeMeta term or field path",
    "validate": "Lint named metadata files independently",
    "write": "Preview edits that sync files with their source",
}

_TEXT = {"type": "string"}
_TEXTS = {"type": "array", "items": _TEXT}
_FILES = {"type": "object", "propertyNames": {"minLength": 1}, "additionalProperties": _TEXT}
_FALSE = {"type": "boolean", "default": False}


def _ref(name: str) -> dict:
    return {"$ref": f"#/components/schemas/{name}"}


def _output(name: str) -> dict:
    return _ref(f"Output/properties/{name}")


def _array(items: dict) -> dict:
    return {"type": "array", "items": items}


def _object(properties: dict, *required: str) -> dict:
    return {
        "type": "object",
        "properties": properties,
        **({"required": list(required)} if required else {}),
    }


def _output_with(properties: dict, *required: str, base: str = "Output") -> dict:
    return {"allOf": [_ref(base), _object(properties, *required)]}


def _generation() -> dict:
    from citesync.formats import FORMAT_OF  # noqa: PLC0415

    names = {"given": _TEXT, "family": _TEXT}
    author = _object(
        {**names, "organization": _FALSE, "metadata": {"type": "object"}},
    )
    details = _object(
        dict.fromkeys(("title", "description", "version", "license", "repository"), _TEXT)
        | {
            "authors": _array(author),
            "document": {"type": "object", "description": "Original CodeMeta fields retained when editing."},
        }
    )
    return {
        "GenerateDetails": details,
        "GenerateRequest": _object(
            {
                "filename": {"enum": list(FORMAT_OF), "default": "codemeta.json"},
                "text": _TEXT | {"description": "One metadata file, up to 1 MB of UTF-8 text."},
                "details": _ref("GenerateDetails"),
                "names": _array(_object(names, "family"))
                | {"description": "Corrected names in the order of the previous result's review list."},
                "archive": _FALSE | {"description": "Include a base64 ZIP of the citation files."},
                "edit": _FALSE | {"description": "Return editable details and retained CodeMeta fields."},
                "draft": _FALSE | {"description": "With details, return editable CodeMeta without generating files."},
            }
        )
        | {"anyOf": [{"required": ["text"]}, {"required": ["details"]}]},
        "GenerateResult": {
            "anyOf": [
                _object(
                    {
                        "files": _FILES,
                        "templates": _FILES,
                        "template_notes": _TEXTS,
                        "notes": _TEXTS,
                        "findings": _output("findings"),
                        "review": _array(_object({"original": _TEXT} | names, "original", "given", "family")),
                        "details": _ref("GenerateDetails"),
                        "zip": _TEXT | {"contentEncoding": "base64", "contentMediaType": "application/zip"},
                    },
                    "files",
                    "templates",
                    "template_notes",
                    "notes",
                    "findings",
                    "review",
                ),
                _object({"draft": _TEXT}, "draft"),
                _object({"details": _ref("GenerateDetails")}, "details") | {"not": {"required": ["files"]}},
            ]
        },
    }


def _repository() -> dict:
    from citesync.repository import _CITATION_FILES, _EXPORT_FORMATS  # noqa: PLC0415

    file_options = {
        "files": _FILES | {"description": "Repository-relative paths mapped to UTF-8 file contents."},
        "source": _TEXT | {"description": "Override the configured source path."},
        "dataset_codemeta": _TEXT | {"description": "Override the dataset CodeMeta path."},
        "dataset_license": _TEXT | {"description": "Override the dataset licence."},
        "tags": _TEXTS | {"description": "Repository tag names used for version checks."},
    }
    formats = {"enum": [*_EXPORT_FORMATS, *_CITATION_FILES]}
    check_options = _object({**file_options, "report_format": {"enum": ["json", "sarif"], "default": "json"}}, "files")
    report = {"unused_ignores": _TEXTS, "sarif": _ref("Sarif")}
    edits = {"files": _FILES, "diff": _TEXT | {"description": "Unified diff against the supplied files."}}
    skip = _object({"file": _TEXT, "term": _TEXT, "reason": _TEXT}, "file", "term", "reason")
    write = {
        **edits,
        "written_files": _output("written_files"),
        "fixed": _output("fixed"),
        "skipped": _array(skip),
        "unreadable": _output("findings"),
        "fixed_findings": _output("findings"),
    }
    return {
        "CheckRequest": check_options,
        "WriteRequest": check_options,
        "ConfigRequest": _object(file_options, "files"),
        "InitRequest": _ref("ConfigRequest"),
        "ExportRequest": _object({**file_options, "format": formats}, "files", "format"),
        "CheckResult": _output_with(report, base="Report"),
        "WriteResult": _output_with({**report, **write}, *write, base="Report"),
        "InitResult": _output_with(edits, *edits, "written", "skipped", "name_splits", "notes"),
        "ExportResult": _object({"format": formats, "text": _TEXT, "notes": _TEXTS}, "format", "text", "notes"),
        "ConfigResult": _output_with({"text": _TEXT}, "root", "origin", "config", "text"),
    }


def _citations() -> dict:
    from citesync.cite import _CITATION_FORMATS  # noqa: PLC0415

    sha = {"type": "string", "pattern": "^[0-9a-f]{64}$"}
    file_name = {"type": "string", "pattern": "^response-(10|[1-9])[.]bin$"}
    row = _object(
        {
            "provider": {"enum": ["arxiv", "crossref", "datacite", "github", "openalex"]},
            "url": {"type": "string", "format": "uri"},
            "status": {"enum": [200, 404]},
            "retrieved_at": {"type": "string", "format": "date-time"},
            "sha256": sha,
            "file": file_name,
        },
        "provider",
        "url",
        "status",
        "retrieved_at",
        "sha256",
        "file",
    )
    manifest = _object(
        {"schema_version": {"const": 1}, "mapping_sha256": sha, "responses": _array(row) | {"maxItems": 10}},
        "schema_version",
        "mapping_sha256",
        "responses",
    )
    fields = ("input", "work", "selected", "citation", "notes", "provenance")
    return {
        "CiteCapture": _object(
            {
                "manifest": manifest,
                "files": {
                    "type": "object",
                    "propertyNames": file_name,
                    "maxProperties": 10,
                    "additionalProperties": _TEXT | {"contentEncoding": "base64"},
                },
            },
            "manifest",
            "files",
        ),
        "CiteRequest": _object(
            {
                "identifier": _TEXT | {"description": "DOI, arXiv ID or URL, public GitHub URL, or OpenAlex work ID."},
                "format": {"enum": list(_CITATION_FORMATS), "default": "bibtex"},
                "preferred": _FALSE | {"description": "Select the preferred CFF citation from GitHub."},
                "openalex": _TEXT | {"description": "Add evidence from this matching OpenAlex work ID."},
                "capture": _FALSE | {"description": "Include the provider responses for later offline replay."},
                "replay": _ref("CiteCapture"),
            },
            "identifier",
        )
        | {"not": {"properties": {"capture": {"const": True}}, "required": ["capture", "replay"]}},
        "CiteResult": _object(
            {key: _output(key) for key in (*fields, "openalex")} | {"capture": _ref("CiteCapture")},
            *fields,
        ),
    }


def operation_schemas() -> dict:
    """Schema components referenced by the explicit-input operation paths."""
    return {
        **_generation(),
        **_repository(),
        **_citations(),
        "Sarif": _object({"version": {"const": "2.1.0"}, "runs": _array({"type": "object"})}, "version", "runs"),
        "ValidateRequest": _object(
            {
                "files": _FILES | {"minProperties": 1, "description": "Names mapped to UTF-8 metadata file contents."},
                "format": {"enum": ["json", "jsonl", "sarif"], "default": "json"},
            },
            "files",
        ),
        "ValidateResult": {"oneOf": [_ref("Report"), _object({"jsonl": _TEXT}, "jsonl"), _ref("Sarif")]},
        "ExplainRequest": _object({"rule": _TEXT}, "rule"),
        "ExplainResult": _output_with({}, "rule"),
        "LookupRequest": _object(
            {
                "query": _TEXT
                | {"default": "", "description": "Case-insensitive substring in a CodeMeta term or field path."}
            }
        ),
        "LookupResult": _object(
            {
                "mapping": _object({"tag": _TEXT, "commit": _TEXT}, "tag", "commit"),
                "fields": {
                    "type": "object",
                    "additionalProperties": {
                        "type": "object",
                        "additionalProperties": {"type": ["string", "null"]},
                    },
                },
            },
            "mapping",
            "fields",
        ),
    }


def operation_paths(operations: Iterable[str], errors: Callable[..., dict], request_bytes: Mapping[str, int]) -> dict:
    """Document each JSON POST operation using the router's request limits."""
    paths = {}
    for operation in sorted(operations):
        name = operation.capitalize()
        responses = errors(400, 413, 415, 429, 500)
        responses["400"]["description"] = "The request is not a JSON object or the operation cannot use its inputs."
        responses["413"]["description"] = f"The request exceeds {request_bytes[operation]:,} bytes."
        responses["415"]["description"] = "The request is not UTF-8 application/json."
        responses["429"]["description"] = "The client exceeded the API request limit. See Retry-After."
        responses["500"]["description"] = "The operation failed unexpectedly."
        summary = _SUMMARIES[operation]
        paths[f"/{operation}"] = {
            "post": {
                "operationId": operation,
                "summary": summary,
                "requestBody": {"required": True, "content": {"application/json": {"schema": _ref(f"{name}Request")}}},
                "responses": {
                    "200": {
                        "description": "The result. Returned even when there are error findings.",
                        "headers": {"Cache-Control": {"schema": {"const": "no-store"}}},
                        "content": {"application/json": {"schema": _ref(f"{name}Result")}},
                    },
                    **responses,
                },
            }
        }
    return paths
