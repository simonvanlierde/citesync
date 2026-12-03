"""Compare the files' records term by term and report what disagrees."""

from collections.abc import Callable, Iterable
from dataclasses import dataclass, field, replace
from pathlib import Path

from citesync import codecs
from citesync.config import Config, git_top
from citesync.errors import CheckError, UnreadableError
from citesync.formats import (
    CITATION_FILES,
    DATASET_FILES,
    FORMAT_OF,
    MANIFESTS,
    ONE_AUTHOR,
    Doc,
    Person,
    format_of,
    read_doc,
    same_name,
    slots,
)
from citesync.mapping import DATASETS, FORMATS, IMPORTED, PEOPLE, TERMS, Mapping, load_mapping
from citesync.rules import MISMATCH, RULES, url


@dataclass(frozen=True)
class Finding:
    """One finding from a rule in :data:`citesync.rules.RULES`.

    ``file`` is None for a ``not-checked`` term no file holds, ``term`` None for an
    ``unreadable`` file. ``line`` and ``column`` are 1-based, when known.
    """

    file: str | None
    term: str | None
    rule: str
    message: str = field(compare=False)  # one finding per file, term and rule: the first comparison wins
    line: int | None = field(default=None, compare=False)
    column: int | None = field(default=None, compare=False)
    hint: str | None = field(default=None, compare=False)

    @property
    def severity(self) -> str:
        """``error``, ``warning`` or ``info``, from the rule."""
        return RULES[self.rule].severity

    @property
    def help(self) -> str:
        """What to do about this finding, normally from the rule."""
        return self.hint or RULES[self.rule].help

    @property
    def text(self) -> str:
        """The message, after the term it is about."""
        return f"{self.term}: {self.message}" if self.term else self.message

    @property
    def where(self) -> str | None:
        """``file:line:column``, or the file alone when the line isn't known."""
        return f"{self.file}:{self.line}:{self.column}" if self.line else self.file

    def sort_key(self) -> tuple[bool, str, str, str]:
        """Findings sort by file, rule and term; those on no file come last."""
        return (self.file is None, self.file or "", self.rule, self.term or "")

    def as_dict(self) -> dict[str, str | int | None]:
        """The JSON form."""
        return {
            "rule": self.rule,
            "severity": self.severity,
            "file": self.file,
            "term": self.term,
            "message": self.message,
            "help": self.help,
            "url": url(self.rule),
            "line": self.line,
            "column": self.column,
        }


def discover(root: Path, config: Config) -> list[str]:
    """The files to compare, source first.

    Default: every citation file present, and every manifest at the root. A
    ``manifests`` list replaces the default list. A listed citation file that
    doesn't exist yet is skipped here; :func:`read_docs` reports it.

    Raises:
        CheckError: when the source or a listed manifest is missing.
    """
    if not (root / config.source).is_file():
        msg = f"{config.source}: the source file is missing from {root}"
        msg += "; name another with --source, or the repo with --root"
        raise CheckError(msg)
    citation = config.files if config.files is not None else tuple(CITATION_FILES)
    paths = [config.source, *(p for p in citation if (root / p).is_file())]
    if config.manifests is None:
        paths += [p for p in (*MANIFESTS, *DATASET_FILES) if (root / p).is_file()]
    else:
        for path in config.manifests:
            if not (root / path).is_file():
                msg = f"{path}: listed under manifests but missing"
                raise CheckError(msg)
        paths += config.manifests
    if (ds := dataset_codemeta_path(root, config)) and (root / ds).is_file():
        paths.append(ds)
    return list(dict.fromkeys(paths))


