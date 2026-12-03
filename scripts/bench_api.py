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

from lint_api import BASE, Reply, Upstream, handle, warm

_SAMPLES = 60


def _json(data: dict) -> bytes:
    return json.dumps(data, separators=(",", ":")).encode()


def records() -> Iterator[tuple[str, bytes]]:
    """Deterministic small, catalogue-shaped and dense CodeMeta workloads."""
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
    headers = {"content-type": "application/json", "content-length": str(len(body))} if body is not None else {}
    reply = await handle(method, url, headers, read_body=read_body, fetch_one=_no_fetch, allow=_allow)
    if reply.status != 200:
        msg = f"{method} {url} ({name}) failed with HTTP {reply.status}: {reply.body}"
        raise ValueError(msg)
    return reply


def _metrics(route: str, name: str, body: bytes | None, samples: list[int], *, cold: bool) -> dict[str, object]:
    return {
        "route": route,
        "method": "GET" if body is None else "POST",
        "case": name,
        "phase": "cold-after-warmup" if cold else "warm",
        "body_bytes": len(body) if body is not None else 0,
        "samples": len(samples),
        "cpu_p50_ms": round(statistics.median(samples) / 1e6, 3),
        "cpu_p95_ms": round(statistics.quantiles(samples, n=20, method="inclusive")[18] / 1e6, 3),
        "python": platform.python_version(),
        "machine": platform.machine(),
    }


async def measure(route: str, name: str, body: bytes | None, count: int) -> dict[str, object]:
    """Report warm CPU quantiles and a separately measured peak of traced Python allocations."""
    await _request(route, name, body)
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
    await _request(route, name, body)
    return time.process_time_ns() - start


async def _warm(count: int) -> None:
    warm()
    for route, name, body in workloads():
        print(json.dumps(await measure(route, name, body, count)), flush=True)


def main() -> None:
    """Compare warm requests with a first request in a fresh interpreter after Worker warmup."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--cold", action="store_true", help="time the first request after Worker warmup in fresh processes"
    )
    parser.add_argument("--samples", type=int, help="samples per case (default: 5 cold, 60 warm)")
    parser.add_argument("--cold-sample", nargs=2, help=argparse.SUPPRESS)
    args = parser.parse_args()
    count = args.samples if args.samples is not None else (5 if args.cold else _SAMPLES)
    if count < 2:
        parser.error("--samples must be at least 2")
    if args.cold_sample:
        route, name, body = next(item for item in workloads() if list(item[:2]) == args.cold_sample)
        print(asyncio.run(_first_request(route, name, body)))
    elif args.cold:
        script = str(Path(__file__).resolve())
        for route, name, body in workloads():
            command = [sys.executable, script, "--cold-sample", route, name]
            samples = [int(subprocess.check_output(command)) for _ in range(count)]  # noqa: S603 - local harness
            print(json.dumps(_metrics(route, name, body, samples, cold=True)), flush=True)
    else:
        asyncio.run(_warm(count))


if __name__ == "__main__":
    main()
