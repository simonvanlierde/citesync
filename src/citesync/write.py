"""Rewrite metadata disagreements and fill explicitly selected omissions.

Each file is edited in a form that keeps the rest of it as it was: CFF through
ruamel.yaml's round trip (comments, key order, quoting), TOML through tomlkit
(comments, layout), and JSON by splicing each changed value into the original
text (key order, indentation, inline arrays, trailing newline). Values are
spelled the way the target format spells them, through :mod:`citesync.codecs`.
"""

import copy
import datetime as dt
import io
import json
import os
import re
import shutil
import tempfile
import unicodedata
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path, PurePosixPath
from typing import Any

import tomlkit
from ruamel.yaml import YAML
from ruamel.yaml.comments import CommentedMap
from ruamel.yaml.scalarstring import ScalarString
from ruamel.yaml.util import load_yaml_guess_indent

from citesync import codecs, export
from citesync.check import (
    ZENODO_GAPS,
    Finding,
    cargo_keyword_key,
    dataset_codemeta_path,
    dataset_source,
    findings,
    has_slot,
    keyword_key,
    missing,
    near_misses,
    read_docs,
    software_docs,
)
from citesync.config import Config
from citesync.errors import CannotWrite, CheckError
from citesync.formats import (
    CITATION_FILES,
    DATASET_FILES,
    IMPORTS,
    MANIFESTS,
    ONE_AUTHOR,
    ROLES_LEFT_OUT,
    Doc,
    Person,
    cff_person,
    codemeta_orcid,
    codemeta_person,
    codemeta_type_key,
    codemeta_version,
    format_of,
    inside,
    locate,
    person,
    same_name,
    zenodo_gaps,
)
from citesync.jsonsplice import splice
from citesync.mapping import DATASETS, PEOPLE, TERMS, Mapping, load_mapping, parse_path, person_terms, relative

# The @context of a codemeta.json write creates when codemeta-version is unset: the version
# the project template renders and Software Heritage reads.
NEW_CODEMETA_VERSION = "3.0"
_ROLES_REASON = f"the format has no field for {ROLES_LEFT_OUT}"


def write(  # noqa: C901, PLR0912, PLR0915 - preserve each format and create requested citation targets
    root: Path, config: Config, mapping: Mapping | None = None, *, dry_run: bool = False
) -> tuple[dict[str, str], dict[tuple[str, str], str], list[Finding], list[Finding]]:
    """Write every finding write may fix; return what it wrote and skipped, what it couldn't read, and what it fixed.

    It fixes the findings check reports, less those config ``ignore`` lists: in a derived
    citation file every term, in a manifest only the terms in ``write-manifests``, and only
    where the source holds the term and is what the file was compared with. A field the file
    leaves out stays out unless selected in ``fill-missing``. Each stale file under ``exports`` is made again whole.
    An unreadable file is never written. A value the file's format can't
    spell without losing something is left as it was, its (path, term) mapped to the reason.
    Every new text is made before any file is replaced, so an error leaves the files as they were.
    With ``dry_run``, nothing is replaced.

    Returns:
        The new text of each path it changed, the reason for each (path, term) it left as it was, the
        ``unreadable`` findings, and the error findings it fixed.

    Raises:
        CheckError: as :func:`citesync.check.check` does, and when a file to write resolves outside ``root``.
    """
    mapping = mapping or load_mapping()
    docs, unreadable = read_docs(root, config, mapping)
    ds_path = dataset_codemeta_path(root, config)
    ds_source = dataset_source(docs[0], config) if ds_path else docs[0]
    software = software_docs(docs, ds_path)
    exported = export.stale(root, software, config)
    # zenodo-license-list sits on a term write may rewrite, but no rewrite turns the list into one licence
    errors = [
        f
        for f in findings(docs, [*unreadable, *exported], config, dataset_path=ds_path, dataset_doc=ds_source)[0]
        if f.severity == "error" and f.rule != "zenodo-license-list"
    ]
    fix = {(f.file, f.term) for f in errors}
    source, texts, skipped, done = docs[0], {}, {}, set()
    key = keyword_key(config)
    fill_targets = dict(config.fill_missing)
    fills = []
    for doc in docs:  # the source too, for its @context
        if PurePosixPath(doc.path).name in IMPORTS | DATASET_FILES:
            continue
        ref = ds_source if doc.path == ds_path else source
        terms = [
            t
            for t in TERMS
            if (doc.path, t) in fix
            and has_slot(ref, t)  # else the others were compared with each other (docs/check.md): left alone
            and t in ref.record
            and t in doc.record
            and (doc.is_citation or t in config.write_manifests)
        ]
        fill = [
            term
            for term in fill_targets.get(doc.path, ())
            if doc is not source and doc.readable and ref.record.get(term) and not doc.record.get(term)
        ]
        for term in fill_targets.get(doc.path, ()):
            if doc is source and not doc.record.get(term):
                skipped[doc.path, term] = "is the source and holds no value"
            elif doc.readable and not ref.record.get(term) and not doc.record.get(term):
                skipped[doc.path, term] = "the source holds no value"
        if fill:
            terms = [term for term in terms if term not in fill]
        context = config.codemeta_version if (doc.path, "@context") in fix else None
        resource_type = "https://schema.org/Dataset" if (doc.path, "@type") in fix else None
        if not terms and not fill and not context and not resource_type:
            continue
        old = (root / doc.path).read_bytes().decode("utf-8")  # bytes, so CRLF line ends stay
        bom = "\ufeff" if old.startswith("\ufeff") else ""  # ruamel.yaml drops one, so put it back
        # edited with LF line ends, which the YAML and JSON writers add
        lf = old.removeprefix(bom).replace("\r\n", "\n")
        new, reasons = _rewrite(doc, ref, terms, lf, mapping, context, root, config, resource_type, fill=fill)
        skipped |= {(doc.path, term): reason for term, reason in reasons.items()}
        if new != lf:
            crlf = old.count("\r\n") * 2 > old.count("\n")  # a file with both gets the more common one
            texts[doc.path] = bom + (new.replace("\n", "\r\n") if crlf else new)
            changed = [*terms, *fill, *(["@context"] if context else []), *(["@type"] if resource_type else [])]
            if ref.roles and doc.format != "codemeta" and {"author", "contributor"} & {*changed} - reasons.keys():
                skipped[doc.path, "roles"] = _ROLES_REASON
            done |= {(doc.path, t) for t in changed if t not in reasons}
            fills.extend(
                Finding(doc.path, t, "required-field-missing", "selected field was missing")
                for t in fill
                if t not in reasons and (doc.path, t) not in fix
            )
    version = config.codemeta_version or NEW_CODEMETA_VERSION
    for rel in missing(root, config) if source.readable else ():
        fmt = "codemeta" if rel == ds_path else format_of(rel)
        if fmt not in {"codemeta", "zenodo"} or (rel, None) not in fix:
            continue
        if fmt == "codemeta":
            ref = ds_source if rel == ds_path else source
            rtype = "https://schema.org/Dataset" if rel == ds_path else "SoftwareSourceCode"
            texts[rel], reasons = _new_codemeta(rel, ref, version, mapping, key, resource_type=rtype)
        else:
            texts[rel], reasons = _new_zenodo(rel, source, mapping, key, config.zenodo_contributor_type)
        skipped |= {(rel, term): reason for term, reason in reasons.items()}
        done.add((rel, None))
    # an export is made whole from the docs as read, the source first, as check compares
    rec = export.record(software)
    exports = {
        path: export.text(path, rec)
        for path in config.exports
        if (path, None) in fix and rec.get("name") and export.writable(root, path) and not export.refusal(path, rec)
    }
    texts |= exports
    if rec["_roles"]:
        skipped |= dict.fromkeys(((path, "roles") for path in exports), _ROLES_REASON)
    done |= {(path, None) for path in exports}
    _check_fill_destinations(root, source.path, texts, texts.keys() & fill_targets.keys())
    if not dry_run:
        for rel in texts:  # read_doc refuses an existing file outside; this catches a dangling link to one
            if not inside(root, rel):
                msg = f"{rel}: resolves outside the repo root, so write won't write it"
                raise CheckError(msg)
        _replace(root, texts)
    fixed = [*(f for f in errors if (f.file, f.term) in done), *fills]
    return dict(sorted(texts.items())), skipped, [f for f in unreadable if f.rule == "unreadable"], fixed


