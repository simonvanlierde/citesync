"""Measure API replies in-process, without network I/O."""

import argparse
import asyncio
import hashlib
import json
import platform
import statistics
import subprocess
import sys
import time
import tracemalloc
from base64 import b64encode
from collections.abc import Iterator
from importlib.resources import files as resource_files
from pathlib import Path
from urllib.parse import urlencode

from lint_api import BASE, POST_NAME, Reply, Upstream, handle, request_bytes, warm

_SAMPLES = 60
_CFF_SIZES = {f"cff-{count}": count for count in (1, 20, 100)}
_LINT_FILENAMES = dict.fromkeys(_CFF_SIZES, "CITATION.cff") | {"pyproject": "pyproject.toml"}


def _json(data: dict) -> bytes:
    return json.dumps(data, separators=(",", ":")).encode()


def records() -> Iterator[tuple[str, bytes]]:
    """CodeMeta at three sizes, CFF at three sizes, and a Python manifest."""
    core = {"@context": "https://w3id.org/codemeta/4.0", "name": "Example Toolkit"}
    person = {
        "@type": "Person",
        "name": "Josiah Carberry",
        "givenName": "Josiah",
        "familyName": "Carberry",
        "affiliation": {"@type": "Organization", "name": "Carberry Institute"},
    }
    catalogue = {
        **core,
        "@context": {"@vocab": "https://schema.org/"},
        "author": {"@list": [person]},
        "description": "Example software metadata. " * 1200,
        "offers": {"@type": "Offer", "price": 0},
        "keywords": ["catalogue", "metadata"],
    }
    dense = {**core, "author": [{**person, "name": f"Example Contributor {i}"} for i in range(500)]}
    for name, record in (("small", core), ("catalogue", catalogue), ("dense-authors", dense)):
        yield name, _json(record)

    header = "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: Example Toolkit\nauthors:\n"
    for name, count in _CFF_SIZES.items():
        authors = "".join(
            f"  - family-names: Contributor {i}\n    given-names: Example\n    affiliation: Example Institute\n"
            for i in range(count)
        )
        yield name, (header + authors).encode()
    yield "pyproject", b'[project]\nname = "example-toolkit"\nversion = "1.0.0"\n'


def _citation_replay(*, abstract_size: int = 0) -> bytes:
    identifier = "10.12345/Example"
    response = _json(
        {
            "message": {
                "DOI": identifier,
                "title": ["Lens calibration"],
                "type": "journal-article",
                **({"abstract": "x" * abstract_size} if abstract_size else {}),
            }
        }
    )
    mapping = (resource_files("citesync") / "mapping-local.json").read_bytes()
    manifest = {
        "schema_version": 1,
        "mapping_sha256": hashlib.sha256(mapping).hexdigest(),
        "responses": [
            {
                "provider": "crossref",
                "url": "https://api.crossref.org/works/10.12345%2FExample",
                "status": 200,
                "retrieved_at": "2026-01-01T00:00:00+00:00",
                "sha256": hashlib.sha256(response).hexdigest(),
                "file": "response-1.bin",
            }
        ],
    }
    replay = {"manifest": manifest, "files": {"response-1.bin": b64encode(response).decode()}}
    return _json({"identifier": identifier, "format": "csl-json", "replay": replay})


def workloads() -> Iterator[tuple[str, str, bytes | None]]:
    """Use the same inputs a caller sends to the API."""
    for name, body in records():
        yield "lint", name, body
    form = {"title": "Example Toolkit", "authors": [{"given": "Josiah", "family": "Carberry"}]}
    package = '{"name":"example-toolkit","version":"1.0.0","author":"Carberry Josiah"}'
    corrections = [{"given": "Josiah", "family": "Carberry"}]
    yield "generate", "details-archive", _json({"details": form, "archive": True})
    yield "generate", "review-author", _json({"filename": "package.json", "text": package, "names": corrections})
    cff = "cff-version: 1.2.0\nmessage: Please cite this software.\ntitle: Example Toolkit\nversion: 1.0.0\n"
    codemeta = '{"@context":"https://w3id.org/codemeta/3.0","name":"Earlier Toolkit","version":"0.9.0"}\n'
    files = {"CITATION.cff": cff, "codemeta.json": codemeta, "package.json": package}
    yield "check", "repository-drift", _json({"files": files})
    yield "write", "preview-diff", _json({"files": files})
    yield "init", "from-manifest", _json({"files": {"package.json": package}})
    yield "export", "csl-json", _json({"files": files, "format": "csl-json"})
    yield "config", "effective-repository-config", _json({"files": files | {"citesync.toml": "manifests = []\n"}})
    yield "validate", "metadata-batch", _json({"files": files})
    yield "lookup", "mapping-field", _json({"query": "author"})
    yield "explain", "rule-details", _json({"rule": "name-mismatch"})
    yield "cite", "crossref-replay", _citation_replay()
    yield "rules", "rules", None
    yield "openapi.json", "openapi", None
    dense = next(body.decode() for name, body in records() if name == "dense-authors")
    dense_files = files | {"codemeta.json": dense}
    yield "check", "dense-authors", _json({"files": dense_files})
    yield "write", "dense-authors", _json({"files": dense_files})
    yield "validate", "dense-authors", _json({"files": dense_files})
    yield "generate", "large-codemeta", _json({"filename": "codemeta.json", "text": dense, "archive": True})
    yield "cite", "large-crossref-replay", _citation_replay(abstract_size=3_000_000)


async def _allow() -> bool:
    return True


async def _no_fetch(url: str) -> Upstream:
    msg = f"benchmark unexpectedly fetched {url}"
    raise AssertionError(msg)