def dataset_codemeta_path(root: Path, config: Config) -> str | None:
    """The dataset CodeMeta path, kept distinct from software files and other outputs.

    Raises:
        CheckError: when the dataset path resolves to another metadata input or output.
    """
    path = config.dataset_codemeta
    if path is None:
        path = "dataset.codemeta.json" if (root / "dataset.codemeta.json").is_file() else None
    if path is not None:
        target = (root / path).resolve()
        others = (config.source, *FORMAT_OF, *(config.files or ()), *(config.manifests or ()), *config.exports)
        for other in dict.fromkeys(others):
            if target == (root / other).resolve():
                msg = f"dataset-codemeta {path!r} and {other!r} resolve to the same file"
                raise CheckError(msg)
    return path


def dataset_source(source: Doc, config: Config) -> Doc:
    """The source with its licence replaced by the configured dataset licence."""
    if config.dataset_license is None:
        return source
    return replace(
        source,
        record=source.record | {"license": codecs.license_decode(config.dataset_license) or config.dataset_license},
        slots=source.slots | {"license"},
    )


def software_docs(docs: list[Doc], dataset_path: str | None) -> list[Doc]:
    """Keep the selected source and exclude derived datasets from software citation exports."""
    return docs[:1] + [doc for doc in docs[1:] if doc.path != dataset_path and doc.format not in DATASETS]


def missing(root: Path, config: Config) -> list[str]:
    """Configured citation and dataset CodeMeta files that do not exist."""
    files = [p for p in config.files or () if not (root / p).is_file()]
    if (
        config.dataset_codemeta
        and not (root / config.dataset_codemeta).is_file()
        and config.dataset_codemeta not in files
    ):
        files.append(config.dataset_codemeta)
    return files


def metadata_order(path: str, fmt: str | None = None) -> tuple[int, str]:
    """Compare or merge in format order (``fmt``, else the one ``path`` names), then by path within a format."""
    return (*FORMATS, *IMPORTED, *DATASETS).index(fmt or format_of(path)), path


def read_docs(
    root: Path,
    config: Config,
    mapping: Mapping,
    *,
    prefer_released_manifest: bool = False,
    parsed: dict[str, Doc] | None = None,
) -> tuple[list[Doc], list[Finding]]:
    """Read the files to compare, leaving out root manifests that aren't released.

    The source comes first, then the others in a fixed order (citation files, then
    manifests, by format), so which file a finding names never depends on config order.
    A file that can't be read gives an ``unreadable`` finding and an empty doc in its place,
    and a manifest left out a ``manifest-skipped`` one.
    For CFF generation, an implicit manifest source can yield to a released one.
    ``parsed`` reuses successful reads from the same root and config while their inputs are unchanged.
    """
    docs = []
    unreadable = [
        Finding(
            p, None, "file-missing", "set by dataset-codemeta" if p == config.dataset_codemeta else "listed under files"
        )
        for p in missing(root, config)
    ]
    ds = dataset_codemeta_path(root, config)
    for path in discover(root, config):
        fmt_override = "codemeta" if path == ds else None
        try:
            doc = parsed.get(path) if parsed is not None else None
            if doc is None:
                doc = read_doc(
                    root,
                    path,
                    mapping,
                    keep_empty_contributors=config.zenodo_contributor_type is not None and path != config.source,
                    fmt=fmt_override,
                )
                if parsed is not None:
                    parsed[path] = doc
            docs.append(doc)
        except UnreadableError as err:
            unreadable.append(Finding(err.path, None, "unreadable", err.message, err.line, err.column))
            fmt = fmt_override or format_of(path)
            docs.append(Doc(path, fmt, {}, slots(fmt, mapping), None, release=True, readable=False))
    if config.manifests is None:  # a manifest named in config, or the source, is checked whatever it is
        if prefer_released_manifest and not docs[0].release:
            alternate = next((i for i, d in enumerate(docs[1:], 1) if d.release and d.path in MANIFESTS), None)
            if alternate is not None:
                docs.insert(0, docs.pop(alternate))
        kept = [d for d in docs if d.release or d.is_citation or d is docs[0]]
        unreadable += [
            Finding(d.path, None, "manifest-skipped", _NOT_RELEASED[d.format]) for d in docs if d not in kept
        ]
        docs = kept
    return docs[:1] + sorted(docs[1:], key=lambda d: metadata_order(d.path, d.format)), unreadable


