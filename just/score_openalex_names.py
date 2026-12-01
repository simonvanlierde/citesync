# ruff: noqa: INP001, RUF001, T201
"""Score the family-name split on OpenAlex's human name gold standard, for the figure in docs/init.md.

    uv run python just/score_openalex_names.py

The gold set is 15,309 author names a large language model split into parts (MIT, lowercase ASCII). Only the
names written given name first in Latin script, with no title or credential, are what a manifest holds, so the
figures are on those. The gold set keeps a leading particle only sometimes (``da silva`` is ``silva``), so the
second figure leaves out the particles before the family name.

shortcut: CRediT Matrix's conformance/names/score.py will score this set; vendor it and keep only an adapter then.
"""

import json
import re
import unicodedata
import urllib.request
from collections import Counter
from pathlib import Path

from citesync.write import _PARTICLES, _SUFFIXES, _split_name

URL = (
    "https://raw.githubusercontent.com/ourresearch/human-name-parser-gold-standard/"
    "61fa1e3298b8d6cba66b4df481a188c751eaa85b/gold-standard.jsonl"
)
CACHE = Path(".cache/openalex-gold-standard.jsonl")
# NFKD leaves these letters whole, and the gold set spells them in ASCII.
_ASCII = str.maketrans(
    {"ø": "o", "æ": "ae", "ß": "ss", "đ": "d", "ł": "l", "œ": "oe", "þ": "th", "ı": "i", "‐": "-", "‑": "-"}
)


def fold(s: str) -> str:
    """The gold set's spelling: lowercase ASCII, no apostrophes, single spaces."""
    s = unicodedata.normalize("NFKD", s.lower().translate(_ASCII)).encode("ascii", "ignore").decode()
    return " ".join(re.sub(r"['’ʼ]", "", s).split())


def core(family: str) -> str:
    """The family name without the particles before it."""
    words = family.split()
    while len(words) > 1 and words[0] in _PARTICLES:
        words = words[1:]
    return " ".join(words)


def want(row: dict) -> str:
    """The gold family name, with a Jr. or III after it, as citesync keeps it."""
    suffix = row["suffix"] or ""
    return f"{row['last']} {suffix}" if suffix.removesuffix(".") in _SUFFIXES else row["last"] or ""


def given_first_latin(row: dict) -> bool:
    """Whether a name is written the way a manifest holds one."""
    raw = row["raw_author_name"]
    return (
        not row["author_id"].startswith("cred-")
        and not row["title"]
        and bool(row["first"])
        and "," not in raw
        and all(c in " -.'’" or unicodedata.name(c, "").startswith(("LATIN", "COMBINING", "HYPHEN")) for c in raw)
    )


def main() -> None:
    """Print the share of family names right and the misses by kind."""
    if not CACHE.exists():
        CACHE.parent.mkdir(exist_ok=True)
        urllib.request.urlretrieve(URL, CACHE)
    rows = [r for line in CACHE.read_text(encoding="utf-8").splitlines() if given_first_latin(r := json.loads(line))]
    misses: Counter[str] = Counter()
    exact = 0
    for r in rows:
        got, gold = fold(_split_name(r["raw_author_name"])[1]), want(r)
        exact += got == gold
        if core(got) != core(gold):
            first = fold(r["raw_author_name"]).split()[0]
            misses[
                "compound family name"
                if gold.endswith(" " + got)
                else "family name first"
                if core(gold) == first
                else "other"
            ] += 1
    loose = 1 - misses.total() / len(rows)
    print(f"{len(rows):,} names: {exact / len(rows):.1%} right with particles, {loose:.1%} without")
    print(f"missed without particles: {dict(misses)}")


if __name__ == "__main__":
    main()
