"""Read citation, package and distribution metadata into one record keyed by CodeMeta terms.

The mapping says where a term sits. The adapters here only reshape what a path
can't express (Cargo workspace inheritance, npm strings that may be objects,
PEP 621 ``dynamic``), and the codecs in :mod:`citesync.codecs` read the spelling.
The import adapters (:mod:`citesync.core_metadata`, :mod:`citesync.research_metadata`)
parse their syntax into the format's own shape, which the format's rows then read.
"""

import errno
import functools
import json
import os
import re
import stat
import tomllib
import unicodedata
from collections.abc import Iterable, Iterator
from copy import copy
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import Any, NoReturn, override

from ruamel.yaml import YAML
from ruamel.yaml.constructor import BaseConstructor, SafeConstructor
from ruamel.yaml.error import MarkedYAMLError, YAMLError
from ruamel.yaml.nodes import MappingNode, Node, ScalarNode

from citesync import codecs
from citesync.errors import CheckError, UnreadableError, did_you_mean
from citesync.mapping import (
    EXPORT_TERMS,
    IMPORTED,
    PEOPLE,
    PERSON_TERMS,
    TERMS,
    Mapping,
    Vocabulary,
    context_terms,
    load_mapping,
    person_terms,
    relative,
    resolve,
    vocabulary,
)

CITATION_FILES = {"CITATION.cff": "cff-1.2.0", "codemeta.json": "codemeta", ".zenodo.json": "zenodo"}
MANIFESTS = {
    "pyproject.toml": "pep621",
    "Cargo.toml": "cargo",
    "package.json": "npm",
    "typst.toml": "typst",
    "_extension.yml": "quarto",
    "_extension.yaml": "quarto",
}
ONE_AUTHOR = frozenset({"npm", "quarto"})
"""The formats whose one ``author`` is a single entry, not a list."""
IMPORTS = {
    "PKG-INFO": "pkg-info",
    "METADATA": "pkg-info",
    "DESCRIPTION": "r-description",
    "Project.toml": "julia",
    "JuliaProject.toml": "julia",
    "composer.json": "composer",
    "pom.xml": "maven",
}
DATASET_FILES = {"ro-crate-metadata.json": "ro-crate", "croissant.json": "croissant"}
"""Compared like a manifest and never written; see :data:`citesync.mapping.DATASETS`."""
FORMAT_OF = CITATION_FILES | MANIFESTS | IMPORTS | DATASET_FILES
_JSONLD = frozenset({"codemeta", *DATASET_FILES.values()})
"""The schema.org formats: a person's @id is its ORCID, a lone name is an Organization's, keywords may be a string."""
CODEMETA_VERSIONS = ("2.0", "3.0", "3.1", "4.0")
CFF_VERSIONS = ("1.2.0",)

_CODEMETA_CONTEXT = re.compile(r"^https?://w3id\.org/codemeta/v?(\d+\.\d+)/?$")
_NPM_BARE_REPO = re.compile(r"^[\w.-]+/[\w.-]+$")
_URL_LABELS = {"source": "Source", "sourcecode": "Source", "repository": "Repository", "homepage": "Homepage"}
_TOML_AT = re.compile(r" \(at (?:line (\d+), column (\d+)|end of document)\)$")
_CODEMETA_2_DOI = "https://doi.org/10.5063/schema/codemeta-2.0"
_SCHEMA_ORG = frozenset({"http://schema.org/", "https://schema.org/"})
_CODEMETA_TERMS = frozenset({"https://codemeta.github.io/terms/", "https://w3id.org/codemeta/terms/"})  # 2.0-3.1, 4.0
_KEYWORD_COMMAS = re.compile("[,\uff0c\u3001]")  # ASCII, full-width and ideographic commas


_YAML_NULL = "tag:yaml.org,2002:null"


class _MetadataYAMLConstructor(BaseConstructor):
    """Read YAML nulls as absent while preserving the spelling of other scalars."""

    @override
    def construct_mapping(self, node: Node, deep: bool = False) -> dict[Any, Any]:
        if isinstance(node, MappingNode) and any(key.tag == _YAML_NULL for key, _ in node.value):
            node = copy(node)
            node.value = [
                # An alias to the same node in a value still needs to read as null.
                (ScalarNode("tag:yaml.org,2002:str", key.value, key.start_mark, key.end_mark), value)
                if isinstance(key, ScalarNode) and key.tag == _YAML_NULL
                else (key, value)
                for key, value in node.value
            ]
        return super().construct_mapping(node, deep=deep)


_MetadataYAMLConstructor.add_constructor(_YAML_NULL, SafeConstructor.construct_yaml_null)


# the reason write and export give for each file that drops them (docs/decisions/0005-vocabulary-blind-roles.md)
ROLES_LEFT_OUT = "CodeMeta contribution roles; codemeta.json keeps them"


@dataclass(frozen=True)
class Person:
    """One author. ``name`` is ``"Given Family"``; a format with one name string has no parts.

    ``organization`` marks a CFF entity or a CodeMeta Organization, written back as one; it never
    makes two authors differ.
    """

    name: str | None
    given: str | None = None
    family: str | None = None
    orcid: str | None = None
    organization: bool = field(default=False, compare=False)


def given_family(p: Person) -> tuple[str | None, str]:
    """``p``'s given and family names, for a file that keeps them apart.

    With neither, ``name`` is split by :func:`codecs.split_name`.

    A person with only a given name keeps it. When ``name`` ends with it, family name first ("Hua Luogeng"
    with given name "Luogeng"), the words before are the family name; otherwise the family name is empty.
    The record itself leaves that family name out, as the shared name rules say; a file that needs one gets
    this guess, which `init` lists for review. The caller decides whether a person may be split: an
    organization's name has no parts.
    """
    if p.family is not None:
        return p.given, p.family
    if p.given is not None:
        words, part = (unicodedata.normalize("NFC", s).split() for s in (p.name or "", p.given))
        lead = len(words) - len(part)
        return p.given, " ".join(words[:lead]) if lead > 0 and words[lead:] == part else ""
    given, family = codecs.split_name(p.name)
    return given or None, family


