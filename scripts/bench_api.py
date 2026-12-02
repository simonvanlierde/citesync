"""Measure the in-process CPU path for one HTTP lint reply, without network I/O."""

import json
import platform
import statistics
import time
import tracemalloc
from collections.abc import Iterator

from lint_api import MAX_BYTES, POST_NAME, lint_reply, warm_lint

_SAMPLES = 60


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
        yield name, json.dumps(record, separators=(",", ":")).encode()


def measure(name: str, body: bytes) -> dict[str, object]:
    """Report warm CPU quantiles and a separately measured peak of traced Python allocations."""
    if len(body) > MAX_BYTES or lint_reply(body, POST_NAME).status != 200:
        msg = f"{name} does not produce a lint report within the API limit"
        raise ValueError(msg)
    samples = []
    for _ in range(_SAMPLES):
        start = time.process_time_ns()
        lint_reply(body, POST_NAME)
        samples.append(time.process_time_ns() - start)
    # Tracing allocations changes CPU time, so use a separate invocation.
    tracemalloc.start()
    lint_reply(body, POST_NAME)
    _, peak = tracemalloc.get_traced_memory()
    tracemalloc.stop()
    return {
        "case": name,
        "body_bytes": len(body),
        "samples": len(samples),
        "cpu_p50_ms": round(statistics.median(samples) / 1e6, 3),
        "cpu_p95_ms": round(statistics.quantiles(samples, n=20, method="inclusive")[18] / 1e6, 3),
        "peak_traced_bytes": peak,
        "python": platform.python_version(),
        "machine": platform.machine(),
    }


if __name__ == "__main__":
    warm_lint()
    for case_name, payload in records():
        print(json.dumps(measure(case_name, payload)))