_NOT_RELEASED = {
    "pep621": "no [build-system], so it isn't a package",
    "npm": '"private": true, so it is never published',
}


def check(
    root: Path, config: Config, *, tags: list[str] | None = None, parsed: dict[str, Doc] | None = None
) -> tuple[list[Finding], int, list[str]]:
    """Sorted findings, file count and unused ignores. Read local Git tags unless supplied.

    ``parsed`` has the same contract as in :func:`read_docs`.
    """
    mapping = load_mapping()
    docs, read = read_docs(root, config, mapping, parsed=parsed)
    required, additional = required_findings(root, docs, config, mapping)
    extra = [*read, *required, *version_behind_tag(docs[0], git_tags(root) if tags is None else tags)]
    ds_path = dataset_codemeta_path(root, config)
    if config.exports:
        from citesync.export import stale  # noqa: PLC0415

        extra += stale(root, software_docs(docs, ds_path), config)
    found, unused = findings(
        docs,
        extra,
        config,
        dataset_path=ds_path,
        dataset_doc=dataset_source(docs[0], config) if ds_path else docs[0],
    )
    if any(f.file and f.term for f in found):  # a check with nothing to point at reads no file twice
        from citesync.positions import place  # noqa: PLC0415

        found = place(root, docs, found, mapping)
    return sorted(found, key=Finding.sort_key), len(docs) + additional, unused


def required_findings(root: Path, docs: list[Doc], config: Config, mapping: Mapping) -> tuple[list[Finding], int]:
    """Check required values independently of discovery and source knowledge, without changing write's inputs."""
    found, additional = [], 0
    by_path = {doc.path: doc for doc in docs}
    for path, terms in config.required_fields:
        doc = by_path.get(path)
        if doc is None:
            if not (root / path).exists():
                found.extend(
                    Finding(path, term, "required-field-missing", "required file is missing") for term in terms
                )
                continue
            additional += 1
            try:
                doc = read_doc(
                    root,
                    path,
                    mapping,
                    fmt="codemeta" if path in {config.dataset_codemeta, "dataset.codemeta.json"} else None,
                )
            except UnreadableError as err:
                found.append(Finding(err.path, None, "unreadable", err.message, err.line, err.column))
                continue
        if doc.readable:
            found.extend(
                Finding(path, term, "required-field-missing", "required value is missing or empty")
                for term in terms
                if not doc.record.get(term)
            )
    return found, additional


def git_tags(root: Path) -> list[str]:
    """The tag names of the git repository holding ``root``, read from its files; none outside one.

    Reads loose refs and ``packed-refs`` in the common git dir, so a linked worktree sees the
    clone's tags. Running ``git`` would cost a process per check.
    """
    top = git_top(root)
    if top is None:
        return []
    git = top / ".git"
    if git.is_file():  # a linked worktree: "gitdir: <path>", whose commondir file points at the clone's .git
        git = (top / git.read_text(encoding="utf-8").removeprefix("gitdir:").strip()).resolve()
        if (git / "commondir").is_file():
            git = (git / (git / "commondir").read_text(encoding="utf-8").strip()).resolve()
    tags = [p.relative_to(git / "refs/tags").as_posix() for p in (git / "refs/tags").rglob("*") if p.is_file()]
    if (git / "packed-refs").is_file():
        lines = (git / "packed-refs").read_text(encoding="utf-8").splitlines()
        tags += [
            ref.removeprefix("refs/tags/")
            for _, _, ref in (line.partition(" ") for line in lines)
            if ref.startswith("refs/tags/")
        ]
    return tags