def same_name(p: Person, q: Person) -> bool:
    """Equal names or equal parts, also for one-string names in family-first or comma order.

    Two split names in the opposite order still differ: there the parts say which is the family name.
    Parts decide for a CodeMeta name written family first ("Hua Luogeng") beside its parts.
    """
    if p.given and q.given and codecs.name_key(p.given) != codecs.name_key(q.given):
        return False  # the same whole name split in two places ("Hua Luogeng") is two readings, not one
    if p.given and p.family and q.given and q.family:
        return codecs.name_key(p.family) == codecs.name_key(q.family)
    a, b = codecs.name_key(p.name or ""), codecs.name_key(q.name or "")
    if a == b:
        return True
    p_split, q_split = bool(p.given and p.family), bool(q.given and q.family)
    if p_split == q_split:
        return False
    split, unsplit, one = (p, q, b) if p_split else (q, p, a)
    if "," in one and not unsplit.organization:
        given, family = codecs.split_name(unsplit.name)
        return [codecs.name_key(given), codecs.name_key(family)] == [
            codecs.name_key(part) for part in (split.given, split.family) if part
        ]
    return one in {codecs.name_key(f"{split.family}{sep}{split.given}") for sep in (" ", "")}


@dataclass(frozen=True)
class Doc:
    """One file as citesync sees it.

    Attributes:
        path: Relative to the repo root, with ``/``.
        format: The mapping's format id.
        record: Term to normalised value; a term with no value is left out.
        slots: Terms and person sub-terms the format has a place for (a non-null mapping path).
        version: The detected format version (CFF and codemeta only).
        is_dataset: Whether the citation file declares a dataset.
        release: False for a manifest that isn't released: a pyproject.toml with no
            ``[build-system]``, a private package.json.
        readable: False for a file citesync couldn't read, whose record is empty.
        import_notes: (term, message) for distribution values omitted during import.
        file_rules: For codemeta.json, (key path, rule id, message) from :func:`codemeta_rules`.
        unusable: The export-only terms the file holds a value for that citesync can't decode.
        zenodo_gaps: For a CITATION.cff with no .zenodo.json beside it, (key, rule id) for each
            key Zenodo refuses or drops when it archives a release.
        roles: For codemeta.json, how many Role entries ``author`` and ``contributor`` hold; no other format has them.
        unreadable_people: Citation credit entries with no readable name or ORCID, by term and list position.
    """

    path: str
    format: str
    record: dict[str, Any]
    slots: frozenset[str]
    version: str | None
    release: bool
    readable: bool = True
    zenodo_gaps: tuple[tuple[str, str], ...] = ()
    import_notes: tuple[tuple[str, str], ...] = ()
    file_rules: tuple[tuple[str, str, str], ...] = ()
    unusable: tuple[str, ...] = ()
    is_dataset: bool = False
    roles: int = 0
    unreadable_people: tuple[tuple[str, int], ...] = ()

    @property
    def is_citation(self) -> bool:
        """CITATION.cff, codemeta.json, .zenodo.json, or a dataset file, which copies codemeta.json whole.

        These agree on every field, keywords and release date too; a manifest only on what it shares.
        """
        return self.format in CITATION_FILES.values() or self.format in DATASET_FILES.values()


def format_of(path: str) -> str:
    """The format id of a file, from its name.

    Raises:
        CheckError: when the filename is not supported.
    """
    fmt = FORMAT_OF.get(PurePosixPath(path).name)
    if fmt is None:
        msg = f"{path}: not one of {', '.join(FORMAT_OF)}"
        raise CheckError(msg)
    return fmt


def inside(root: Path, rel: str) -> bool:
    """Whether ``rel`` resolves inside ``root``: a symlink may point anywhere in the repo, but not out of it."""
    return (root / rel).resolve().is_relative_to(root.resolve())


def read_doc(
    root: Path, rel: str, mapping: Mapping, *, keep_empty_contributors: bool = False, fmt: str | None = None
) -> Doc:
    """Read ``rel`` under ``root`` into its record.

    ``keep_empty_contributors`` preserves a Zenodo target's explicit empty contributors
    list, so a configured contributor type can fill it. Never set it for the source.

    Raises:
        UnreadableError: when the file resolves outside ``root``, can't be read or parsed, has a format version
            citesync doesn't read, or has a key holding a shape its format doesn't allow.
    """
    fmt = fmt or format_of(rel)
    if not inside(root, rel):  # an untrusted clone could point it at any file the user can read
        raise UnreadableError(rel, "resolves outside the repo root")
    return _read_doc(
        rel,
        mapping,
        fmt=fmt,
        data=load(root / rel, rel, mapping=mapping),
        file=root / rel,
        root=root,
        keep_empty_contributors=keep_empty_contributors,
    )


def read_standalone_doc(path: Path, rel: str, mapping: Mapping, *, fmt: str) -> Doc:
    """Read a named file without checking or reading its neighbors, using ``rel`` in diagnostics."""
    return _read_doc(rel, mapping, fmt=fmt, data=load(path, rel))


def read_standalone_text(text: str, filename: str, rel: str, mapping: Mapping, *, fmt: str) -> Doc:
    """Read metadata ``text`` as ``filename`` without disk I/O, using ``rel`` in diagnostics."""
    return _read_doc(rel, mapping, fmt=fmt, data=_parse_text(text, Path(filename), rel))


def _read_doc(
    rel: str,
    mapping: Mapping,
    *,
    fmt: str,
    data: dict[str, Any],
    file: Path | None = None,
    root: Path | None = None,
    keep_empty_contributors: bool = False,
) -> Doc:
    is_dataset = _citation_is_dataset(fmt, data)
    version = detect_version(fmt, data, rel)
    release = _is_release(fmt, data)
    record, file_rules, roles, unusable = {}, (), 0, []
    unreadable_people = []
    gaps = (
        zenodo_gaps(data)
        if root is not None
        and file is not None
        and fmt == CITATION_FILES["CITATION.cff"]
        and not file.with_name(".zenodo.json").is_file()
        else ()
    )
    try:
        if fmt == "codemeta" and version:
            file_rules = codemeta_rules(data, version, rel)
        data = _adapt(fmt, data, root, rel, mapping)
        if fmt == "codemeta":
            roles = len(role_entries(data))
        for term in TERMS + EXPORT_TERMS:
            path = mapping[fmt, term]
            if path is None:
                continue
            value = _read_term(fmt, term, data, path, mapping, unreadable_people=unreadable_people)
            if value is not None:
                record[term] = value
            elif term in EXPORT_TERMS and locate(fmt, term, data, path):
                unusable.append(term)
    except (AttributeError, TypeError) as err:  # a key holding a shape its format doesn't allow
        raise UnreadableError(rel, f"unexpected shape ({err})") from err
    except RecursionError as err:
        raise UnreadableError(rel, "metadata is nested too deeply") from err
    if keep_empty_contributors and fmt == "zenodo" and data.get("contributors") == []:
        record["contributor"] = ()
    return Doc(
        rel,
        fmt,
        record,
        slots(fmt, mapping),
        version,
        release,
        roles=roles,
        file_rules=file_rules,
        zenodo_gaps=gaps,
        import_notes=(
            tuple(data.get("_import_notes", ())) if fmt in IMPORTED and fmt not in {"composer", "maven"} else ()
        ),
        unusable=tuple(unusable),
        is_dataset=is_dataset,
        unreadable_people=tuple(unreadable_people),
    )


