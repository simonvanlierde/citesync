"""How a value is spelled in each format, as opposed to where it sits (the mapping's job).

Each codec has ``decode``, from what a file holds to the normalised value, and
``encode``, from the normalised value to one of the spellings a format uses.
``key`` gives what two normalised values are compared by.
"""

import json
import re
import unicodedata
from functools import cache
from pathlib import Path
from typing import TYPE_CHECKING

from citesync.errors import CannotWrite

if TYPE_CHECKING:
    from collections.abc import Callable

    from packaging.version import Version

_SPDX_URL = re.compile(r"^https?://spdx\.org/licenses/(?P<id>[^/]+?)(?:\.html|\.json)?/?$", re.IGNORECASE)
_ORCID_URL = re.compile(r"^(?:https?://)?(?:www\.)?orcid\.org/", re.IGNORECASE)
_LEADING_SLASHES_AND_SPACE = re.compile(r"^[\s/]+")
_DOI_PREFIX = re.compile(r"^(?:https?://(?:dx\.)?doi\.org/|doi:\s*)", re.IGNORECASE)
_DOI = re.compile(r"^10\.\d+/\S+$")
_SWHID = re.compile(r"^swh:1:(?:cnt|dir|rev|rel|snp):[0-9a-fA-F]{40}(?:;[^;\s]+)*$")
_NPM_HOSTS = {"github": "github.com", "gitlab": "gitlab.com", "bitbucket": "bitbucket.org"}
_NPM_SHORTHAND = re.compile(r"^(?P<host>github|gitlab|bitbucket):(?P<path>[\w.-]+/[\w.-]+)$")
_SSH_HOST = r"(?:\[[^/\[\]]+\]|[^:/\[\]]+)"
_SSH = re.compile(
    rf"^(?:ssh://git@(?P<host>{_SSH_HOST})(?::[0-9]+/|[:/])|git@(?P<scp_host>{_SSH_HOST})[:/])(?P<path>.+)$"
)
# What follows the repository on a forge's web pages: a branch, tag, file or GitLab's /-/ pages.
_OWNER_REPO_TAIL = r"^(/[^/]+/[^/]+)/{}(?:/.*)?$"
_REF_TAIL = {
    "github.com": re.compile(_OWNER_REPO_TAIL.format("(?:tree|blob)")),
    "gitlab.com": re.compile(r"^(/.+?)/-(?:/.*)?$"),  # groups nest, so the repository is everything before /-/
    "codeberg.org": re.compile(_OWNER_REPO_TAIL.format("src")),
    "gitea.com": re.compile(_OWNER_REPO_TAIL.format("src")),
    "bitbucket.org": re.compile(_OWNER_REPO_TAIL.format("src")),
}
# Possessive, so a long run of spaces has one way to match, not one per split; clean() drops the trailing ones.
_CONTACT = re.compile(r"^(?P<name>[^<(]*+)(?:<[^>]*>)?\s*(?:\([^)]*\))?$")
_ISO_DATE = re.compile(r"^\d{4}-\d{2}-\d{2}(?:$|T)")
_SEMVER_TAG = {"a": "alpha", "b": "beta", "rc": "rc"}


def clean(text: str) -> str:
    """Whitespace collapsed to single spaces, and none at either end."""
    return " ".join(text.split())


def spaced(text: str) -> str:
    """Hyphens and underscores read as spaces, so ``big-data``, ``big_data`` and ``big data`` are one word."""
    return clean(text.replace("-", " ").replace("_", " "))


# Licence: an SPDX id, an SPDX URL, or Zenodo's lowercase id.
_LICENSE_OR = re.compile(r"\s+or\s+", re.IGNORECASE)
_LICENSE_URLS = ("http://", "https://", "ftp://", "sftp://")


def license_decode(raw: object) -> str | None:
    """The SPDX id in a licence field; PEP 621's legacy ``{text = ...}`` table gives its text.

    A list (CFF, codemeta) reads as the SPDX expression ``A OR B``, in the order given. Only its strings
    count: a nested list is never followed, since YAML aliases can make one hold billions of items.
    """
    if isinstance(raw, list):
        ids = [i for i in (license_decode(item) for item in raw if isinstance(item, str)) if i]
        return " OR ".join(ids) or None
    if isinstance(raw, dict):
        raw = raw.get("text")  # a {file = ...} table names a file, not a licence
    if not isinstance(raw, str) or not raw.strip() or raw.strip().startswith("#"):
        return None  # a JSON-LD local id, such as an RO-Crate's #license, names an entity, not a licence
    raw = raw.strip()
    match = _SPDX_URL.match(raw)
    return match["id"] if match else raw