def version_behind_tag(source: Doc, tags: list[str]) -> list[Finding]:
    """A warning when the source's version is older than the newest tag that reads as a version."""
    version = source.record.get("version")
    if not version or not tags:
        return []
    from packaging.version import InvalidVersion, Version  # noqa: PLC0415 - 2.5 ms, only in a repo with tags

    versions = {}
    for tag in tags:
        try:
            versions[tag] = Version(tag)
        except InvalidVersion:
            continue
    try:
        current = Version(version)
    except InvalidVersion:
        return []
    newest = max(versions, key=versions.__getitem__, default=None)
    if newest is None or versions[newest] <= current:
        return []
    return [Finding(source.path, "version", "version-behind-tag", f"{version}, the newest tag is {newest}")]


def findings(
    docs: list[Doc],
    extra: list[Finding],
    config: Config,
    *,
    dataset_path: str | None = None,
    dataset_doc: Doc | None = None,
) -> tuple[set[Finding], list[str]]:
    """The findings for ``docs`` and ``extra`` less the rules ``ignore`` lists, and the entries that matched none.

    ``docs`` (the source first) and ``extra`` are as :func:`read_docs` gives them. :func:`check` adds
    ``version-behind-tag`` to ``extra``: it needs the repo's tags, and write never fixes it.
    """
    found: set[Finding] = set(extra)
    source = docs[0]
    dataset_path = dataset_path or config.dataset_codemeta
    found.update(
        Finding(doc.path, "@type", "dataset-type-mismatch", "expected Dataset")
        for doc in docs
        if doc.path == dataset_path and doc.readable and not doc.is_dataset
    )
    for doc in docs:
        configured = config.codemeta_version
        if configured and doc.readable and doc.is_citation and doc.format == "codemeta" and doc.version != configured:
            detail = f"{doc.version}, configured {configured}"
            found.add(Finding(doc.path, "@context", "context-mismatch", detail))
        for term, message in doc.import_notes:
            found.add(Finding(doc.path, term, "metadata-omitted", message))
        for key, rule, message in doc.file_rules:
            found.add(Finding(doc.path, key, rule, message))
        for key, rule in doc.zenodo_gaps:
            found.add(Finding(doc.path, key, rule, ZENODO_GAPS[rule]))
    for term in TERMS:
        if not source.readable and has_slot(source, term):
            found.add(Finding(source.path, term, "not-checked", "not compared with the source: it can't be read"))
        elif not any(term in d.record for d in docs):
            found.add(Finding(None, term, "not-checked", "no file holds a value"))
            continue
        found.update(
            compare_term(
                term,
                docs,
                kw_key=keyword_key(config),
                dataset_path=dataset_path,
                dataset_doc=dataset_doc,
            )
        )
    unused = [rule for rule in config.ignore if not any(f.rule == rule for f in found)]
    return {f for f in found if f.rule not in config.ignore}, unused


ZENODO_GAPS = {
    "zenodo-license-list": "a list: with no .zenodo.json, Zenodo reads one licence and refuses the release",
    "zenodo-drops-field": "with no .zenodo.json, Zenodo leaves this out of the record",
}


def has_slot(doc: Doc, term: str) -> bool:
    """Whether ``doc`` can be the reference for ``term``: a manifest's name and description never are."""
    return term in doc.slots and (doc.is_citation or term not in {"name", "description"})


