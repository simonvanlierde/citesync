"""Measure API replies in-process, without network I/O."""

import asyncio
import hashlib
import json
import platform
import statistics
import time
import tracemalloc
from base64 import b64encode
from collections.abc import Iterator
from importlib.resources import files as resource_files

from lint_api import BASE, Reply, Upstream, handle, warm_lint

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


def _citation_replay() -> bytes:
    identifier = "10.12345/Example"
    response = _json({"message": {"DOI": identifier, "title": ["Lens calibration"], "type": "journal-article"}})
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


async def _allow() -> bool:
    return True


async def _no_fetch(url: str) -> Upstream:
    msg = f"benchmark unexpectedly fetched {url}"
    raise AssertionError(msg)


async def measure(route: str, name: str, body: bytes | None) -> dict[str, object]:
    """Report warm CPU quantiles and a separately measured peak of traced Python allocations."""

    async def read_body() -> bytes | None:
        return body

    method = "GET" if body is None else "POST"
    url = f"{BASE}/{route}"
    size = len(body) if body is not None else 0
    headers = {"content-type": "application/json", "content-length": str(size)} if body is not None else {}

    async def request() -> Reply:
        return await handle(method, url, headers, read_body=read_body, fetch_one=_no_fetch, allow=_allow)

    reply = await request()
    if reply.status != 200:
        msg = f"{method} {url} ({name}) failed with HTTP {reply.status}: {reply.body}"
        raise ValueError(msg)
    samples = []
    for _ in range(_SAMPLES):
        start = time.process_time_ns()
        await request()
        samples.append(time.process_time_ns() - start)
    # Tracing allocations changes CPU time, so use a separate invocation.
    tracemalloc.start()
    await request()
    _, peak = tracemalloc.get_traced_memory()
    tracemalloc.stop()
    return {
        "route": route,
        "method": method,
        "case": name,
        "body_bytes": size,
        "samples": len(samples),
        "cpu_p50_ms": round(statistics.median(samples) / 1e6, 3),
        "cpu_p95_ms": round(statistics.quantiles(samples, n=20, method="inclusive")[18] / 1e6, 3),
        "peak_traced_bytes": peak,
        "python": platform.python_version(),
        "machine": platform.machine(),
    }


async def main() -> None:
    """Run each workload in one event loop, outside the timed samples."""
    warm_lint()
    for route, name, body in workloads():
        print(json.dumps(await measure(route, name, body)))


if __name__ == "__main__":
    asyncio.run(main())