def _check_fill_destinations(root: Path, source: str, texts: dict[str, str], selected: set[str]) -> None:
    """Refuse aliases that would overwrite the source or another planned edit."""
    if not selected:
        return
    destinations = {(root / source).resolve(): source}
    for rel in texts:
        other = destinations.setdefault((root / rel).resolve(), rel)
        if other != rel and (rel in selected or other in selected):
            msg = f"{rel!r} and {other!r} resolve to the same file, so write won't write them"
            raise CheckError(msg)


def init(
    root: Path, config: Config, mapping: Mapping | None = None, *, dry_run: bool = False
) -> tuple[str, dict[str, str], list[tuple[str, str, str]], list[str]]:
    """Write a new CITATION.cff from the files the repo has.

    Each term comes from the first file that holds it: the configured source, then codemeta.json,
    .zenodo.json and the manifests in that order, so a citation file's ORCIDs and name parts win.
    Keywords come from every file, so each manifest's are in it. A licence list is left out when
    there is no .zenodo.json, as Zenodo would refuse it, unless config ignores ``zenodo-license-list``.
    With ``dry_run``, nothing is written.

    Returns:
        Its text, the reason for each term left out, each one-string author name split on its
        last space with the given and family names it became, and a note on each manifest it skipped.

    Raises:
        CheckError: when CITATION.cff exists, a file can't be read, or no file gives a title or authors.
    """
    if (root / "CITATION.cff").exists() or (root / "CITATION.cff").is_symlink():
        msg = "CITATION.cff already exists; `citesync write` makes it agree with another file"
        raise CheckError(msg)
    mapping = mapping or load_mapping()
    source, left_out = _merged(root, config, mapping)
    text, skipped = _new_cff(root, source, config, mapping)
    if not dry_run:
        _replace(root, {"CITATION.cff": text})
    splits = []
    for p in source.record["author"]:  # _merged makes sure there is one
        given, family = _split_name(p.name)
        # one word is listed too: it may be an unspaced CJK name ("华罗庚") the string can't split
        if p.family is None and not p.organization and family:
            splits.append((str(p.name), given, family))
    return text, skipped, splits, left_out


def citation_file(
    fmt: str, root: Path, config: Config, source: Doc, mapping: Mapping, *, resource_type: str = "software"
) -> tuple[str, dict[str, str]]:
    """A new CITATION.cff (``cff``), codemeta.json or .zenodo.json holding ``source``'s terms, and what it left out.

    The caller supplies a title and, for ``cff``, authors. CFF and CodeMeta also support datasets.

    Raises:
        CheckError: when the source gives no title or the format cannot represent the resource type.
    """
    if not source.record.get("name"):
        msg = f"no file gives a title, which the {fmt} file needs"
        raise CheckError(msg)
    if resource_type != "software" and (resource_type != "dataset" or fmt not in {"cff", "codemeta"}):
        msg = f"{fmt} does not support resource type {resource_type!r}"
        raise CheckError(msg)
    if fmt == "cff":
        return _new_cff(root, source, config, mapping, resource_type=resource_type)
    key = keyword_key(config)
    if fmt == "codemeta":
        return _new_codemeta(
            "codemeta.json",
            source,
            config.codemeta_version or NEW_CODEMETA_VERSION,
            mapping,
            key,
            resource_type="https://schema.org/Dataset" if resource_type == "dataset" else "SoftwareSourceCode",
        )
    return _new_zenodo(".zenodo.json", source, mapping, key, config.zenodo_contributor_type)