def _citation_is_dataset(fmt: str, data: dict[str, Any]) -> bool:
    if fmt == "codemeta":
        return codemeta_is_dataset(data)
    if fmt == "cff-1.2.0":
        return data.get("type") == "dataset"
    return fmt == "zenodo" and data.get("upload_type") == "dataset"


def codemeta_type_key(data: dict[str, Any]) -> str:
    """The root JSON-LD type key, respecting an inline override of CodeMeta's ``type`` alias."""
    context = data.get("@context")
    alias: object = "@type"
    for item in context if isinstance(context, list) else [context]:
        if item is None:
            alias = None
        elif codemeta_version(item):
            alias = "@type"
        elif isinstance(item, dict) and "type" in item:
            alias = item["type"]
    if isinstance(alias, dict):
        alias = alias.get("@id")
    return "type" if "@type" not in data and "type" in data and alias == "@type" else "@type"


def codemeta_is_dataset(data: dict[str, Any]) -> bool:  # noqa: C901 - ordered context definitions and null resets
    """Whether a root type expands to schema.org Dataset in the supported contexts.

    Only CodeMeta contexts and inline Dataset, schema and @vocab definitions are
    resolved. Unknown remote contexts cannot establish a compact Dataset type.
    Full schema.org Dataset IRIs need no context resolution.
    """
    schema: str | None = None
    vocab: str | None = None
    term: str | None = None
    has_term = False

    def iri(value: object) -> str | None:
        if isinstance(value, dict):
            value = value.get("@id")
        if not isinstance(value, str):
            return None
        return schema + value[7:] if value.startswith("schema:") and schema else value

    context = data.get("@context")
    for item in context if isinstance(context, list) else [context]:
        if version := codemeta_version(item):
            schema = "https://schema.org/" if version == "4.0" else "http://schema.org/"
        elif isinstance(item, dict):
            if "schema" in item:
                definition = item["schema"]
                schema = iri(definition)
                if isinstance(definition, dict) and definition.get("@prefix") is not True:
                    schema = None
            if "@vocab" in item:
                vocab = iri(item["@vocab"])
            if "Dataset" in item:
                has_term = True
                term = iri(item["Dataset"])
        else:
            schema = vocab = term = None
            has_term = False
    types = data.get(codemeta_type_key(data))
    dataset_iris = {"http://schema.org/Dataset", "https://schema.org/Dataset"}
    for kind in types if isinstance(types, list) else [types]:
        if not isinstance(kind, str):
            continue
        expanded = term if has_term else vocab + "Dataset" if vocab else None
        if (expanded if kind == "Dataset" else iri(kind)) in dataset_iris:
            return True
    return False


def zenodo_gaps(cff: dict[str, Any]) -> tuple[tuple[str, str], ...]:
    """The CITATION.cff keys Zenodo refuses or drops when it reads the file instead of a .zenodo.json.

    Zenodo loads ``license`` as one string, so a list fails the release, and it doesn't carry
    ``identifiers`` or ``references`` into the record (zenodo-rdm ``github/schemas.py``, 2026-10).
    A Zenodo DOI among the identifiers is no loss: Zenodo links its own records.
    """
    gaps = [("license", "zenodo-license-list")] if isinstance(cff.get("license"), list) else []
    ids = [i for i in cff.get("identifiers") or [] if not _zenodo_doi(i)]
    dropped = {"identifiers": ids, "references": cff.get("references")}
    return (*gaps, *((key, "zenodo-drops-field") for key, held in dropped.items() if held))


def _zenodo_doi(identifier: object) -> bool:
    return isinstance(identifier, dict) and "10.5281/zenodo." in str(identifier.get("value", "")).casefold()


# Range types a JSON string can be. A string where the range has none of these is text where an object belongs.
_TEXT_TYPES = frozenset({"Text", "URL", "Date", "DateTime", "Time", "Number", "Integer", "Float", "Boolean"})


def codemeta_rules(data: dict[str, Any], version: str, rel: str) -> tuple[tuple[str, str, str], ...]:
    """(key path, rule id, message) for the rules that read one codemeta.json alone, which check and lint share.

    These are ``context-not-codemeta`` and ``context-prefix-mismatch`` (:func:`context_rules`), ``unknown-term``,
    ``foreign-term``, ``wrong-type`` and ``text-not-object`` (:func:`stray_terms`), and ``role-dangling``
    (:func:`dangling_roles`).

    Raises:
        UnreadableError: when ``data``, the file ``rel``, nests too deeply for the walk.
    """
    try:
        terms = stray_terms(data, version)
    except RecursionError as err:  # json.loads takes deeper nesting than the term walk
        raise UnreadableError(rel, "metadata is nested too deeply") from err
    dangling = dangling_roles(data)
    roles = []
    for key in dict.fromkeys(k for k, _ in dangling):
        orcids = ", ".join(orcid for k, orcid in dangling if k == key)
        roles.append((key, "role-dangling", f"a Role points at {orcids}, which no Person in author or contributor has"))
    return (*context_rules(data), *terms, *roles)


def _context_items(context: object) -> list[object]:
    """The context entries still in effect after the last JSON-LD null reset."""
    items = context if isinstance(context, list) else [context]
    for i in range(len(items) - 1, -1, -1):
        if items[i] is None:
            return items[i + 1 :]
    return items


def _inline_contexts(data: dict[str, Any]) -> list[dict[str, Any]]:
    return [item for item in _context_items(data.get("@context")) if isinstance(item, dict)]


def _vocab(data: dict[str, Any]) -> object:
    """The ``@vocab`` in effect: the last inline ``@context`` object that sets one wins, as in JSON-LD."""
    return next((item["@vocab"] for item in reversed(_inline_contexts(data)) if "@vocab" in item), None)


def schema_vocab(data: dict[str, Any]) -> bool:
    """Whether the ``@vocab`` in effect in ``data`` is schema.org."""
    return isinstance(vocab := _vocab(data), str) and vocab in _SCHEMA_ORG