def license_encode(spdx: str, form: str) -> str:
    """``spdx`` as ``"spdx"`` (the id), ``"spdx-url"`` or ``"zenodo"`` (lowercase id: Zenodo's vocabulary)."""
    return {"spdx": spdx, "spdx-url": f"https://spdx.org/licenses/{spdx}", "zenodo": spdx.lower()}[form]


def license_choices(spdx: str) -> list[str]:
    """The alternatives in an OR-only expression, without grouping parentheses."""
    parts = _LICENSE_OR.split(spdx)
    if len(parts) == 1 and spdx.lower().startswith(_LICENSE_URLS):
        return parts
    choices = []
    for part in parts:
        item = part.lstrip(" (\t\r\n").rstrip()
        # A URL can have balanced parentheses in its path.
        for _ in range(item.count(")") - item.count("(")):
            if not item.endswith(")"):
                break
            item = item[:-1].rstrip()
        choices.append(item)
    return choices


def license_key(spdx: str) -> str:
    """Compare case-insensitively and ignore choice order in OR-only expressions.

    Non-SPDX URLs compare as written, since their paths can be case-sensitive.
    """
    grouped = {"and", "with"} & set(spdx.casefold().split())
    items = _LICENSE_OR.split(spdx) if grouped else license_choices(spdx)
    keys = [item if item.lower().startswith(_LICENSE_URLS) else item.casefold() for item in items]
    return " or ".join(keys if grouped else sorted(keys))


# ORCID: a URL or a bare iD.


def orcid_decode(raw: object) -> str | None:
    """The bare iD (``0000-0002-1825-0097``), with a final ``x`` upper-cased."""
    if not isinstance(raw, str) or not raw.strip():
        return None
    bare = _strip_slashes(_ORCID_URL.sub("", raw.strip()))
    return bare.upper() or None


def _strip_slashes(text: str) -> str:
    r"""``text`` without slashes or whitespace at either end: ``"/\r0"`` is ``"0"``, as decoding it again gives.

    The end is stripped as the reversed text's start, as searching for ``[\s/]+$`` is quadratic in a run of spaces.
    """
    text = _LEADING_SLASHES_AND_SPACE.sub("", text)
    return _LEADING_SLASHES_AND_SPACE.sub("", text[::-1])[::-1]


def orcid_encode(orcid: str, form: str) -> str:
    """``orcid`` as ``"url"`` (CFF, codemeta ``@id``) or ``"bare"`` (Zenodo)."""
    return {"url": f"https://orcid.org/{orcid}", "bare": orcid}[form]


# DOI: bare, a doi.org URL or a doi: prefix.


def doi_decode(raw: object) -> str | None:
    """The bare DOI (``10.5281/zenodo.1234567``), or None for a value that isn't one.

    codemeta's ``identifier`` may be any URL, a schema.org PropertyValue or a list: the first DOI
    in it counts. A PropertyValue holds a DOI in its ``value`` or ``url`` (``propertyID`` ``DOI``);
    any other, such as a SWHID or ROR id, is ignored. A list is read one level deep, as :func:`license_decode` is.
    """
    return _first(raw, _doi)


def _first(raw: object, decode: "Callable[[object], str | None]") -> str | None:
    """The first value ``decode`` accepts in a string, a PropertyValue's ``value`` or ``url``, or a list of those."""
    if isinstance(raw, list):
        return next(filter(None, (_first(item, decode) for item in raw if isinstance(item, (str, dict)))), None)
    if isinstance(raw, dict):
        return next(filter(None, (decode(raw.get(key)) for key in ("value", "url"))), None)
    return decode(raw)