def _new_cff(
    root: Path, source: Doc, config: Config, mapping: Mapping, *, resource_type: str = "software"
) -> tuple[str, dict[str, str]]:
    """A CITATION.cff holding ``source``'s terms, and the reason for each term left out."""
    record = source.record
    cff = Doc("CITATION.cff", "cff-1.2.0", {}, frozenset(), "1.2.0", release=True)
    data = CommentedMap(
        [
            ("cff-version", "1.2.0"),
            ("message", f"If you use this {resource_type}, please cite it as below."),
            ("type", resource_type),
        ]
    )
    license_path = mapping[cff.format, "license"] or "license"
    blank = {  # the CFF key, and a blank whose shape picks the form, as in _new_codemeta
        "name": ("title", ""),
        "description": ("abstract", ""),
        "version": ("version", ""),
        "datePublished": ("date-released", dt.date.min),  # a date, so YAML writes it unquoted
        "author": ("authors", []),
        "identifier": ("doi", ""),
        "codeRepository": ("repository-code", ""),
        "license": (_cff_license_field(license_path, record.get("license", "")), ""),
        "keywords": ("keywords", []),
    }
    values, skipped = _encode_terms(
        cff, source, {t: old for t, (_, old) in blank.items()}, mapping, keyword_key(config)
    )
    data.update((blank[term][0], value) for term, value in values.items())
    if swhid := record.get("swhid"):  # CFF holds it in identifiers, as a typed entry, with no qualifiers
        data["identifiers"] = [{"type": "swh", "value": codecs.swhid_key(swhid)}]
    if (
        not (root / ".zenodo.json").is_file()
        and "zenodo-license-list" not in config.ignore
        and ("license", "zenodo-license-list") in zenodo_gaps(data)
    ):
        del data["license"]
        skipped["license"] = ZENODO_GAPS["zenodo-license-list"]
    if source.roles:
        skipped["roles"] = _ROLES_REASON
    yaml = YAML()
    yaml.width = 1 << 16
    yaml.indent(mapping=2, sequence=4, offset=2)
    out = io.StringIO()
    yaml.dump(data, out)
    return out.getvalue(), skipped


def _merged(root: Path, config: Config, mapping: Mapping) -> tuple[Doc, list[str]]:
    """The first file :func:`init` reads, holding each term from the first file that has it, and the skip notes.

    A manifest check skips (``manifest-skipped``) gives nothing and gets a note, so CITATION.cff holds no value
    check won't compare.

    Raises:
        CheckError: when there is no file to read, one can't be read, or none gives a title or authors.
    """
    # a named source must be there; the default CITATION.cff may be missing, as init makes it
    if config.source != "CITATION.cff" and not (root / config.source).is_file():
        msg = f"{config.source}: the source file is missing from {root}"
        raise CheckError(msg)
    manifests = MANIFESTS if config.manifests is None else config.manifests  # as discover lists them
    first = next((p for p in (config.source, *CITATION_FILES, *manifests) if (root / p).is_file()), None)
    if first is None:
        msg = f"no codemeta.json, .zenodo.json or package manifest in {root} to make a CITATION.cff from"
        raise CheckError(msg)
    docs, read = read_docs(root, replace(config, source=first), mapping)
    ds_path = dataset_codemeta_path(root, config)
    copies = {
        d.path for d in docs[1:] if d.format in DATASETS or d.path == ds_path
    }  # made from codemeta/source, so they give nothing
    docs, read = [d for d in docs if d.path not in copies], [f for f in read if f.file not in copies]
    if bad := next((f for f in read if f.rule == "unreadable"), None):
        msg = f"{bad.where}: {bad.message}"
        raise CheckError(msg)
    record = union(docs, config)
    for term, cff_key in (("name", "title"), ("author", "authors")):
        if term not in record:
            msg = f"no {cff_key} in {', '.join(d.path for d in docs)}, and CITATION.cff needs one"
            raise CheckError(msg)
    left_out = [
        f"{f.file}: skipped, {f.message}; list it under manifests to read it"
        for f in read
        if f.rule == "manifest-skipped"
    ]
    return replace(docs[0], record=record), left_out


def union(docs: list[Doc], config: Config) -> dict[str, Any]:
    """Each term from the first doc that holds it, as :func:`citesync.export.record` gives, and every doc's keywords.

    check wants each manifest's keywords in a citation file, so all files give them.
    """
    record = export.record(docs)
    words: dict[str, str] = {}
    for doc in docs:
        for word in doc.record.get("keywords", ()):
            words.setdefault(keyword_key(config)(word), word)
    if words:
        record["keywords"] = tuple(words.values())
    return record


def advice(finding: Finding, config: Config, skipped: dict[tuple[str, str], str]) -> str:
    """What to do about a finding write left: why write skipped it, or that a manifest field can be opted in."""
    if finding.rule == "export-stale" and finding.message.startswith("can't be made"):
        return "set the missing field in the source"
    if (reason := skipped.get((str(finding.file), str(finding.term)))) is not None:
        return f"edit it by hand: {reason}"
    if finding.file and PurePosixPath(finding.file).name in DATASET_FILES:
        return "it is made from codemeta.json: run `sourceledger release` again after `citesync write`"
    if (
        finding.file
        and finding.term
        and PurePosixPath(finding.file).name in MANIFESTS
        and finding.term not in config.write_manifests
    ):
        return f"edit it by hand, or add {finding.term} to write-manifests"
    return "edit it by hand"


def _replace(root: Path, texts: dict[str, str]) -> None:
    """Write each text to a temporary file beside its path under ``root``, then move them all into place.

    A symlink's target is written, and the link stays. A failure before the moves leaves every
    file as it was; only a failed move (a rename within one directory) leaves earlier ones moved.

    Raises:
        CheckError: when a file can't be written, such as one in a read-only folder.
    """
    temps: dict[Path, tuple[str, Path]] = {}
    rel = ""
    try:
        for rel, text in texts.items():
            (root / rel).parent.mkdir(parents=True, exist_ok=True)  # a listed docs/codemeta.json may be the first there
            path = (root / rel).resolve()
            fd, name = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".tmp")
            temps[Path(name)] = rel, path
            with os.fdopen(fd, "w", encoding="utf-8", newline="") as file:
                file.write(text)
            if path.exists():
                shutil.copymode(path, name)
            else:  # mkstemp's file is owner-only; a new file gets what open() would give it
                umask = os.umask(0)
                os.umask(umask)
                Path(name).chmod(0o666 & ~umask)
        for tmp, (rel, path) in temps.items():  # noqa: B007 - the except below names rel
            tmp.replace(path)
    except OSError as err:
        msg = f"{rel}: can't write: {err.strerror}"
        raise CheckError(msg) from err
    finally:
        for tmp in temps:
            tmp.unlink(missing_ok=True)  # moved ones are gone already