def compare_term(
    term: str,
    docs: list[Doc],
    *,
    kw_key: Callable[[str], str],
    dataset_path: str | None = None,
    dataset_doc: Doc | None = None,
) -> Iterable[Finding]:
    """Compare ``term`` in ``docs[1:]`` with the source ``docs[0]``.

    When the source has no slot or no value for it (docs/check.md), the other files that hold
    it are compared with each other. A source with no ORCID slot (a manifest) also
    gets its authors' ORCIDs compared that way, and a manifest source gets the
    keywords of the rest compared that way, since a subset of one isn't a subset of all.
    """
    source, others = docs[0], [d for d in docs[1:] if term in d.record]
    if term == "license" and dataset_path and dataset_doc is not None:
        ds = [d for d in others if d.path == dataset_path or d.format in DATASETS]
        others = [d for d in others if not (d.path == dataset_path or d.format in DATASETS)]
        ds_found = [compare(term, dataset_doc, d, kw_key=kw_key) for d in ds] if "license" in dataset_doc.record else []
    else:
        ds_found = []
    if has_slot(source, term) and term in source.record:
        found = [compare(term, source, doc, kw_key=kw_key) for doc in others]
        if term in PEOPLE and f"{term}.@id" not in source.slots:
            found += _between(term, others, orcid_only=True, kw_key=kw_key)
        elif term == "keywords" and not source.is_citation:
            found += _between(term, others, kw_key=kw_key)
    else:
        found = _between(term, others, kw_key=kw_key)
    return [f for f in (*found, *ds_found) if f]


def _between(
    term: str, holders: list[Doc], *, orcid_only: bool = False, kw_key: Callable[[str], str]
) -> list[Finding | None]:
    return [
        compare(term, earlier, later, orcid_only=orcid_only, kw_key=kw_key)
        for i, later in enumerate(holders)
        for earlier in holders[:i]
    ]


def compare(term: str, ref: Doc, doc: Doc, *, orcid_only: bool = False, kw_key: Callable[[str], str]) -> Finding | None:
    """A finding on ``doc`` when its ``term`` disagrees with ``ref``'s, by the rule for that term and pair.

    With ``orcid_only``, authors compare by ORCID alone, for people whose names match. Keywords
    compare by ``kw_key`` (:func:`keyword_key`).
    """
    a, b = ref.record[term], doc.record[term]
    both_citation = ref.is_citation and doc.is_citation
    if term in _KEY:
        equal = a == b or _KEY[term](a) == _KEY[term](b)  # equal text needs no parsing (packaging costs 2.5 ms)
    elif term in PEOPLE:
        equal = _same_people(ref, doc, term, names=not orcid_only)
        if not equal:
            shown_a, shown_b = _show_people(a), _show_people(b)
            if shown_a == shown_b:
                shown_a, shown_b = _show_people(a, parts=True), _show_people(b, parts=True)
            a, b = shown_a, shown_b
    elif term == "keywords":
        kw_key = cargo_keyword_key(kw_key, ref, doc)
        return _keywords_differ(ref, doc, kw_key) if both_citation else _keywords_subset(ref, doc, kw_key)
    else:  # name, description, datePublished: only citation files have a release date
        if not both_citation:
            return None  # a manifest name is a package id, a description a one-line summary
        equal = a == b
    if equal:
        return None
    return Finding(doc.path, term, MISMATCH[term], f"{_show(b)}, {ref.path} has {_show(a)}")


_KEY = {
    "version": codecs.version_key,
    "license": codecs.license_key,
    "identifier": codecs.doi_key,
    "swhid": codecs.swhid_key,
    "codeRepository": codecs.repo_key,
}


def keyword_key(config: Config) -> Callable[[str], str]:
    """What keywords compare by: as names do, or with only the spacing collapsed when case-sensitive.

    With ``keywords-ignore-separators``, hyphens and underscores count as spaces too.
    """
    key = codecs.clean if config.keywords_case_sensitive else codecs.name_key
    return _ignore_separators(key) if config.keywords_ignore_separators else key


def cargo_keyword_key(key: Callable[[str], str], *docs: Doc) -> Callable[[str], str]:
    """``key``, ignoring separators when one of ``docs`` is a Cargo.toml: crates.io refuses a keyword with a space."""
    return _ignore_separators(key) if any(d.format == "cargo" for d in docs) else key


def _ignore_separators(key: Callable[[str], str]) -> Callable[[str], str]:
    return lambda k: key(codecs.spaced(k))