async def _request(route: str, name: str, body: bytes | None) -> Reply:
    async def read_body() -> bytes | None:
        return body

    method = "GET" if body is None else "POST"
    url = f"{BASE}/{route}"
    media = "application/json"
    if route == "lint" and (filename := _LINT_FILENAMES.get(name)):
        url += "?" + urlencode({"filename": filename})
        media = "text/plain"
    headers = {"content-type": media, "content-length": str(len(body))} if body is not None else {}
    reply = await handle(method, url, headers, read_body=read_body, fetch_one=_no_fetch, allow=_allow)
    if reply.status != 200:
        msg = f"{method} {url} ({name}) failed with HTTP {reply.status}: {reply.body}"
        raise ValueError(msg)
    return reply


def _verify(route: str, name: str, body: bytes | None, reply: Reply) -> None:
    if body is not None and len(body) > request_bytes(f"{BASE}/{route}"):
        msg = f"{name}: request exceeds the API body limit"
        raise ValueError(msg)
    if route == "lint":
        summary = json.loads(reply.body).get("summary")
        expected = {"files": 1, "errors": 0, "warnings": 2 if name == "catalogue" else 0, "info": 0}
        if summary != expected:
            msg = f"{name}: unexpected lint summary {summary}"
            raise ValueError(msg)


def _metrics(route: str, name: str, body: bytes | None, samples: list[int], *, cold: bool) -> dict[str, object]:
    return {
        "route": route,
        "method": "GET" if body is None else "POST",
        "case": name,
        "phase": "cold-after-warmup" if cold else "warm",
        **({"filename": _LINT_FILENAMES.get(name, POST_NAME)} if route == "lint" else {}),
        "body_bytes": len(body) if body is not None else 0,
        "samples": len(samples),
        "cpu_p50_ms": round(statistics.median(samples) / 1e6, 3),
        "cpu_p95_ms": round(statistics.quantiles(samples, n=20, method="inclusive")[18] / 1e6, 3),
        "python": platform.python_version(),
        "machine": platform.machine(),
    }


async def measure(route: str, name: str, body: bytes | None, count: int) -> dict[str, object]:
    """Report warm CPU quantiles and a separately measured peak of traced Python allocations."""
    _verify(route, name, body, await _request(route, name, body))
    samples = []
    for _ in range(count):
        start = time.process_time_ns()
        await _request(route, name, body)
        samples.append(time.process_time_ns() - start)
    # Tracing allocations changes CPU time, so use a separate invocation.
    tracemalloc.start()
    await _request(route, name, body)
    _, peak = tracemalloc.get_traced_memory()
    tracemalloc.stop()
    return _metrics(route, name, body, samples, cold=False) | {"peak_traced_bytes": peak}


async def _first_request(route: str, name: str, body: bytes | None) -> int:
    warm()
    start = time.process_time_ns()
    reply = await _request(route, name, body)
    elapsed = time.process_time_ns() - start
    _verify(route, name, body, reply)
    return elapsed


async def _warm(cases: list[tuple[str, str, bytes | None]], count: int) -> None:
    warm()
    for route, name, body in cases:
        print(json.dumps(await measure(route, name, body, count)), flush=True)


async def _profile(route: str, name: str, body: bytes | None, output: Path) -> None:
    from pyinstrument import Profiler  # noqa: PLC0415 - not needed for timings

    warm()
    _verify(route, name, body, await _request(route, name, body))
    with Profiler() as profiler:
        for _ in range(150):
            await _request(route, name, body)
    output.write_text(profiler.output_html(), encoding="utf-8")  # noqa: ASYNC240 - writes once after sampling


def _cold(cases: list[tuple[str, str, bytes | None]], count: int) -> None:
    script = str(Path(__file__).resolve())
    for route, name, body in cases:
        command = [sys.executable, script, "--cold-sample", route, name]
        samples = [int(subprocess.check_output(command)) for _ in range(count)]  # noqa: S603 - local harness
        print(json.dumps(_metrics(route, name, body, samples, cold=True)), flush=True)


def main() -> None:
    """Compare warm requests with a first request in a fresh interpreter after Worker warmup."""
    cases = list(workloads())
    choices = {f"{route}/{name}": (route, name, body) for route, name, body in cases}
    for case in cases:
        choices.setdefault(case[1], case)
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "case", nargs="?", choices=tuple(choices), help="time one case (use route/case to disambiguate)"
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--cold", action="store_true", help="time the first request after Worker warmup in fresh processes"
    )
    mode.add_argument("--body", action="store_true", help="write the selected case's raw request body")
    mode.add_argument("--profile", type=Path, metavar="HTML", help="profile the selected case into an HTML file")
    parser.add_argument("--samples", type=int, help="samples per case (default: 5 cold, 60 warm)")
    parser.add_argument("--cold-sample", nargs=2, help=argparse.SUPPRESS)
    args = parser.parse_args()
    count = args.samples if args.samples is not None else (5 if args.cold else _SAMPLES)
    if count < 2:
        parser.error("--samples must be at least 2")
    if args.cold_sample:
        print(asyncio.run(_first_request(*choices["/".join(args.cold_sample)])))
        return
    if (args.body or args.profile) and args.case is None:
        parser.error("--body and --profile require a case")
    if args.case is not None:
        cases = [choices[args.case]]
    if args.body:
        body = cases[0][2]
        if body is None:
            parser.error("this case has no request body")
        sys.stdout.buffer.write(body)
    elif args.profile:
        asyncio.run(_profile(*cases[0], args.profile))
    elif args.cold:
        _cold(cases, count)
    else:
        asyncio.run(_warm(cases, count))


if __name__ == "__main__":
    main()