def _rewrite(
    doc: Doc,
    source: Doc,
    terms: list[str],
    text: str,
    mapping: Mapping,
    context: str | None,
    root: Path,
    config: Config,
    resource_type: str | None,
    *,
    fill: list[str],
) -> tuple[str, dict[str, str]]:
    """``text`` with ``terms`` set from ``source``, and the reason for each term it left as it was."""
    key = keyword_key(config)
    zenodo_contributor_type = config.zenodo_contributor_type
    zenodo_reads_cff = (
        doc.format == "cff-1.2.0"
        and "license" in fill
        and "zenodo-license-list" not in config.ignore
        and not (root / doc.path).with_name(".zenodo.json").is_file()
    )

    def apply(data: Any) -> dict[str, str]:  # noqa: ANN401 - the round-trip data has format-specific values
        skipped = _apply(doc, source, terms, data, mapping, context, key, zenodo_contributor_type)
        for term in fill:
            try:
                _fill_one(
                    doc,
                    source,
                    term,
                    data,
                    mapping,
                    key,
                    zenodo_contributor_type,
                    zenodo_reads_cff=zenodo_reads_cff,
                )
            except CannotWrite as err:
                skipped[term] = str(err)
        return skipped

    if doc.format in {"cff-1.2.0", "quarto"}:
        yaml = _yaml(text)
        data = yaml.load(text)
        skipped = apply(data)
        if not terms and not context and len(skipped) == len(fill):
            return text, skipped
        out = io.StringIO()
        yaml.dump(data, out)
        head = re.match(r"(?:[ \t]*(?:#.*)?\n)*(?=---)", text)  # ruamel drops the comments above a ---
        return (head[0] if head else "") + out.getvalue(), skipped
    if doc.path.endswith(".toml"):
        data = tomlkit.parse(text)
        skipped = apply(data)
        return tomlkit.dumps(data), skipped
    old = json.loads(text)
    data = copy.deepcopy(old)
    if resource_type:
        type_key = codemeta_type_key(data)
        old_types = data.get(type_key)
        data[type_key] = [*old_types, resource_type] if isinstance(old_types, list) else resource_type
    skipped = apply(data)
    return splice(text, old, data), skipped


def _fill_one(
    doc: Doc,
    source: Doc,
    term: str,
    data: dict[str, Any],
    mapping: Mapping,
    keyword_key: Callable[[str], str],
    zenodo_contributor_type: str | None,
    *,
    zenodo_reads_cff: bool,
) -> None:
    path = mapping[doc.format, term]
    if path is None:
        msg = "the pinned mapping has no place for this field"
        raise CannotWrite(msg)
    raw = source.record[term]
    fill_path = path
    if doc.format == "cff-1.2.0" and term == "license":
        if (existing := locate(doc.format, term, data, path)) is not None:
            msg = f"{existing[1]} already has a value or needs a hand edit"
            raise CannotWrite(msg)
        fill_path = _cff_license_field(path, raw)
    steps = parse_path(fill_path)[0][0]
    key, filter_key, filter_value, _ = steps[0]
    encoded = _fill_value(doc, source, term, mapping, keyword_key, zenodo_contributor_type)
    if zenodo_reads_cff and term == "license" and isinstance(encoded, list):
        raise CannotWrite(ZENODO_GAPS["zenodo-license-list"])
    if filter_key is not None and len(steps) == 2:
        if locate(doc.format, term, data, path) is not None:
            msg = f"{key} already contains an entry for this field"
            raise CannotWrite(msg)
        _append_identifier(doc.format, term, data, key, {filter_key: filter_value, steps[1][0]: encoded})
    elif doc.format == "codemeta" and term in {"identifier", "swhid"}:
        if term == "swhid":
            encoded = {"@type": "PropertyValue", "propertyID": "SWHID", "value": encoded}
        old = data.get(key)
        data[key] = encoded if old in (None, "", []) else [*(old if isinstance(old, list) else [old]), encoded]
    elif len(steps) == 1 and data.get(key) in (None, "", []):
        _set(data, key, _styled(encoded, data.get(key)), data.get(key))
    else:
        msg = f"{key} already has a value or needs a hand edit"
        raise CannotWrite(msg)


def _fill_value(
    doc: Doc,
    source: Doc,
    term: str,
    mapping: Mapping,
    keyword_key: Callable[[str], str],
    zenodo_contributor_type: str | None,
) -> Any:  # noqa: ANN401 - the serializers produce each format's field shape
    blank: Any = ""
    if term in {"author", "contributor", "keywords"}:
        blank = []
    elif doc.format == "codemeta":
        blank = {"identifier": "https://doi.org/", "license": "https://spdx.org/licenses/"}.get(term, "")
    values, skipped = _encode_terms(doc, source, {term: blank}, mapping, keyword_key, zenodo_contributor_type)
    if term in skipped:
        raise CannotWrite(skipped[term])
    return values[term]


def _append_identifier(fmt: str, term: str, data: dict[str, Any], key: str, entry: dict[str, Any]) -> None:
    if fmt == "zenodo":
        if term == "codeRepository":
            entry["scheme"] = "url"
        elif term == "swhid":
            entry["relation"] = "isIdenticalTo"
    old = data.get(key)
    if old is None:
        old = []
    if not isinstance(old, list):
        msg = f"{key} is not a list"
        raise CannotWrite(msg)
    data[key] = [*old, entry]


def _new_codemeta(
    rel: str,
    source: Doc,
    version: str,
    mapping: Mapping,
    keyword_key: Callable[[str], str],
    *,
    resource_type: str = "SoftwareSourceCode",
) -> tuple[str, dict[str, str]]:
    """A codemeta.json at ``rel`` holding each term the source has, spelled as codemeta spells it.

    A term codemeta can't spell is left out, not left blank, and returned with the reason:
    a blank value reads as no value, so check would pass on it and write never fill it.
    """
    blank = {
        "name": "",
        "description": "",
        "version": "",
        "datePublished": "",
        "identifier": "https://doi.org/",  # the blanks' shapes pick the forms: DOI and SPDX URLs
        "codeRepository": "",
        "license": "https://spdx.org/licenses/",
        "author": [],
        "contributor": [],
        "keywords": [],
    }
    data: dict[str, Any] = {"@context": f"https://w3id.org/codemeta/{version}", "@type": resource_type}
    doc = Doc(rel, "codemeta", {}, frozenset(), version, release=True)
    values, skipped = _encode_terms(doc, source, blank, mapping, keyword_key)
    if swhid := source.record.get("swhid"):  # codemeta holds it in identifier, beside the DOI
        value = {"@type": "PropertyValue", "propertyID": "SWHID", "value": codecs.swhid_encode(swhid)}
        values["identifier"] = [values["identifier"], value] if "identifier" in values else value
    if source.roles:  # a Role points at its Person by ORCID, so it isn't copied without the people it names
        skipped["roles"] = (
            "a new codemeta.json gets the people, not their CodeMeta contribution roles; the source keeps them"
        )
    return json.dumps(data | values, indent=2, ensure_ascii=False) + "\n", skipped