def context_rules(data: dict[str, Any]) -> tuple[tuple[str, str, str], ...]:
    """(key path, rule id, message) for the ``@context`` rules.

    ``context-not-codemeta`` when only a schema.org ``@vocab`` made ``data`` CodeMeta, then a
    ``context-prefix-mismatch`` for each ``codemeta`` or ``schema`` binding with the wrong IRI or a disabled flag.
    """
    found = []
    if codemeta_version(data.get("@context")) is None and schema_vocab(data):
        message = "no CodeMeta context; read as CodeMeta 4.0 because @vocab is schema.org"
        found.append(("@context", "context-not-codemeta", message))
    bound = {}
    for item in _inline_contexts(data):
        for prefix in ("codemeta", "schema"):
            if prefix in item:  # a later context overrides an earlier one
                bound[prefix] = item[prefix]
    for prefix, definition in bound.items():
        iri = definition.get("@id") if isinstance(definition, dict) else definition
        if iri is None:  # null undefines the prefix, and a definition without @id binds no IRI
            continue
        if prefix == "codemeta" and not (isinstance(iri, str) and iri in _CODEMETA_TERMS):
            message = f"codemeta is {json.dumps(iri)}, not a CodeMeta term namespace"
            found.append(("@context", "context-prefix-mismatch", message))
        elif prefix == "schema" and not (isinstance(iri, str) and iri in _SCHEMA_ORG):
            found.append(("@context", "context-prefix-mismatch", f"schema is {json.dumps(iri)}, not schema.org"))
        elif isinstance(definition, dict) and definition.get("@prefix") is not True:
            found.append(
                ("@context", "context-prefix-mismatch", f"{prefix} needs @prefix: true in its object definition")
            )
    return tuple(found)


def stray_terms(data: dict[str, Any], version: str) -> tuple[tuple[str, str, str], ...]:
    """(key path, rule id, message) for each key its CodeMeta ``version`` doesn't define, or value off its range.

    A value is checked against its term's range by :func:`_off_range`.

    The version's term list also checks the suffix of a ``codemeta:`` key. A ``schema:`` key passes unchecked.
    An unknown key is ``foreign-term`` when it may come from another context: an IRI, a key with another
    prefix, or a term of an inline context object. This also applies when the file names a remote context
    besides CodeMeta or sets ``@vocab`` to anything but schema.org, or the key sits under an object with its own
    ``@context``. Under a schema.org ``@vocab`` an unknown key is ``foreign-term`` too, and the values of CodeMeta
    terms are still checked, since CodeMeta's terms are schema.org's. Otherwise the key is ``unknown-term``.
    A path joins nested keys with dots, without list indexes, and is reported once.
    Neither is looked inside, and nor is ``@context`` or an object whose ``@type`` the version's context doesn't
    define, such as a schema.org ``PropertyValue``: its keys are that type's, which no CodeMeta list holds.
    Values under another context aren't type-checked.
    """
    vocab = vocabulary(version)
    if vocab is None:
        return ()
    items = _context_items(data.get("@context"))
    inline = frozenset(key for item in items if isinstance(item, dict) for key in item)
    schema = schema_vocab(data)
    remote = (_vocab(data) is not None and not schema) or any(
        isinstance(item, str) and codemeta_version(item) is None for item in items
    )
    found: dict[str, tuple[str, str, str]] = {}
    for path, stray in _walk(data, "", version, vocab, inline, foreign=remote, schema=schema):
        # one finding per path, list indexes dropped, so an error in a later item replaces an earlier warning
        if path not in found or (stray[0] == "wrong-type" and found[path][1] == "text-not-object"):
            found[path] = (path, *stray)
    return tuple(found.values())


def _walk(
    node: object, path: str, version: str, vocab: Vocabulary, inline: frozenset[str], *, foreign: bool, schema: bool
) -> Iterator[tuple[str, tuple[str, str]]]:
    """(key path, (rule id, message)) for each stray key or off-range value in ``node``, its keys under ``path``.

    ``schema`` says the file's ``@vocab`` is schema.org, so an unknown key resolves there.
    """
    if isinstance(node, list):
        for el in node:
            yield from _walk(el, path, version, vocab, inline, foreign=foreign, schema=schema)
        return
    if not isinstance(node, dict):
        return
    if path and (named := _types(node)) and not named <= vocab.types:
        return
    foreign = foreign or (bool(path) and "@context" in node)
    for key, value in node.items():
        if key in {"@context", "@type", "@id", "type", "id"}:  # the CodeMeta contexts alias @type and @id
            continue
        if key.startswith("@"):
            yield from _walk(value, path, version, vocab, inline, foreign=foreign, schema=schema)
        elif (term := key.removeprefix("codemeta:")) in vocab.terms:
            yield from _term(key, term, value, path, version, vocab, inline, foreign=foreign, schema=schema)
        elif stray := _stray(key, version, vocab.terms, foreign=foreign or key in inline, schema=schema):
            yield f"{path}{key}", stray


def _term(
    key: str,
    term: str,
    value: object,
    path: str,
    version: str,
    vocab: Vocabulary,
    inline: frozenset[str],
    *,
    foreign: bool,
    schema: bool,
) -> Iterator[tuple[str, tuple[str, str]]]:
    """The finding for the value of ``key``, the CodeMeta ``term``, off its range, then those inside the value."""
    if not (foreign or key in inline) and (off := _off_range(value, vocab.ranges.get(term), vocab, version)):
        yield f"{path}{key}", off
    if isinstance(value, dict | list):
        yield from _walk(value, f"{path}{key}.", version, vocab, inline, foreign=foreign, schema=schema)


def _types(node: dict[str, Any]) -> set[str]:
    types = node.get("@type", node.get("type"))
    return {t for t in (types if isinstance(types, list) else [types]) if isinstance(t, str)}


def _off_range(value: object, kinds: tuple[str, ...] | None, vocab: Vocabulary, version: str) -> tuple[str, str] | None:
    """``wrong-type`` or ``text-not-object`` with its message, for an item of ``value`` its range ``kinds`` rules out.

    An error wins over a warning, since one key gets one finding. A term with no range passes.

    Ranges are guidelines (schema.org's data model), so this is lenient. An object passes with no ``@type``,
    as a Role (which may stand in for any value), or with a type that is in the range or below one there.
    A prefixed or IRI type passes, since it comes from another vocabulary, and so does a type the export
    names no parents for, such as schema.org's ``Corporation``: it may sit below a class in the range.
    The items of an ``@list`` or ``@set`` are checked as the value's own. Any object passes where the range
    has only datatypes, such as ``funding`` (Text) in CodeMeta 3.x. Text passes wherever the range
    has a datatype; where it has only classes, it is ``text-not-object``, a warning. A number or boolean
    fails only where the range has no Number, Boolean or Text.
    """
    if not kinds:
        return None
    text = None
    for item in (value,) if isinstance(value, str) else _items(value):
        if isinstance(item, str):
            if _TEXT_TYPES.isdisjoint(kinds):
                text = text or ("text-not-object", f"text, {_expects(kinds, version)}")
            continue
        if isinstance(item, bool | int | float):
            allowed = {"Boolean", "Text"} if isinstance(item, bool) else {"Number", "Integer", "Float", "Text"}
            if not allowed.intersection(kinds):
                kind = "a boolean" if isinstance(item, bool) else "a number"
                return "wrong-type", f"{kind}, {_expects(kinds, version)}"
            continue
        if not isinstance(item, dict) or _TEXT_TYPES.issuperset(kinds):
            continue  # CodeMeta's tables say Text where schema.org often allows an entity too
        named = {t.removeprefix("schema:") for t in _types(item)}
        local = {t for t in named if ":" not in t}
        if not named or "Role" in named or local != named or not local <= vocab.ancestors.keys():
            continue
        if not any(vocab.ancestors[t].intersection(kinds) for t in local):
            return "wrong-type", f"{' and '.join(sorted(local))}, {_expects(kinds, version)}"
    return text


