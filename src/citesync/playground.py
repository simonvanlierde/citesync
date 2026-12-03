"""Browser generation adapter; each request uses an isolated, temporary repository."""

import base64
import io
import json
import tempfile
import zipfile
from dataclasses import replace
from pathlib import Path
from typing import Any

from ruamel.yaml import YAML

from citesync.check import check, keyword_key
from citesync.codecs import clean
from citesync.config import Config
from citesync.errors import CheckError
from citesync.export import citations
from citesync.formats import FORMAT_OF, Doc, Person, given_family, load, read_doc
from citesync.formats import person as read_person
from citesync.lint import lint_text
from citesync.mapping import Mapping, load_mapping
from citesync.playground_exports import package_templates
from citesync.write import NEW_CODEMETA_VERSION, init, new_codemeta, write

_FORM_FIELDS = (
    ("title", "name"),
    ("description", "description"),
    ("version", "version"),
    ("license", "license"),
    ("repository", "codeRepository"),
)


def generate(payload: dict[str, Any]) -> dict[str, Any]:
    """Generate previews with the installed engine, without touching a user's repo.

    ``details`` contains a title, optional description/version/licence/repository and
    structured authors. Otherwise ``filename`` and ``text`` supply one supported file.
    ``names`` optionally corrects inferred given/family names in their displayed order.
    ``archive=True`` adds a citation ZIP on request. Input configuration is not loaded.
    ``edit=True`` returns form values retaining CodeMeta metadata. ``draft=True``
    serializes partial details without generating exports. Errors propagate as ``CheckError``.
    """
    _validate_request(payload)
    with tempfile.TemporaryDirectory(prefix="citesync-preview-") as directory:
        return _generate(Path(directory), payload)


def _people_input(value: object, *, form: bool = False) -> bool:
    return isinstance(value, list) and all(
        isinstance(person, dict)
        and all(isinstance(person.get(field, ""), str) for field in ("given", "family"))
        and (
            not form
            or (isinstance(person.get("metadata", {}), dict) and isinstance(person.get("organization", False), bool))
        )
        for person in value
    )


def _validate_request(payload: dict[str, Any]) -> None:
    details = payload.get("details", {})
    if (
        not isinstance(payload.get("filename", ""), str)
        or any(not isinstance(payload.get(option, False), bool) for option in ("archive", "draft", "edit"))
        or not _people_input(payload.get("names", []))
        or not isinstance(details, dict)
        or not isinstance(details.get("document", {}), dict)
        or any(not isinstance(details.get(field, ""), str) for field, _ in _FORM_FIELDS)
        or not _people_input(details.get("authors", []), form=True)
    ):
        msg = "give a filename and text or project details, with optional author corrections"
        raise CheckError(msg)


def lint(payload: str | dict[str, Any]) -> dict[str, Any]:
    """The ``citesync lint --format jsonl`` line for one metadata text in any supported format.

    Accepts a raw CodeMeta JSON string or ``{"text": str, "filename": str}``.

    Raises:
        CheckError: when ``filename`` isn't supported or ``text`` is over 1 MB.
    """
    if isinstance(payload, str):
        text, filename = payload, "codemeta.json"
    elif isinstance(payload, dict):
        text = payload.get("text", "")
        filename = payload.get("filename", "codemeta.json")
    else:
        msg = "Choose a supported citation or package metadata file."
        raise CheckError(msg)
    if filename not in FORMAT_OF:
        msg = "Choose a supported citation or package metadata file."
        raise CheckError(msg)
    if not isinstance(text, str) or len(text.encode("utf-8")) > 1_000_000:
        msg = "Use a file smaller than 1 MB."
        raise CheckError(msg)
    return {"file": filename, "findings": [f.as_dict() for f in lint_text(text, filename, filename=filename)]}


def _generate(root: Path, payload: dict[str, Any]) -> dict[str, Any]:  # noqa: C901 - input, review and output paths
    filename = payload.get("filename", "codemeta.json")
    text = payload.get("text", "")
    if "details" in payload:
        filename, text = "codemeta.json", _details(payload["details"], draft=bool(payload.get("draft")))
    if filename not in FORMAT_OF:
        msg = "Choose a supported citation or package metadata file."
        raise CheckError(msg)
    if not isinstance(text, str) or len(text.encode("utf-8")) > 1_000_000:
        msg = "Use a metadata file smaller than 1 MB."
        raise CheckError(msg)
    if "details" in payload and payload.get("draft"):
        return {"draft": text}
    (root / filename).write_text(text, encoding="utf-8", newline="")
    mapping = load_mapping()
    source = read_doc(root, filename, mapping)
    if not source.record.get("name") or not any(p.name for p in source.record.get("author", ())):
        if payload.get("edit"):
            return _partial_details(source, text, mapping)
        msg = "Add a software title and at least one author."
        raise CheckError(msg)
    if filename == "CITATION.cff":
        skipped, splits = {}, []
    else:
        _, skipped, splits, _ = init(root, Config(source=filename, manifests=()), mapping)
    review = [{"original": name, "given": given, "family": family} for name, given, family in splits]
    if "names" in payload:
        _correct_names(root, payload["names"], splits, source.record["author"])
    if source.format in {"r-description", "julia", "composer", "maven"}:
        metadata_source = source
        if "names" in payload:
            authors = read_doc(root, "CITATION.cff", mapping).record["author"]
            metadata_source = replace(source, record=source.record | {"author": authors})
        document = new_codemeta("codemeta.json", metadata_source, NEW_CODEMETA_VERSION, mapping, keyword_key(Config()))[
            0
        ]
        (root / "codemeta.json").write_text(document, encoding="utf-8")
    config = Config(files=("codemeta.json", ".zenodo.json"), manifests=())
    _, omitted, unreadable, _ = write(root, config, mapping)
    if unreadable:
        raise CheckError(unreadable[0].message)
    files = {
        name: (root / name).read_bytes().decode("utf-8")
        for name in ("CITATION.cff", "codemeta.json", ".zenodo.json")
        if (root / name).is_file()
    }
    findings, _, _ = check(root, Config(files=tuple(n for n in files if n != "CITATION.cff"), manifests=()))
    notes = [f"CITATION.cff: {term}: {reason}" for term, reason in sorted(skipped.items())]
    notes += [f"{filename}: {term}: {reason}" for term, reason in source.import_notes]
    notes += [f"{name}: {term}: {reason}" for (name, term), reason in sorted(omitted.items())]
    record = source.record | read_doc(root, "CITATION.cff", mapping).record
    exports, citation_notes = citations(record | {"_roles": source.roles})
    templates, template_notes = package_templates(record)
    files.update(exports)
    return {
        "files": files,
        **({"details": _form_details(record, json.loads(files["codemeta.json"]))} if payload.get("edit") else {}),
        "review": review,
        "notes": notes + citation_notes,
        "findings": [f.as_dict() for f in findings],
        **({"zip": _archive(files)} if payload.get("archive") else {}),
        "templates": templates,
        "template_notes": template_notes,
    }