def _new_zenodo(
    rel: str,
    source: Doc,
    mapping: Mapping,
    keyword_key: Callable[[str], str],
    zenodo_contributor_type: str | None = None,
) -> tuple[str, dict[str, str]]:
    """GitHub release metadata holding the source's fields; report fields Zenodo can't represent."""
    blank = {
        "name": ("title", ""),
        "description": ("description", ""),
        "author": ("creators", []),
        "contributor": ("contributors", []),
        "version": ("version", ""),
        "license": ("license", ""),
        "datePublished": ("publication_date", ""),
        "identifier": ("doi", ""),
        "keywords": ("keywords", []),
        "codeRepository": ("related_identifiers", ""),
        "swhid": ("related_identifiers", ""),
    }
    doc = Doc(rel, "zenodo", {}, frozenset(), None, release=True)
    values, skipped = _encode_terms(
        doc, source, {t: old for t, (_, old) in blank.items()}, mapping, keyword_key, zenodo_contributor_type
    )
    if any(not person.name for person in source.record.get("author", ())):
        skipped["author"] = "Zenodo needs a name for each creator"
    if source.roles:
        skipped["roles"] = _ROLES_REASON
    related = []
    for term, relation, scheme in (
        ("codeRepository", "isSupplementTo", "url"),
        ("swhid", "isIdenticalTo", "swh"),
    ):
        if term in values:
            related.append({"identifier": values.pop(term), "relation": relation, "scheme": scheme})
    data = {"upload_type": "software", **{blank[term][0]: value for term, value in values.items()}}
    if related:
        data["related_identifiers"] = related
    return json.dumps(data, indent=2, ensure_ascii=False) + "\n", skipped


def _encode_terms(
    doc: Doc,
    source: Doc,
    blank: dict[str, Any],
    mapping: Mapping,
    keyword_key: Callable[[str], str],
    zenodo_contributor_type: str | None = None,
) -> tuple[dict[str, Any], dict[str, str]]:
    """Each term of ``blank`` the source holds, spelled for ``doc`` in its blank's shape, and why any is left out."""
    values, skipped = {}, {}
    for term in (t for t in blank if t in source.record):
        try:
            if term in PEOPLE:
                values[term] = _people(
                    doc.format,
                    blank[term],
                    source,
                    str(mapping[doc.format, term]),
                    mapping,
                    term,
                    zenodo_contributor_type,
                )
            else:
                values[term] = _encode(doc, source, term, source.record[term], blank[term], keyword_key)
        except CannotWrite as err:
            skipped[term] = str(err)
    return values, skipped


def _yaml(text: str) -> YAML:
    """A round-trip YAML set to the file's own indentation, with no line wrapping."""
    _, indent, offset = load_yaml_guess_indent(text)
    yaml = YAML()
    yaml.preserve_quotes = True
    yaml.width = 1 << 16
    yaml.explicit_start = bool(re.search(r"^---", text, re.MULTILINE))
    if indent:
        yaml.indent(mapping=max(indent - (offset or 0), 2), sequence=indent, offset=offset or 0)
    return yaml


def _apply(  # noqa: C901 - retains format-specific field shapes
    doc: Doc,
    source: Doc,
    terms: list[str],
    data: Any,  # noqa: ANN401
    mapping: Mapping,
    context: str | None,
    keyword_key: Callable[[str], str],
    zenodo_contributor_type: str | None,
) -> dict[str, str]:
    skipped = {}
    if context:
        iri = f"https://w3id.org/codemeta/{context}"
        old = data["@context"]
        data["@context"] = [iri if codemeta_version(c) else c for c in old] if isinstance(old, list) else iri
    for term in terms:
        path = mapping[doc.format, term]
        assert path is not None  # noqa: S101 - write() only passes terms the file holds
        slot = locate(doc.format, term, data, path)
        if (
            doc.format == "zenodo"
            and term == "contributor"
            and zenodo_contributor_type
            and data.get("contributors") == []
        ):
            slot = data, "contributors"
        if slot is None:
            continue
        container, key = slot
        old = container[key]
        if doc.format == "cff-1.2.0" and term == "license" and " | " in path:
            target = _cff_license_field(path, source.record[term])
            if key != target:
                skipped[term] = f"move the licence to {target}"
                continue
        if isinstance(old, dict) and old.get("workspace") is True:
            skipped[term] = "inherited from [workspace.package] in the workspace's Cargo.toml"
            continue
        try:
            if term in PEOPLE:
                new = _people(doc.format, old, source, path, mapping, term, zenodo_contributor_type)
            else:
                new = _encode(doc, source, term, source.record[term], old, keyword_key)
        except CannotWrite as err:
            skipped[term] = str(err)
            continue
        if new is not old:
            _set(container, key, _styled(new, old), old)
    return skipped