def _items(value: object) -> Iterator[object]:
    """The items of a value, a list, or a JSON-LD ``@list`` or ``@set`` object, at any depth.

    A JSON-LD ``@value`` object is its value, so ``{"@value": "Ada"}`` is text.
    """
    if isinstance(value, list):
        for item in value:
            yield from _items(item)
    elif isinstance(value, dict) and ("@list" in value or "@set" in value):
        yield from _items(value.get("@list", value.get("@set")))
    elif isinstance(value, dict) and "@value" in value:
        yield value["@value"]
    else:
        yield value


def _expects(kinds: tuple[str, ...], version: str) -> str:
    """``CodeMeta 3.0 expects A, B or C``."""
    *rest, last = kinds
    return f"CodeMeta {version} expects {', '.join(rest)} or {last}" if rest else f"CodeMeta {version} expects {last}"


@functools.cache  # a key repeated in each of many list items is looked up once
def _stray(key: str, version: str, terms: frozenset[str], *, foreign: bool, schema: bool) -> tuple[str, str] | None:
    """(rule id, message) for a stray key, or None for an accepted key."""
    prefix, colon, rest = key.partition(":")
    # NOTE: citesync has no schema.org term list, so any schema: key passes
    if colon and prefix == "schema":
        return None
    if colon and prefix == "codemeta":
        if rest in terms:
            return None
        colon, key = "", rest
    message = f"not a CodeMeta {version} term"
    if colon or foreign:
        return "foreign-term", f"{message}; from another context"
    other = next((v for v in ("3.1", "4.0") if key in (context_terms(v) or ())), None)
    hint = f"; CodeMeta {other} has it" if other else did_you_mean(key, terms)
    if schema:  # a schema.org term or a typo: keep the hint for the typo
        return "foreign-term", f"{message}; resolves under @vocab (schema.org){hint}"
    return "unknown-term", message + hint


def dangling_roles(data: dict[str, Any]) -> tuple[tuple[str, str], ...]:
    """Each CodeMeta Role in ``author`` or ``contributor`` whose ``schema:author`` ORCID no listed Person has.

    A Role names its person by ORCID (credit-matrix writes CRediT roles this way); a Role
    with no ORCID there is skipped. The Role itself is never read.
    """
    entries = _people_entries(data)
    roles = [(key, entry) for key, entry in entries if _ld(entry, "type") == "Role"]
    if not roles:
        return ()
    people = {codemeta_orcid(_ld(e, "id")) for _, e in entries if _ld(e, "type") != "Role"}
    found = []
    for key, entry in roles:
        target = entry.get("schema:author")
        orcid = codemeta_orcid(_ld(target, "id") if isinstance(target, dict) else target)
        if orcid and orcid not in people:
            found.append((key, orcid))
    return tuple(found)


def role_entries(data: dict[str, Any]) -> list[dict[str, Any]]:
    """The CodeMeta Role entries in ``author`` and ``contributor``."""
    return [entry for _, entry in _people_entries(data) if _ld(entry, "type") == "Role"]


def _people_entries(data: dict[str, Any]) -> list[tuple[str, dict[str, Any]]]:
    """(key, entry) for each object in ``author`` and ``contributor``."""
    return [
        (key, entry)
        for key in ("author", "contributor")
        for entry in (data[key] if isinstance(data.get(key), list) else [data.get(key)])
        if isinstance(entry, dict)
    ]


def _ld(node: dict[str, Any], key: str) -> object:
    """``node``'s ``@type`` or ``@id``, or the ``type`` or ``id`` that CodeMeta 3's context makes an alias of it."""
    return node.get(f"@{key}", node.get(key))


def codemeta_orcid(value: object) -> str | None:
    """The ORCID in a CodeMeta node identifier, or None for other URLs, fragments and blank nodes."""
    bare = codecs.orcid_decode(value)
    return bare if bare and re.fullmatch(r"[0-9]{4}-[0-9]{4}-[0-9]{4}-[0-9]{3}[0-9X]", bare) else None


def slots(fmt: str, mapping: Mapping) -> frozenset[str]:
    """The terms and person sub-terms ``fmt`` has a place for."""
    return frozenset(term for term in TERMS + PERSON_TERMS if mapping[fmt, term] is not None)


def load(path: Path, rel: str, *, mapping: Mapping | None = None) -> dict[str, Any]:
    """Parse metadata at ``path`` as TOML, JSON, YAML, XML or distribution headers, named ``rel`` in errors.

    Raises:
        UnreadableError: when it can't be read or parsed, or its top level isn't a mapping.
    """
    text = read_text(path, rel, size_limited=path.name in IMPORTS)
    return _parse_text(text, path, rel, mapping=mapping)


def _parse_text(text: str, path: Path, rel: str, *, mapping: Mapping | None = None) -> dict[str, Any]:
    _refuse_bom(text, path, rel)
    if path.name == "pom.xml":
        from citesync.maven import parse  # noqa: PLC0415 - import-only adapter

        return parse(text, rel, load_mapping() if mapping is None else mapping)
    if path.name in IMPORTS and path.suffix != ".json":
        if IMPORTS[path.name] == "pkg-info":
            from citesync.core_metadata import parse as parse_import  # noqa: PLC0415 - import-only adapter
        else:
            from citesync.research_metadata import parse as parse_import  # noqa: PLC0415 - import-only adapter

        return parse_import(text, rel)
    return parse_data(text, path, rel)