def _doi(raw: object) -> str | None:
    if not isinstance(raw, str):
        return None
    text = raw.strip()
    prefix = _DOI_PREFIX.match(text)
    doi = text[prefix.end() :] if prefix else text
    if prefix and prefix[0].endswith("/"):
        from urllib.parse import unquote  # noqa: PLC0415 - only when reading a DOI URL

        doi = unquote(doi.partition("#")[0].partition("?")[0])
    return doi if _DOI.match(doi) else None


# SWHID: the Software Heritage identifier, swh:1:<type>:<hash>, with optional ;qualifiers.


def swhid_decode(raw: object) -> str | None:
    """The SWHID, or None for a value that isn't one; codemeta's ``identifier`` is read as for a DOI."""
    return _first(raw, _swhid)


def _swhid(raw: object) -> str | None:
    return raw.strip() if isinstance(raw, str) and _SWHID.match(raw.strip()) else None


def swhid_key(swhid: str) -> str:
    """The core, ``swh:1:<type>:<hash>`` with the hash lowercased: the qualifiers after ``;`` don't compare.

    CFF 1.2.0 takes no qualifiers, so a qualified SWHID elsewhere must still agree with its core there.
    """
    return swhid.partition(";")[0].lower()


def swhid_encode(swhid: str) -> str:
    """``swhid`` with its hash lowercased, as Zenodo requires, and its qualifiers kept."""
    core, sep, qualifiers = swhid.partition(";")
    return core.lower() + sep + qualifiers


def doi_encode(doi: str, form: str) -> str:
    """``doi`` as ``"bare"`` (CFF, Zenodo) or ``"url"`` (codemeta ``identifier``)."""
    if form == "url":
        from urllib.parse import quote  # noqa: PLC0415 - only when writing a DOI URL

        return f"https://doi.org/{quote(doi, safe="/:;()[]<>@!$&'*+,=")}"
    return {"bare": doi}[form]


def doi_key(doi: str) -> str:
    """DOIs are case-insensitive."""
    return doi.casefold()


# Repository URL: strip git+, .git and a trailing slash.


def repo_decode(raw: object) -> str | None:
    """The repository URL without ``git+``, ``.git`` or a trailing slash.

    npm's shorthands (``github:o/r``) and SSH remotes (``git@github.com:o/r.git``, ``ssh://git@host:2222/o/r``)
    expand to the https URL, without a port.
    """
    if not isinstance(raw, str) or not raw.strip():
        return None
    url = raw.strip().removeprefix("git+")
    if match := _NPM_SHORTHAND.match(url):
        url = f"https://{_NPM_HOSTS[match['host']]}/{match['path']}"
    elif match := _SSH.match(url):
        url = f"https://{match['host'] or match['scp_host']}/{match['path']}"
    while url.endswith(("/", ".git")):
        url = url.rstrip("/").removesuffix(".git").rstrip()  # what the suffix hid may be space
    return url or None


def repo_key(url: str) -> str:
    """The repository a URL names, as npm's hosted-git-info reads it: https, the host lowercased without ``www.``.

    No credentials, query, fragment (npm's ``#ref``), ``.git`` or trailing slash. On a known forge, a
    branch, tag or file page names its repository (``/tree/v1.0`` on GitHub, ``/-/...`` on GitLab,
    ``/src/...`` on Codeberg, Gitea and Bitbucket), and on github.com, which ignores case, the path is casefolded.
    """
    from urllib.parse import urlsplit  # noqa: PLC0415 - 1.7 ms, needed only when the URLs differ as written

    try:
        parts = urlsplit(url.strip())
    except ValueError:  # an unbalanced [ in the host
        return url.strip()
    if not parts.netloc:
        return url.strip()
    host = re.sub(r"^(?:www\.)+", "", parts.netloc.rpartition("@")[2].lower())
    path = parts.path.casefold() if host == "github.com" else parts.path
    tail, old = _REF_TAIL.get(host), None
    while path != old:  # until stable: stripping .git can expose a tail, and dropping a tail a .git
        old = path
        path = path.rstrip("/").removesuffix(".git")
        if tail and (match := tail.match(path)):
            path = match[1]
    return f"https://{host}{path}"


# Person name: given and family, Zenodo's "Family, Given", or one "Name <email> (url)" string.