def _archive(files: dict[str, str]) -> str:
    archive = io.BytesIO()
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
        for name, content in files.items():
            bundle.writestr(zipfile.ZipInfo(name), content, compress_type=zipfile.ZIP_DEFLATED)
    return base64.b64encode(archive.getvalue()).decode("ascii")


def _details(details: dict[str, Any], *, draft: bool = False) -> str:
    if not draft and any(not author.get("family", "").strip() for author in details.get("authors", [])):
        msg = "Add a family name for each author to see your files."
        raise CheckError(msg)
    data: dict[str, Any] = dict(details.get("document", {}))
    data.setdefault("@context", "https://w3id.org/codemeta/3.0")
    data.setdefault("@type", "SoftwareSourceCode")
    for field, term in _FORM_FIELDS:
        if value := details.get(field, "").strip():
            data[term] = value
        else:
            data.pop(term, None)
    original = data.get("author", [])
    if not isinstance(original, list):
        original = [original]
    roles = [node for node in original if isinstance(node, dict) and node.get("@type", node.get("type")) == "Role"]
    authors = []
    for author in details.get("authors", []):
        node = dict(author.get("metadata", {}))
        given, family = (author.get(key, "").strip() for key in ("given", "family"))
        original_name = node.get("name") or node.get("givenName") or node.get("familyName")
        if (
            not author.get("organization")
            and not given
            and bool(node.get("givenName")) != bool(node.get("familyName"))
            and isinstance(original_name, str)
            and clean(original_name) == family
        ):
            authors.append(node)  # The form shows the full name until the user supplies a split.
            continue
        for key in ("name", "givenName", "familyName", "@type", "type"):
            node.pop(key, None)
        if author.get("organization"):
            node.update({"@type": "Organization", "name": family})
        else:
            node["@type"] = "Person"
            node.update({key: value for key, value in (("givenName", given), ("familyName", family)) if value})
        authors.append(node)
    data["author"] = authors + roles
    return json.dumps(data, ensure_ascii=False, indent=2)


def _partial_details(source: Doc, text: str, mapping: Mapping) -> dict[str, Any]:
    document = (
        text
        if source.format == "codemeta"
        else new_codemeta("codemeta.json", source, NEW_CODEMETA_VERSION, mapping, keyword_key(Config()))[0]
    )
    return {"details": _form_details(source.record, json.loads(document))}


def _form_details(record: dict[str, Any], document: dict[str, Any]) -> dict[str, Any]:
    """Project form values plus their original metadata for edits that retain extra fields."""
    fields = {key: record.get(term, "") for key, term in _FORM_FIELDS}
    raw = document.get("author", [])
    if not isinstance(raw, list):
        raw = [raw]
    mapping = load_mapping()
    metadata = [
        node if isinstance(node, dict) else {}
        for node in raw
        if read_person("codemeta", node, "author[]", mapping, "author") is not None
    ]
    authors = []
    for p, node in zip(record.get("author", ()), metadata, strict=True):
        given, family = (p.given, p.family) if p.organization else given_family(p)
        if not family:  # one string the rules can't split: the whole name is the family name
            given, family = None, p.name or ""
        authors.append({"given": given or "", "family": family, "organization": p.organization, "metadata": node})
    fields["authors"] = authors
    fields["document"] = document
    return fields


def _correct_names(
    root: Path, names: list[dict[str, str]], splits: list[tuple[str, str, str]], people: tuple[Person, ...]
) -> None:
    if len(names) != len(splits) or any(not n.get("family", "").strip() for n in names):
        msg = "Give each reviewed author a family name, or use structured citation metadata for organisations."
        raise CheckError(msg)
    data = load(root / "CITATION.cff", "CITATION.cff")
    corrections = iter(names)
    for author, person in zip(data["authors"], people, strict=True):
        if person.family is None and not person.organization and author.get("family-names"):
            corrected = next(corrections)
            if given := corrected.get("given", "").strip():
                author["given-names"] = given
            else:  # a one-word name has none, and CFF's schema refuses an empty string
                author.pop("given-names", None)
            author["family-names"] = corrected["family"].strip()
    yaml = YAML()
    yaml.indent(mapping=2, sequence=4, offset=2)
    with (root / "CITATION.cff").open("w", encoding="utf-8") as stream:
        yaml.dump(data, stream)