def read_text(path: Path, rel: str, *, size_limited: bool = False) -> str:
    """The UTF-8 text at ``path``, named ``rel`` in errors.

    Raises:
        UnreadableError: when it can't be read, isn't a regular file, isn't UTF-8 or exceeds the size limit.
    """
    try:
        fd = os.open(path, os.O_RDONLY | getattr(os, "O_NONBLOCK", 0))  # a plain open of a FIFO blocks
        with open(fd, encoding="utf-8") as file:  # noqa: PTH123 - Path.open can't take the descriptor
            info = os.fstat(fd)
            if not stat.S_ISREG(info.st_mode):
                raise UnreadableError(rel, "not a regular file")
            if size_limited and info.st_size > 1_000_000:
                raise UnreadableError(rel, "use a metadata file smaller than 1 MB")
            return file.read()
    except OSError as err:
        # Windows refuses to open a directory with "Permission denied"
        reason = os.strerror(errno.EISDIR) if os.path.isdir(path) else err.strerror  # noqa: PTH112 - never raises
        raise UnreadableError(rel, f"cannot read: {reason}") from err
    except UnicodeDecodeError as err:
        raise UnreadableError(rel, f"not UTF-8 at byte {err.start}") from err
    except ValueError as err:  # a NUL byte in the path
        raise UnreadableError(rel, f"cannot read: {err}") from err


def _refuse_bom(text: str, path: Path, rel: str) -> None:
    if text.startswith("\ufeff") and path.suffix in {".json", ".toml"}:  # YAML skips one; JSON and TOML refuse it
        raise UnreadableError(rel, "starts with a byte order mark: save it as UTF-8 without one")


def _refuse_surrogates(data: object) -> None:
    """Raise UnicodeEncodeError for a lone surrogate, which JSON and YAML escapes can decode to.

    Each shared YAML alias is visited once, so an alias bomb stays cheap.
    """
    stack, seen = [data], set()
    while stack:
        value = stack.pop()
        if isinstance(value, str):
            value.encode()
        elif isinstance(value, dict | list | tuple) and id(value) not in seen:  # tuple: a YAML complex key
            seen.add(id(value))
            stack.extend([*value.keys(), *value.values()] if isinstance(value, dict) else value)


def _refuse_constant(name: str) -> NoReturn:
    """Python's json module accepts NaN, Infinity and -Infinity, which JSON doesn't allow."""
    msg = f"{name} is not valid JSON"
    raise ValueError(msg)


def parse_data(text: str, path: Path, rel: str) -> dict[str, Any]:  # noqa: C901 - one branch per parsing failure
    """Parse TOML, JSON or YAML text using the format indicated by the filename."""
    _refuse_bom(text, path, rel)
    try:
        if path.suffix == ".toml":
            data = tomllib.loads(text)
        elif path.suffix == ".json":
            data = json.loads(text, parse_constant=_refuse_constant)
        else:
            yaml = YAML(typ="base")  # preserve version 1.10 as written
            yaml.Constructor = _MetadataYAMLConstructor
            data = yaml.load(text)
        # ASCII JSON without a Unicode escape cannot decode to a lone surrogate.
        if path.suffix != ".toml" and (path.suffix != ".json" or not text.isascii() or "\\u" in text):
            _refuse_surrogates(data)
    except json.JSONDecodeError as err:
        raise UnreadableError(rel, err.msg, err.lineno, err.colno) from err
    except RecursionError as err:
        raise UnreadableError(rel, "metadata is nested too deeply") from err
    except tomllib.TOMLDecodeError as err:  # its position is only in the message before Python 3.14
        match = _TOML_AT.search(str(err))
        line, column = (int(match[1]), int(match[2])) if match and match[1] else (None, None)
        raise UnreadableError(rel, _TOML_AT.sub("", str(err)), line, column) from err
    except MarkedYAMLError as err:
        mark = err.problem_mark
        raise UnreadableError(rel, err.problem or str(err), mark and mark.line + 1, mark and mark.column + 1) from err
    except UnicodeEncodeError as err:
        raise UnreadableError(rel, "contains an invalid Unicode escape") from err
    except (ValueError, YAMLError) as err:
        raise UnreadableError(rel, str(err)) from err
    if not isinstance(data, dict):
        raise UnreadableError(rel, "the top level is not a mapping")
    return data


def codemeta_version(context: object) -> str | None:
    """The CodeMeta version named in the active ``@context``, or None."""
    for item in _context_items(context):
        if item == _CODEMETA_2_DOI:
            return "2.0"
        if isinstance(item, str) and (match := _CODEMETA_CONTEXT.match(item)):
            return match[1]
    return None


def detect_version(fmt: str, data: dict[str, Any], rel: str, *, schema_fallback: bool = False) -> str | None:
    """The CodeMeta or CFF version of ``data``, or None for other formats.

    With ``schema_fallback``, CodeMeta with no CodeMeta context but a schema.org ``@vocab`` reads as 4.0.

    Raises:
        UnreadableError: when it names no version citesync reads.
    """
    if fmt == "codemeta":
        version = codemeta_version(data.get("@context"))
        if "@context" not in data:
            raise UnreadableError(rel, "has no @context, so it isn't CodeMeta")
        if version is None and schema_fallback and schema_vocab(data):
            return "4.0"
        if version not in CODEMETA_VERSIONS:
            msg = f"@context {data.get('@context')!r} is not CodeMeta {', '.join(CODEMETA_VERSIONS)}"
            raise UnreadableError(rel, msg)
        return version
    if fmt == "cff-1.2.0":
        version = str(data.get("cff-version"))
        if version not in CFF_VERSIONS:
            raise UnreadableError(rel, f"cff-version {data.get('cff-version')!r}, citesync reads 1.2.0")
        return version
    return None


def _is_release(fmt: str, data: dict[str, Any]) -> bool:
    if fmt == "pep621":
        return "build-system" in data
    if fmt == "npm":
        return data.get("private") is not True
    return True


def _adapt(fmt: str, data: dict[str, Any], root: Path | None, rel: str, mapping: Mapping) -> dict[str, Any]:
    if fmt == "cargo":
        return _adapt_cargo(data, root, rel)
    if fmt == "pep621" and isinstance(project := data.get("project"), dict):
        dynamic = set(project.get("dynamic", []))  # a dynamic field is skipped, the rest still checked
        return {**data, "project": {k: v for k, v in project.items() if k not in dynamic}}
    if fmt == "npm":
        return _adapt_npm(data)
    if fmt in DATASET_FILES.values():
        lists = _list_keys(fmt, mapping)
        return _adapt_ro_crate(data, lists, rel) if fmt == "ro-crate" else _as_lists(data, lists)
    if fmt == "codemeta":
        data = dict(data)
        for key in PEOPLE:
            if isinstance(people := data.get(key), dict):  # JSON-LD allows one node for a list of one
                data[key] = [people]
    return data


def _list_keys(fmt: str, mapping: Mapping) -> frozenset[str]:
    """The keys ``fmt``'s rows read as lists (``author[]``), at the top of the root entity's paths."""
    paths = (path for (f, _), path in mapping.items() if f == fmt and path)
    steps = (
        re.split(r"\.(?![^\[\]]*\])", alt.removeprefix("@graph[@id=./].")) for p in paths for alt in p.split(" | ")
    )
    return frozenset(s[0].removesuffix("[]") for s in steps if s[0].endswith("[]"))