def near_misses(others: Iterable[str], key: Callable[[str], str]) -> Callable[[str], str | None]:
    """For a keyword, the first of ``others`` it matches with separators read as spaces.

    That is the keyword itself when it is among ``others``, so callers skip a near miss already present.
    The keys of ``others`` are made once here, not once per keyword: a long list would take quadratic time.
    """
    spaced: dict[str, str] = {}
    for other in others:
        spaced.setdefault(key(codecs.spaced(other)), other)
    return lambda keyword: spaced.get(key(codecs.spaced(keyword)))


def _keywords_differ(ref: Doc, doc: Doc, key: Callable[[str], str]) -> Finding | None:
    """Between citation files: the keywords ``doc`` lacks, those it has beyond ``ref``'s, and the near misses."""
    a, b = ref.record["keywords"], doc.record["keywords"]
    a_keys, b_keys = set(map(key, a)), set(map(key, b))
    near_miss = near_misses(a, key)
    pairs = {k: near for k in b if (near := near_miss(k)) and key(near) not in b_keys}
    missing = [k for k in a if key(k) not in b_keys and k not in pairs.values()]
    extra = [k for k in b if key(k) not in a_keys and k not in pairs]
    parts = [f"missing {', '.join(missing)}"] if missing else []
    parts += [f"extra {', '.join(extra)}"] if extra else []
    parts += [f"{k!r} differs from {near!r} only in separators" for k, near in pairs.items()]
    if not parts:
        return None
    return Finding(doc.path, "keywords", "keywords-mismatch", f"{'; '.join(parts)} (compared with {ref.path})")


def _keywords_subset(ref: Doc, doc: Doc, key: Callable[[str], str]) -> Finding | None:
    """A manifest's keywords must all be in the citation file's, whichever is the source."""
    if not ref.is_citation and not doc.is_citation:
        return None  # no rule between two manifests
    manifest, citation = (ref, doc) if doc.is_citation else (doc, ref)
    known = set(map(key, citation.record["keywords"]))
    extra = [k for k in manifest.record["keywords"] if key(k) not in known]
    if not extra:
        return None
    near_miss = near_misses(citation.record["keywords"], key)
    words = [
        f"{k} ({citation.path} has {near!r}: differs only in separators)" if (near := near_miss(k)) else k
        for k in extra
    ]
    detail = f"{', '.join(words)}: in {manifest.path}, not in {citation.path}"
    return Finding(doc.path, "keywords", "keywords-not-subset", detail)


def _same_people(ref: Doc, doc: Doc, term: str, *, names: bool) -> bool:
    """Same names in the same order, ORCIDs equal where both have one. npm's one author is the first.

    Without ``names``, only the ORCIDs of people at the same place with the same name count.
    """
    a: tuple[Person, ...] = ref.record[term]
    b: tuple[Person, ...] = doc.record[term]
    if term == "author" and ONE_AUTHOR & {ref.format, doc.format}:
        a, b = a[:1], b[:1]
    if names and len(a) != len(b):
        return False
    for p, q in zip(a, b, strict=False):
        named = same_name(p, q)
        if names and not named:
            return False
        if named and p.orcid and q.orcid and p.orcid != q.orcid:
            return False
    return True


def _show_people(people: tuple[Person, ...], *, parts: bool = False) -> str:
    """Each display name, with any parts needed to explain a mismatch."""
    shown = []
    for p in people:
        name = p.name or "?"
        detail = []
        given = codecs.name_key(p.given or "").split()
        if given and (parts or codecs.name_key(name).split()[: len(given)] != given):
            detail.append(f"given name {p.given}")
        if parts and p.family:
            detail.append(f"family name {p.family}")
        if detail:
            name += " (" + ", ".join(detail) + ")"
        if p.orcid:
            name += f" ({p.orcid})"
        shown.append(name)
    return "; ".join(shown)


def _show(value: object) -> str:
    text = str(value)
    return repr(text if len(text) <= 80 else text[:77] + "...")