@cache
def _name_parts() -> dict[str, frozenset[str]]:
    """The particle, suffix and given-name-end words of CRediT Matrix's shared name rules.

    Read on first use from the vendored corpus, pinned in tests/contracts/shared-names/SOURCE.json.
    """
    data = json.loads(Path(__file__).with_name("shared-names.json").read_text(encoding="utf-8"))
    return {kind: frozenset(words) for kind, words in data["name_parts"].items()}


def _without_marks(word: str) -> str:
    return "".join(
        char for char in unicodedata.normalize("NFD", word) if not unicodedata.category(char).startswith("M")
    )


def _is_suffix(word: str) -> bool:
    return _without_marks(word).casefold().removesuffix(".") in _name_parts()["suffixes"]


def _is_initial(word: str) -> bool:
    letters = _without_marks(word.removesuffix("."))
    return len(letters) == 1 and letters.isalpha()


def _is_particle(word: str) -> bool:
    return word.casefold().replace("\u2019", "'").replace("\u02bc", "'") in _name_parts()["particles"]


def _comma_name(text: str) -> tuple[str, str] | None:
    """(given, family) from ``"Family, Given"`` or ``"Family, Given, Jr."``, else None."""
    parts = [clean(part) for part in text.split(",")]
    if len(parts) == 3 and all(parts) and _is_suffix(parts[2]):
        return parts[1], f"{parts[0]} {parts[2]}"
    if len(parts) == 2 and all(parts) and not _is_suffix(parts[1]):
        return parts[1], parts[0]
    return None


# The last word of a group such as "Google Brain" or "CMS Experiment". "AI" matches only in capitals,
# so the family name Ai still splits. A group with none of these words, such as "Hugging Face", still splits, and
# no source can tell: arXiv's DataCite records call some groups Personal with a family name alone.
_GROUP_WORDS = {
    "alliance", "association", "brain", "center", "centre", "collaboration", "committee", "community", "consortium",
    "contributors", "council", "developers", "experiment", "foundation", "group", "inc", "inc.", "initiative",
    "institute", "lab", "laboratory", "labs", "llc", "ltd", "ltd.", "network", "observatory", "project",
    "research", "society", "survey", "team", "university",
}  # fmt: skip


def is_group_name(name: str) -> bool:
    """Whether a one-string name reads as a group ("The Rust Project Developers"), which is never split."""
    words = name.split()
    return bool(words) and (words[-1].casefold() in _GROUP_WORDS or words[-1] == "AI")


def split_name(name: str | None) -> tuple[str, str]:
    """The given and family names of a one-string name, given first; given is empty for one word.

    The name is given first, or family first as ``"Family, Given"``. A generational suffix stays with the family.
    A lowercase particle can start a compound family name. In an all-caps name, uppercase particles can too.
    The rule skips given-name endings and initials. `init` lists each guess for review.
    """
    text = name or ""
    if split := _comma_name(text):
        return split
    # Commas the family-first form doesn't explain ("Carberry, Jr.") separate words.
    words = text.replace(",", " ").split()
    end = len(words) - 1 if len(words) > 2 and _is_suffix(words[-1]) else len(words)
    start = max(end - 1, 0)
    lead = end - 3
    if (
        lead >= 1
        and _is_particle(words[lead])
        and (words[lead].islower() or text.isupper())
        and _without_marks(words[lead + 1]).casefold() not in _name_parts()["given_name_ends"]
        and not any(_is_initial(word) for word in words[lead + 1 : end])
    ):
        start = lead
    while start > 1 and _is_particle(words[start - 1]):
        start -= 1
    return " ".join(words[:start]), " ".join(words[start:])


def complete_name_parts(name: str, given: str | None, family: str | None) -> tuple[str | None, str | None]:
    """A person's missing given or family name, read from the whole words of ``name``.

    Words compare in NFC with case kept. When ``name`` starts with ``given``, the other words are the
    family name. When it ends with ``family``, the words before are the given name; failing that, when
    it starts with ``family`` (family first), the words after are. Otherwise the part stays missing.
    Both parts, or neither, come back unchanged.
    """
    words = unicodedata.normalize("NFC", name).split()
    if given is not None and family is None:
        part = unicodedata.normalize("NFC", given).split()
        return given, (" ".join(words[len(part) :]) or None) if words[: len(part)] == part else None
    if family is not None and given is None:
        part = unicodedata.normalize("NFC", family).split()
        n = len(part)
        if words[-n:] == part:
            return " ".join(words[:-n]) or None, family
        return (" ".join(words[n:]) or None) if words[:n] == part else None, family
    return given, family