def _as_lists(node: dict[str, Any], keys: Iterable[str]) -> dict[str, Any]:
    """``node`` with each of ``keys`` that holds one value as a list of it: JSON-LD writes a list of one bare."""
    return {k: [v] if k in keys and not isinstance(v, list) else v for k, v in node.items()}


def _adapt_ro_crate(data: dict[str, Any], lists: frozenset[str], rel: str) -> dict[str, Any]:
    """The crate with its root entity (``@id`` ``./``) alone in ``@graph``, each reference in it replaced by its entity.

    A reference is an object whose only key is ``@id``; it is replaced one level deep, and one with no entity
    stays as it is. So ``author[].givenName`` reads the Person entity an author refers to.

    Raises:
        UnreadableError: when no entity has the ``@id`` ``./``, as in a detached crate.
    """
    graph = [e for e in data.get("@graph") or () if isinstance(e, dict)]
    entities = {e["@id"]: e for e in graph if isinstance(e.get("@id"), str)}
    root = entities.get("./")
    if root is None:
        raise UnreadableError(rel, "no root data entity (an @graph entry with @id ./), so citesync can't read it")

    def entity(value: object) -> object:
        if isinstance(value, list):
            return [entity(v) for v in value]
        if isinstance(value, dict) and value.keys() == {"@id"} and isinstance(value["@id"], str):
            return entities.get(value["@id"], value)
        return value

    return {"@graph": [_as_lists({k: entity(v) for k, v in root.items()}, lists)]}


def locate(fmt: str, term: str, data: Any, path: str) -> tuple[Any, str] | None:  # noqa: ANN401
    """(container, key) of the value ``term`` reads at ``path``: the first alternative that has one.

    A blank value (null, ``""``, ``[]``) counts as none, so CFF's ``doi: ""`` gives way to ``identifiers``.
    Shared by the reader and the writer, so both pick the same value. A Cargo virtual workspace
    holds its fields in ``[workspace.package]``; a PEP 621 url label matches as packaging normalises
    it, the exact label first; Zenodo's isSupplementTo also lists papers by DOI and SWHIDs, which are skipped.
    Zenodo detects a related identifier's scheme itself, so a SWHID entry with no ``scheme`` counts too.
    """
    if fmt == "cargo" and "package" not in data:
        data = {"package": data.get("workspace", {}).get("package", {})}
    for alternative in path.split(" | "):
        parent, _, key = alternative.rpartition(".")
        key = key.removesuffix("[]")
        for node in resolve(data, parent) if parent else [data]:
            if not isinstance(node, dict):
                continue
            label = key if key in node else next((k for k in node if url_label(k) == key), None)
            if label is None or node[label] in (None, "", []):
                continue
            if term == "codeRepository" and (codecs.doi_decode(node[label]) or codecs.swhid_decode(node[label])):
                continue
            return node, label
    if fmt == "zenodo" and term == "swhid":
        for node in resolve(data, "related_identifiers[]"):
            if isinstance(node, dict) and not node.get("scheme") and codecs.swhid_decode(node.get("identifier")):
                return node, "identifier"
    return None


def url_label(label: str) -> str | None:
    """A PEP 621 url label normalised as packaging does (``Source Code`` and ``source-code`` are ``Source``)."""
    return _URL_LABELS.get("".join(c for c in label.lower() if c.isalnum()))


def cff_person(author: dict[str, Any]) -> dict[str, Any]:
    """Fold ``name-particle`` and ``name-suffix`` into the family name, and read an entity's ``name`` as one.

    So CFF's (Simon, van, Lierde) reads as Zenodo's ``"van Lierde, Simon"`` does.
    """
    family = author.get("family-names") or (author.get("name") if "given-names" not in author else None)
    parts = [author.get("name-particle"), family, author.get("name-suffix")]
    family = " ".join(p for p in parts if isinstance(p, str) and p.strip()) or None
    return {**author, "family-names": family} if family else author


def codemeta_person(author: object) -> object:
    """Read a codemeta author with only a ``name``, such as an Organization, as a family name, as CFF's entity is."""
    if (
        isinstance(author, dict)
        and isinstance(author.get("name"), str)
        and not {"givenName", "familyName"} & author.keys()
    ):
        return {**author, "familyName": author["name"]}
    return author


def _adapt_npm(data: dict[str, Any]) -> dict[str, Any]:
    """Read npm's repository object or shorthand as a URL."""
    data = dict(data)
    if isinstance(data.get("repository"), dict):
        data["repository"] = data["repository"].get("url")
    if isinstance(data.get("repository"), str) and _NPM_BARE_REPO.match(data["repository"]):
        data["repository"] = f"github:{data['repository']}"  # npm reads a bare owner/repo as GitHub
    return data


def _adapt_cargo(data: dict[str, Any], root: Path | None, rel: str) -> dict[str, Any]:
    """Present a crate or a virtual workspace as ``package``, with ``.workspace = true`` keys resolved."""
    workspace = data if "workspace" in data else None
    if workspace is None and root is not None:
        workspace = _find_workspace(root, rel)
    inherited = workspace.get("workspace", {}).get("package", {}) if workspace else {}
    package = data.get("package")
    if package is None:
        return {**data, "package": dict(inherited)}  # a virtual workspace reads as its [workspace.package]
    resolved = {}
    for key, value in package.items():
        if not (isinstance(value, dict) and value.get("workspace") is True):
            resolved[key] = value
        elif key in inherited:
            resolved[key] = inherited[key]
    return {**data, "package": resolved}


def _find_workspace(root: Path, rel: str) -> dict[str, Any] | None:
    """The nearest Cargo.toml above ``rel`` with a ``[workspace]``, inside the repo root."""
    for parent in PurePosixPath(rel).parents[1:]:
        candidate = root / parent / "Cargo.toml"
        if candidate.is_file() and inside(root, str(parent / "Cargo.toml")):
            data = load(candidate, str(parent / "Cargo.toml"))
            if "workspace" in data:
                return data
    return None