def _encode(doc: Doc, source: Doc, term: str, value: Any, old: Any, keyword_key: Callable[[str], str]) -> Any:  # noqa: ANN401, C901, PLR0911 - one branch per term
    """``value`` spelled for ``doc``'s format, in the shape ``old`` has; ``keyword_key`` compares keywords."""
    fmt = doc.format
    if term == "version":
        if fmt in {"cargo", "npm", "typst", "quarto"}:
            semver = codecs.version_encode_semver(value)
            # Typst takes only major.minor.patch: a pre-release or build tag makes the package unpublishable.
            if fmt == "typst" and not re.fullmatch(r"\d+\.\d+\.\d+", semver):
                msg = f"Typst package versions are major.minor.patch only, not {semver}"
                raise CannotWrite(msg)
            return semver
        if fmt == "pep621":
            if isinstance(key := codecs.version_key(value), str):
                msg = f"{value} is not a PEP 440 version"
                raise CannotWrite(msg)
            return str(key)
        return value
    if term == "license":
        return _license(fmt, value, old)
    if term == "identifier":
        return _identifier(value, old, codecs.doi_decode, _doi_form)
    if term == "swhid":
        spell = codecs.swhid_key if fmt == "cff-1.2.0" else codecs.swhid_encode  # CFF 1.2.0 takes no qualifiers
        return _identifier(value, old, codecs.swhid_decode, lambda swhid, _: spell(swhid))
    if term == "codeRepository":
        if isinstance(old, dict):  # npm's {type, url}
            old["url"] = _encode(doc, source, term, value, old["url"], keyword_key)
            return old
        old = old.strip()
        return ("git+" if old.startswith("git+") else "") + value + (".git" if old.endswith(".git") else "")
    if term == "datePublished":
        return _date(value, old)
    if term == "keywords":
        key = cargo_keyword_key(keyword_key, doc, source)
        return _keywords(old, value, key, add=doc.is_citation, remove=source.is_citation or not doc.is_citation)
    return value


def _date(value: str, old: Any) -> Any:  # noqa: ANN401
    """``value`` as CFF, CodeMeta and Zenodo all take it, ``YYYY-MM-DD``; an unquoted CFF date stays a YAML date.

    Raises:
        CannotWrite: when ``value`` is not such a date.
    """
    try:
        day = dt.date.fromisoformat(value)
    except ValueError as err:
        msg = f"{value} is not a YYYY-MM-DD date"
        raise CannotWrite(msg) from err
    return day if isinstance(old, dt.date) else day.isoformat()


def _identifier(
    new: str,
    old: Any,  # noqa: ANN401
    decode: Callable[[object], str | None],
    spell: Callable[[str, Any], str],
) -> Any:  # noqa: ANN401
    """``new`` spelled by ``spell`` like the value it replaces: in place inside a codemeta list or PropertyValue.

    The value replaced is the one ``decode`` reads, so a DOI and a SWHID in one codemeta ``identifier`` stay apart.
    """
    if isinstance(old, list):  # codemeta: the first value decode reads is the one read
        i = next(i for i, el in enumerate(old) if decode(el))
        return [*old[:i], _identifier(new, old[i], decode, spell), *old[i + 1 :]]
    if isinstance(old, dict):  # a schema.org PropertyValue: set the keys holding the value, keep the rest
        for key in ("value", "url"):
            if decode(old.get(key)):
                old[key] = _identifier(new, old[key], decode, spell)
        return old
    return spell(new, old)


def _doi_form(doi: str, old: Any) -> str:  # noqa: ANN401
    """``doi`` as a URL or bare, as ``old`` is."""
    form = "url" if isinstance(old, str) and old.strip().lower().startswith("http") else "bare"
    return codecs.doi_encode(doi, form)


def _cff_license_field(path: str, value: str) -> str:
    spdx_key, _, url_key = path.partition(" | ")
    if url_key and re.fullmatch(r"(?:https?|s?ftp)://\S+", value.lower()):
        return url_key
    return spdx_key


def _ungrouped(item: str) -> str:
    """``item`` without the expression's grouping parentheses, keeping balanced ones inside a URL."""
    item = item.strip().lstrip("(").strip()
    while item.endswith(")") and item.count(")") > item.count("("):
        item = item[:-1].strip()
    return item


def _license(fmt: str, spdx: str, old: Any) -> Any:  # noqa: ANN401
    """CFF and codemeta write ``A OR B`` as a list, codemeta as SPDX URLs where the file does.

    Raises:
        CannotWrite: for any compound expression in Zenodo, and ``AND`` or ``WITH`` in CFF and codemeta.
    """
    operators = set(spdx.split()) & {"AND", "OR", "WITH"}
    if fmt == "zenodo":
        if (
            operators
            or spdx.casefold() == "proprietary"
            or spdx.lower().startswith(("https://", "http://", "ftp://", "sftp://"))
        ):
            msg = "Zenodo takes one licence id"
            raise CannotWrite(msg)
        return codecs.license_encode(spdx, "zenodo")
    if isinstance(old, dict) and "text" in old:  # PEP 621's legacy {text = ...}
        old["text"] = spdx
        return old
    if fmt not in {"cff-1.2.0", "codemeta"}:
        return spdx
    if operators - {"OR"}:
        msg = "a licence list can only say OR, not AND or WITH"
        raise CannotWrite(msg)
    first = old[0] if isinstance(old, list) and old else old
    form = "spdx-url" if isinstance(first, str) and first.startswith("http") else "spdx"
    ids = []
    for item in spdx.split(" OR "):
        value = _ungrouped(item)
        is_url = value.lower().startswith(("http://", "https://", "ftp://", "sftp://"))
        proprietary = value.casefold() == "proprietary"
        if fmt == "cff-1.2.0" and (proprietary or (is_url and " OR " in spdx)):
            msg = "cff-1.2.0 needs a specific licence"
            raise CannotWrite(msg)
        ids.append(
            codecs.license_encode(value, "spdx" if is_url or proprietary or value.startswith("LicenseRef-") else form)
        )
    return ids if len(ids) > 1 or isinstance(old, list) else ids[0]


def _keywords(old: Any, value: tuple[str, ...], key: Callable[[str], str], *, add: bool, remove: bool) -> Any:  # noqa: ANN401
    """``old`` with the words not in ``value`` removed, and those missing added at the end, as the rule asks.

    Words compare by ``key``.

    Between citation files the sets must be equal (both); a manifest's must be a
    subset of a citation file's, so only the manifest loses words, or only the citation file gains them.
    """
    items = old if isinstance(old, list) else [old]
    want, near_miss = set(map(key, value)), near_misses(value, key)
    for i, word in enumerate(items):  # a near miss takes the source's spelling where it stands
        if (near := near_miss(str(word))) and key(near) not in {key(str(k)) for k in items}:
            items[i] = _styled(near, word)
    if remove:
        for i in reversed(range(len(items))):
            if key(str(items[i])) not in want:
                del items[i]
    if add:
        have = {key(str(k)) for k in items}
        items.extend(_styled(k, items[0] if items else None) for k in value if key(k) not in have)
    return items