def zenodo_name_decode(raw: object) -> tuple[str | None, str] | None:
    """(given, family) from ``"Family, Given"`` or ``"Family, Given, Jr."``.

    Without a comma, the whole string is the family name.
    """
    if not isinstance(raw, str) or not raw.strip():
        return None
    family, _, given = raw.partition(",")
    return _comma_name(raw) or (clean(given) or None, clean(family))


def zenodo_name_encode(given: str | None, family: str) -> str:
    """``"Family, Given"``, or the family name alone."""
    return f"{family}, {given}" if given else family


def contact_name_decode(raw: object) -> str | None:
    """The name in an npm or Cargo person string, ``"Name <email> (url)"``."""
    if not isinstance(raw, str):
        return None
    match = _CONTACT.match(raw.strip())
    name = clean(match["name"]) if match else clean(raw)
    return name or None


def display_name(given: str | None, family: str | None) -> str | None:
    """``"Given Family"`` from the parts a format holds."""
    name = clean(" ".join(part for part in (given, family) if part))
    return name or None


def name_key(name: str) -> str:
    """Names compare case-insensitively, with whitespace collapsed and Unicode in NFC."""
    return unicodedata.normalize("NFC", clean(name)).casefold()


# Version: equal as PEP 440 versions, so v1.2.3 = 1.2.3, 1.0 = 1.0.0 and 0.3.1-rc.1 = 0.3.1rc1.


def version_decode(raw: object) -> str | None:
    """The version as written; YAML may have read ``1.0`` as a number."""
    if raw is None or isinstance(raw, (bool, dict, list)):
        return None
    text = str(raw).strip()
    return text or None


def date_decode(raw: object) -> str | None:
    """The date as ``YYYY-MM-DD``; a time after it is dropped. Anything else is kept as written."""
    text = version_decode(raw)
    return text[:10] if text and _ISO_DATE.match(text) else text


def publisher_decode(raw: object) -> str | None:
    """A publisher's name: the text the row reads (``publisher.name`` or ``publisher``).

    The row takes an Organization's ``name`` itself. Its second alternative reads a list whole, and that
    gives the first name when every item is an Organization with one, else nothing.
    """
    if isinstance(raw, list):
        names = [version_decode(item.get("name")) if isinstance(item, dict) else None for item in raw]
        return names[0] if names and all(names) else None
    return version_decode(raw)


def version_key(version: str) -> "Version | str":
    """The parsed PEP 440 version, or for one that isn't (``unreleased``) the string itself.

    A ``Version`` never equals a ``str``, so a PEP 440 version and anything else differ.
    """
    from packaging.version import InvalidVersion, Version  # noqa: PLC0415 - 2.5 ms, needed only when versions differ

    try:
        return Version(version)
    except InvalidVersion:
        return version.strip()


def version_encode_semver(version: str) -> str:
    """``version`` in semver spelling: ``v1.2rc1`` is ``1.2.0-rc.1``, ``1.0.dev3`` is ``1.0.0-dev.3``.

    Raises:
        CannotWrite: for a version semver has no spelling for: not PEP 440, a post-release,
            an epoch, or more than three release numbers.
    """
    from packaging.version import InvalidVersion, Version  # noqa: PLC0415

    try:
        v = Version(version)
    except InvalidVersion:
        v = None
    if v is None or v.post is not None or v.epoch or len(v.release) > 3:  # semver has major.minor.patch only
        msg = f"semver has no spelling for {version}"
        raise CannotWrite(msg)
    pre = [_SEMVER_TAG[v.pre[0]], v.pre[1]] if v.pre else []
    dev = ["dev", v.dev] if v.dev is not None else []
    suffix = ".".join(map(str, pre + dev))
    release = ".".join(map(str, (*v.release, 0, 0)[:3]))
    return release + (f"-{suffix}" if suffix else "") + (f"+{v.local}" if v.local else "")
