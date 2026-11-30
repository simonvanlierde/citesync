# /// script
# requires-python = ">=3.12"
# dependencies = ["lxml>=5"]
# ///
"""Fetch the names behind real-names-v2.json from PubMed Central into .cache/ beside it.

    uv run --script conformance/names/fetch_real_names.py

The repository holds only where each name is (PMC id and author position) and a hash of it. This
script reads each article's JATS from NCBI's E-utilities (efetch, 100 articles a request), takes the
author at that position, and checks it against the hash. It exits 1 on any article it cannot read
or any name that does not match. A cache already built from the same id file is kept.
"""

import hashlib
import json
import sys
import time
import unicodedata
import urllib.parse
import urllib.request
from collections.abc import Callable
from pathlib import Path

from lxml import etree

# Paths are relative to this file, so a copy beside the id file in another repository works unchanged.
HERE = Path(__file__).resolve().parent
IDS = HERE / "real-names-v2.json"
CACHE = HERE / ".cache/real-names-v2.json"
API = "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi"
BATCH = 100
PARSER = etree.XMLParser(resolve_entities=False, no_network=True, remove_comments=True, remove_pis=True)


def text(el: etree._Element | None) -> str:
    """The element's text with whitespace runs squashed, in NFC."""
    return unicodedata.normalize("NFC", " ".join(" ".join(el.itertext()).split())) if el is not None else ""


def person(name: etree._Element, text: Callable = text) -> dict:
    return {
        "given": text(name.find("given-names")),
        "family": text(name.find("surname")),
        "name_style": name.get("name-style", "western"),
        "prefix": text(name.find("prefix")),
        "suffix": text(name.find("suffix")),
    }


def article_authors(article: etree._Element, text: Callable = text) -> list[dict | None]:
    """Each author of an <article>, in order: the western name first, then other scripts and orders.

    The selection is the census's (census.jats.parse_element), so positions match its database.
    A consortium or a name without a surname is None. `text` reads an element's text: the census's
    reader also repairs the mojibake some bulk files hold ("RÃ¼bben"), which PubMed Central's copy does not.
    """
    contribs = [
        c
        for group in article.findall("front/article-meta/contrib-group")
        if group.get("content-type", "author") in {"author", "authors"}
        for c in group.findall("contrib")
        if c.get("contrib-type", "author") == "author"
    ]
    authors = []
    for contrib in contribs:
        found = contrib.find("name")
        names = [person(n, text) for n in ([found] if found is not None else contrib.findall("name-alternatives/name"))]
        names.sort(key=lambda p: p["name_style"] != "western")
        authors.append({**names[0], "alternatives": names[1:]} if names and names[0]["family"] else None)
    return authors


def ids_digest(ids: dict) -> str:
    """SHA-256 of the id file's content, so a reformatted file keeps its cache."""
    return hashlib.sha256(json.dumps(ids, sort_keys=True).encode()).hexdigest()


def name_hash(author: dict) -> str:
    """First 16 hex digits of the SHA-256 of the author's name fields, to check a fetched name."""
    return hashlib.sha256(json.dumps(author, ensure_ascii=False, sort_keys=True).encode()).hexdigest()[:16]


def fetch(pmcids: list[str]) -> dict[str, etree._Element]:
    """The <article> of each PMC id, from one efetch request."""
    body = urllib.parse.urlencode({"db": "pmc", "id": ",".join(p.removeprefix("PMC") for p in pmcids)}).encode()
    for attempt in range(4):
        try:
            with urllib.request.urlopen(API, body, timeout=300) as response:
                root = etree.fromstring(response.read(), PARSER)
            break
        except OSError:  # URLError and TimeoutError are both OSErrors
            if attempt == 3:
                raise
            time.sleep(2**attempt)
    articles = {}
    for article in root.iter("article"):
        ids = {i.get("pub-id-type"): (i.text or "").strip() for i in article.iterfind("front/article-meta/article-id")}
        articles[ids.get("pmcid") or f"PMC{ids.get('pmc', '')}"] = article
    return articles


def main() -> None:
    ids = json.loads(IDS.read_text(encoding="utf-8"))
    ids_sha256 = ids_digest(ids)
    if CACHE.exists() and json.loads(CACHE.read_text(encoding="utf-8")).get("ids_sha256") == ids_sha256:
        print(f"{CACHE} is up to date")
        return
    wanted = sorted({row["id"].split("/")[0] for row in ids["names"]})
    authors = {}
    for start in range(0, len(wanted), BATCH):
        articles = fetch(wanted[start : start + BATCH])
        authors |= {pmcid: article_authors(article) for pmcid, article in articles.items()}
        time.sleep(0.4)  # NCBI allows 3 requests a second without an API key
    names, wrong = [], []
    for row in ids["names"]:
        pmcid, position = row["id"].split("/")
        found = authors.get(pmcid, [])
        author = found[int(position)] if int(position) < len(found) else None
        if author is None or name_hash(author) != row["name_sha256"]:
            wrong.append(row["id"])
        else:
            names.append({**{k: v for k, v in row.items() if k != "name_sha256"}, **author})
    if wrong:
        sys.exit(f"{len(wrong)} names differ from their hash, or the article is gone: {', '.join(wrong)}")
    CACHE.parent.mkdir(parents=True, exist_ok=True)
    doc = {"ids_sha256": ids_sha256, "names": names}
    CACHE.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"{len(names)} names from {len(wanted)} articles in {CACHE}")


if __name__ == "__main__":
    main()