def _read_term(  # noqa: C901
    fmt: str,
    term: str,
    data: dict[str, Any],
    path: str,
    mapping: Mapping,
    *,
    unreadable_people: list[tuple[str, int]] | None = None,
) -> Any:  # noqa: ANN401
    if term in PEOPLE:
        # the first alternative with anyone in it, so each person's sub-terms come from that one too
        alternative, found = next(
            ((i, found) for i, alt in enumerate(path.split(" | ")) if (found := resolve(data, alt))), (0, [])
        )
        if fmt in ONE_AUTHOR and any(isinstance(el, list) for el in found):  # else it reads as no one, unchecked
            msg = f"{term} holds a list, but this file takes one {term}"
            raise TypeError(msg)
        people = []
        for i, element in enumerate(found, 1):
            if _is_codemeta_role(fmt, element):
                continue
            if parsed := person(fmt, element, path, mapping, term, alternative):
                people.append(parsed)
            elif unreadable_people is not None and fmt in CITATION_FILES.values():
                unreadable_people.append((term, i))
        return tuple(people) or None
    if (
        " + " in path and term in _DECODE
    ):  # parts read together: the first value its decoder takes, a DOI by its spelling
        return next((value for raw in resolve(data, path) if (value := _DECODE[term](raw)) is not None), None)
    slot = locate(fmt, term, data, path)
    raw = slot[0][slot[1]] if slot else None
    if fmt == "maven":
        raw = (
            [value for value in resolve(data, path) if _maven_licence_url(value)]
            if term == "license"
            else _maven_literal(raw)
        )
    if term == "keywords":
        items = (
            raw
            if isinstance(raw, list)
            else _KEYWORD_COMMAS.split(raw)
            if fmt in _JSONLD and isinstance(raw, str)
            else [raw]
        )
        words = tuple(codecs.clean(w) for w in items if isinstance(w, str) and w.strip())
        return words or None
    if term in {"name", "description"}:  # in NFC, as names are, so equal text never differs by its encoding
        return (codecs.clean(unicodedata.normalize("NFC", raw)) or None) if isinstance(raw, str) else None
    if fmt == "composer" and term == "datePublished" and isinstance(raw, str):
        raw = raw.strip().replace(" ", "T", 1)
    value = _DECODE[term](raw)
    if fmt == "composer" and term == "license" and isinstance(value, str):
        value = re.sub(r"\s+(and|or)\s+", lambda match: f" {match[1].upper()} ", value, flags=re.IGNORECASE)
    return value


def _is_codemeta_role(fmt: str, element: object) -> bool:
    return fmt == "codemeta" and isinstance(element, dict) and _ld(element, "type") == "Role"


def _maven_literal(value: object) -> object:
    """Omit values that need Maven's model interpolation."""
    return None if isinstance(value, str) and "${" in value else value


def _maven_licence_url(value: object) -> bool:
    from urllib.parse import urlsplit  # noqa: PLC0415 - only Maven licence fields need structural URL validation

    if not isinstance(value, str) or "${" in value or not re.fullmatch(r"(?:https?|s?ftp)://\S+", value, re.IGNORECASE):
        return False
    try:
        parts = urlsplit(value)
        hostname, _ = parts.hostname, parts.port  # accessing port rejects invalid values
        return bool(hostname)
    except ValueError:
        return False


_DECODE = {
    "version": codecs.version_decode,
    "license": codecs.license_decode,
    "identifier": codecs.doi_decode,
    "swhid": codecs.swhid_decode,
    "codeRepository": codecs.repo_decode,
    "datePublished": codecs.date_decode,
    "publisher": codecs.publisher_decode,
}


def person(  # noqa: C901 - one branch per format's person shape
    fmt: str, element: object, parent: str, mapping: Mapping, term: str, alternative: int = 0
) -> Person | None:
    """The person in ``element``, one entry of ``term``'s list at ``parent``; None when it has no name or ORCID.

    ``alternative`` is the alternative of ``parent`` that ``element`` came from. Check and
    write both read people here, so they match people the same way.
    """
    if fmt == "julia" and isinstance(element, dict):  # an empty name or given-names counts as absent
        element = {k: v for k, v in element.items() if not (isinstance(v, str) and not v.strip())}
    cff_shape = fmt in {"cff-1.2.0", "cff-preferred", "julia"}
    org = isinstance(element, dict) and (
        _ld(element, "type") == "Organization"
        if fmt in _JSONLD
        else cff_shape and "given-names" not in element and "name" in element
    )
    if fmt == "julia" and isinstance(element, str):  # Pkg writes "Name <email>"; a table is a CFF person or entity
        element = {"name": re.sub(r"\s*<[^<>]+>\s*$", "", element).strip()}
    if cff_shape and isinstance(element, dict):
        element = cff_person(element)
    elif fmt in _JSONLD:
        element = codemeta_person(element)
    elif fmt == "npm" and isinstance(element, str):  # "Name <email>"
        element = {"name": element}
    given_term, family_term, orcid_term = person_terms(term)

    def sub(term: str) -> object:
        path = mapping.get((fmt, term))
        if path is None:
            return None
        rel = relative(path, parent, alternative)
        values = [element] if rel == "" else resolve(element, rel)
        if (
            fmt in _JSONLD and rel == "@id" and isinstance(element, dict)
        ):  # sourceledger keeps CodeMeta 3's id beside a local @id
            values = [
                next((v for v in (element.get("@id"), element.get("id")) if codemeta_orcid(v)), _ld(element, "id"))
            ]
        return values[0] if values else None

    def text(value: object) -> str | None:
        if fmt == "maven":
            value = _maven_literal(value)
        return (codecs.clean(value) or None) if isinstance(value, str) else None

    orcid = (codemeta_orcid if fmt in _JSONLD else codecs.orcid_decode)(sub(orcid_term))
    given, family = None, None
    # Compare the paths of this element's alternative: Dublin Core splits dcterms:creator into
    # given and family names, but dc:creator holds the whole name in one string.
    given_path, family_path = mapping[fmt, given_term], mapping[fmt, family_term]
    if given_path and family_path:
        given_path, family_path = relative(given_path, parent, alternative), relative(family_path, parent, alternative)
    if given_path == family_path:
        raw = sub(given_term)
        if fmt == "zenodo":
            given, family = codecs.zenodo_name_decode(raw) or (None, None)
            name = codecs.display_name(given, family)
        else:
            name = text(raw) if fmt in {"composer", "maven"} else codecs.contact_name_decode(raw)
    else:
        given, family = text(sub(given_term)), text(sub(family_term))
        # CodeMeta's name beside one part is the whole name; the other part may be read from it
        full = text(sub(f"{term}.name")) if fmt in _JSONLD and (given is None) != (family is None) else None
        given, family = codecs.complete_name_parts(full or "", given, family)
        name = full or codecs.display_name(given, family)
    name = name or text(sub(f"{term}.name"))
    org = org or sub(f"{term}.resourceType") == "Organizational"
    if (
        fmt == "datacite"
        and sub(f"{term}.resourceType") == "Personal"
        and not (given or family)
        and (split := codecs.zenodo_name_decode(name))
        and split[0]
    ):
        # The mapping leaves splitting a "Family, Given" name to the consumer.
        given, family = split
        name = codecs.display_name(given, family)
    if name is None and orcid is None:
        return None
    return Person(name, given, family, orcid, organization=org)