def _people(
    fmt: str,
    old: Any,  # noqa: ANN401
    source: Doc,
    path: str,
    mapping: Mapping,
    term: str,
    zenodo_contributor_type: str | None = None,
) -> Any:  # noqa: ANN401
    """``term``'s list for ``fmt``, with the source's people in the source's order.

    An existing entry is kept, with its other fields, when its name or ORCID
    matches; it is renamed on an ORCID match and gets the source's ORCID where
    both have one. Anyone else becomes a new entry, so an email or affiliation
    never moves to a different person. Entries with no name or ORCID stay, at the
    end. npm keeps one author, so only the first is set and the rest stay.

    Raises:
        CannotWrite: when an entry it would drop holds more than a name and ORCID, or an ORCID
            while someone with no ORCID is added, or when a Zenodo contributor would be added,
            since Zenodo needs a contributor type and none was configured.
    """
    items = list(old) if isinstance(old, list) else [old]
    decoded = [person(fmt, el, path, mapping, term) for el in items]
    npm = term == "author" and bool(ONE_AUTHOR & {fmt, source.format})
    # only a one-author format has one author slot: a new file from a merged one-author source takes them all
    one = term == "author" and fmt in ONE_AUTHOR
    people: tuple[Person, ...] = source.record[term][:1] if one else source.record[term]
    matches = _matches(decoded, people)
    used = {i for i in matches if i is not None}
    if fmt == "zenodo" and term == "contributor" and None in matches and zenodo_contributor_type is None:
        msg = "Zenodo needs a type for each contributor, which citesync doesn't choose"
        raise CannotWrite(msg)
    if mapping[fmt, f"{term}.@id"] is None and (
        nameless := next((p for p, i in zip(people, matches, strict=True) if i is None and not p.name), None)
    ):
        msg = f"{nameless.orcid} has no name, and this file has no place for an ORCID"
        raise CannotWrite(msg)
    kept = {matches[0]} if one else {i for i, q in enumerate(decoded) if i in used or npm or q is None}
    # a new name with no ORCID may be a dropped entry renamed: its ORCID can't be moved over safely, nor lost
    renamed = any(i is None and not p.orcid and not p.organization for p, i in zip(people, matches, strict=True))
    for i, el in enumerate(items):  # before any entry changes, so a skipped field stays as it was
        orcid = "ORCID" if renamed and (q := decoded[i]) and q.orcid else None
        if i not in kept and (extra := _extra(fmt, el, path, mapping, term) or orcid):
            q = decoded[i]
            msg = f"renaming would drop the {extra} of {(q.name if q and q.name else el)!r}"
            raise CannotWrite(msg)
    out = []
    for p, i in zip(people, matches, strict=True):
        if i is None:
            out.append(_new_person(fmt, p, path, mapping, items[0] if items else None, term, zenodo_contributor_type))
            continue
        q = decoded[i]
        assert q is not None  # noqa: S101 - _match skips entries that read as no one
        if not same_name(q, p):
            _rename(fmt, items[i], p, path, mapping, term)
        if q.orcid and p.orcid and q.orcid != p.orcid:
            okey = relative(str(mapping[fmt, f"{term}.@id"]), path)
            value = _fields(fmt, p, path, mapping, term)[okey]
            okey = "id" if fmt == "codemeta" and okey == "@id" and okey not in items[i] and "id" in items[i] else okey
            items[i][okey] = _styled(value, items[i][okey])
        out.append(items[i])
    out += [el for i, el in enumerate(items) if i not in used and (npm or decoded[i] is None)]
    if not isinstance(old, list):
        return out[0] if len(out) == 1 or one else out
    _relist(old, out)
    return old


def _extra(fmt: str, element: Any, path: str, mapping: Mapping, term: str) -> str | None:  # noqa: ANN401
    """What an author entry holds besides a name and ORCID: a key, or an npm or Cargo string's email or url."""
    if isinstance(element, str):
        return "email" if "<" in element else "url" if "(" in element else None
    if not isinstance(element, dict):
        return None
    names = {relative(at, path) for t in person_terms(term) if (at := mapping[fmt, t])}
    if fmt == "codemeta":
        names |= {"id", "type"}
        for key in ("@id", "id"):
            if element.get(key) and not codemeta_orcid(element[key]):
                return key
    return next((str(k) for k in element if k not in names | {"@type", "name", "name-particle", "name-suffix"}), None)


def _relist(old: list[Any], new: list[Any]) -> None:
    """Make ``old`` hold ``new``'s elements in place, by deletes and appends where that will do.

    In place keeps the list's own layout (a multi-line TOML array, a YAML sequence's comments).
    """
    kept = [el for el in old if any(el is n for n in new)]
    if len(kept) <= len(new) and all(a is b for a, b in zip(kept, new, strict=False)):
        for i in reversed(range(len(old))):
            if not any(old[i] is n for n in kept):
                del old[i]
        old.extend(new[len(kept) :])
    else:  # a reorder: rebuild the list
        old.clear()
        old.extend(new)


def _matches(decoded: list[Person | None], people: tuple[Person, ...]) -> list[int | None]:
    """For each of ``people`` in turn, the entry of ``decoded`` it matches, each entry used once."""
    used: set[int] = set()
    matches = []
    for p in people:
        matches.append(i := _match(decoded, used, p))
        if i is not None:
            used.add(i)
    return matches


def _match(decoded: list[Person | None], used: set[int], p: Person) -> int | None:
    """The first unused entry with ``p``'s name, else the first with ``p``'s ORCID."""
    free = [(i, q) for i, q in enumerate(decoded) if q is not None and i not in used]
    by_name = (i for i, q in free if p.name and same_name(q, p))
    by_orcid = (i for i, q in free if p.orcid and q.orcid == p.orcid)
    return next(by_name, next(by_orcid, None))


# Shared name rules pinned in tests/contracts/shared-names/people-v4.json.
_PARTICLES = frozenset(
    {
        "van",
        "von",
        "de",
        "del",
        "della",
        "di",
        "da",
        "du",
        "le",
        "la",
        "den",
        "der",
        "ten",
        "ter",
        "dos",
        "das",
        "do",
        "los",
        "las",
        "degli",
        "dei",
        "dalla",
        "dal",
        "zu",
        "zur",
        "af",
        "bin",
        "ibn",
        "el",
        "al",
        "van't",
    }
)
_SUFFIXES = frozenset({"jr", "sr", "ii", "iii", "junior"})
_GIVEN_NAME_ENDS = frozenset(
    {
        "angeles",
        "carmen",
        "carmo",
        "cassia",
        "conceicao",
        "dolores",
        "fatima",
        "gracas",
        "guadalupe",
        "lourdes",
        "mercedes",
        "montserrat",
        "pilar",
        "rocio",
        "socorro",
    }
)


def _without_marks(word: str) -> str:
    return "".join(
        char for char in unicodedata.normalize("NFD", word) if not unicodedata.category(char).startswith("M")
    )


def _is_suffix(word: str) -> bool:
    return _without_marks(word).casefold().removesuffix(".") in _SUFFIXES


def _is_initial(word: str) -> bool:
    letters = _without_marks(word.removesuffix("."))
    return len(letters) == 1 and letters.isalpha()


def _is_particle(word: str) -> bool:
    return word.casefold().replace("\u2019", "'").replace("\u02bc", "'") in _PARTICLES


def _split_name(name: str | None) -> tuple[str, str]:
    """Split a display name in given-first or comma-separated family-first order.

    A single word is the family name. A generational suffix stays with the family.
    A particle can introduce a compound family name unless it belongs to a given
    name or either following word is an initial. `init` lists each guess for review.
    """
    text = name or ""
    words = text.split()
    if "," in text:
        parts = [" ".join(part.split()) for part in text.split(",")]
        if len(parts) == 3 and all(parts) and _is_suffix(parts[2]):
            family, given, suffix = parts
            return given, f"{family} {suffix}"
        if len(parts) == 2 and all(parts):
            family, given = parts
            if not _is_suffix(given):
                return given, family
            words = [*family.split(), given]

    end = len(words) - 1 if len(words) > 2 and _is_suffix(words[-1]) else len(words)
    start = max(end - 1, 0)
    lead = end - 3
    if (
        lead >= 1
        and _is_particle(words[lead])
        and _without_marks(words[lead + 1]).casefold() not in _GIVEN_NAME_ENDS
        and not any(_is_initial(word) for word in words[lead + 1 : end])
    ):
        start = lead
    while start > 1 and _is_particle(words[start - 1]):
        start -= 1
    return " ".join(words[:start]), " ".join(words[start:])


def _fields(fmt: str, p: Person, path: str, mapping: Mapping, term: str) -> dict[str, str]:
    """A person's name and ORCID under the keys ``fmt`` keeps them in."""
    gkey, fkey, okey = (relative(at, path) if (at := mapping[fmt, t]) else None for t in person_terms(term))
    given, family = p.given, p.family
    if family is None:
        rest, family = _split_name(p.name)
        given = rest or None
    if gkey == fkey:
        fields = {gkey: codecs.zenodo_name_encode(given, family) if fmt == "zenodo" else p.name}
    else:
        fields = {gkey: given, fkey: family}
    if okey and p.orcid:
        fields[okey] = codecs.orcid_encode(p.orcid, "bare" if fmt == "zenodo" else "url")
    return {str(k): v for k, v in fields.items() if v}


def _new_person(
    fmt: str,
    p: Person,
    path: str,
    mapping: Mapping,
    like: Any,  # noqa: ANN401
    term: str,
    zenodo_contributor_type: str | None = None,
) -> Any:  # noqa: ANN401
    if fmt == "zenodo" and not p.name:
        msg = "Zenodo needs a name for each person"
        raise CannotWrite(msg)
    fields = _fields(fmt, p, path, mapping, term)
    if fmt == "zenodo" and term == "contributor" and zenodo_contributor_type is not None:
        fields["type"] = zenodo_contributor_type
    if fmt in {"cargo", "typst", "quarto"} or (fmt == "npm" and not isinstance(like, dict)):
        return p.name or ""
    if fmt == "pep621":
        table = tomlkit.inline_table()
        table.update(fields)
        return table
    if p.organization and fmt in {"codemeta", "cff-1.2.0"}:
        return {"@type": "Organization", "name": p.name} if fmt == "codemeta" else CommentedMap(name=p.name)
    if fmt == "codemeta":
        return {"@type": "Person", **fields}
    if fmt == "cff-1.2.0":
        return CommentedMap((k, _styled(v, like.get(k) if isinstance(like, dict) else None)) for k, v in fields.items())
    return fields


def _rename(fmt: str, element: Any, p: Person, path: str, mapping: Mapping, term: str) -> None:  # noqa: ANN401
    """Set the name of an entry matched by ORCID, in place; only the citation files have ORCIDs."""
    fields = _fields(fmt, p, path, mapping, term)
    if fmt == "codemeta" and codemeta_person(element) is not element:  # a name-only entry keeps its one name
        element["name"] = p.name
        return
    keys = {relative(str(mapping[fmt, t]), path) for t in person_terms(term)[:2]}
    if fmt == "cff-1.2.0" and cff_person(element).get("family-names") == fields.get("family-names"):
        keys.discard("family-names")  # only the given name changed: the particle and suffix stay as they are
    elif fmt == "cff-1.2.0":
        for key in ("name-particle", "name-suffix"):
            element.pop(key, None)  # folded into family-names by now
    for key in keys:
        if key in fields:
            element[key] = _styled(fields[key], element.get(key))
        else:
            element.pop(key, None)


def _set(container: Any, key: str, new: Any, old: Any) -> None:  # noqa: ANN401
    """``container[key] = new``, moving a YAML end-of-line comment by as much as the value grew."""
    container[key] = new
    comment = getattr(container, "ca", None) and container.ca.items.get(key)
    if comment and comment[2] is not None and isinstance(old, str) and isinstance(new, str):
        comment[2].column = max(comment[2].column + len(new) - len(old), 0)


def _styled(new: Any, old: Any) -> Any:  # noqa: ANN401
    """``new`` in ``old``'s YAML quoting style, so a quoted CFF value stays quoted."""
    if isinstance(old, ScalarString) and isinstance(new, str) and not isinstance(new, ScalarString):
        return type(old)(new)
    return new
