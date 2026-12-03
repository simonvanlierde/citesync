"""Benchmark the HTTP lint engine in-process, without network I/O."""

import argparse
import json
import platform
import statistics
import sys
import time
import tracemalloc
from dataclasses import dataclass
from pathlib import Path

from lint_api import MAX_BYTES, POST_NAME, lint_reply, warm_lint

_SAMPLES = 60


@dataclass(frozen=True)
class Case:
    """A record and the expected lint summary (errors, warnings, info)."""

    body: bytes
    filename: str = POST_NAME
    counts: tuple[int, int, int] = (0, 0, 0)

    def lint(self) -> None:
        """Run one reply through the engine."""
        lint_reply(self.body, self.filename, filename=self.filename)

    def verify(self, name: str) -> None:
        """Fail if the record no longer exercises the intended lint path."""
        if len(self.body) > MAX_BYTES:
            msg = f"{name}: record exceeds the API body limit"
            raise ValueError(msg)
        reply = lint_reply(self.body, self.filename, filename=self.filename)
        summary = json.loads(reply.body).get("summary", {})
        expected = dict(zip(("files", "errors", "warnings", "info"), (1, *self.counts), strict=True))
        if reply.status != 200 or summary != expected:
            msg = f"{name}: unexpected lint response ({reply.status}, {summary})"
            raise ValueError(msg)


def _cff(n: int) -> Case:
    authors = "".join(
        f"  - family-names: Contributor {i}\n    given-names: Example\n    affiliation: Example Institute\n"
        for i in range(n)
    )
    header = "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: Example Toolkit\nauthors:\n"
    return Case((header + authors).encode(), "CITATION.cff")


def records() -> dict[str, Case]:
    """Small and dense CodeMeta, CFF at three sizes, and one package manifest."""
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
    return {
        "small": Case(json.dumps(core, separators=(",", ":")).encode()),
        "catalogue": Case(json.dumps(catalogue, separators=(",", ":")).encode(), counts=(0, 2, 0)),
        "dense-authors": Case(json.dumps(dense, separators=(",", ":")).encode()),
        "cff-1": _cff(1),
        "cff-20": _cff(20),
        "cff-100": _cff(100),
        "pyproject": Case(b'[project]\nname = "example-toolkit"\nversion = "1.0.0"\n', "pyproject.toml"),
    }


def measure(name: str, case: Case) -> dict[str, object]:
    """Report warm CPU quantiles and peak traced allocations in a separate run."""
    case.verify(name)
    samples = []
    for _ in range(_SAMPLES):
        start = time.process_time_ns()
        case.lint()
        samples.append(time.process_time_ns() - start)
    tracemalloc.start()
    try:
        case.lint()
        _, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    return {
        "case": name,
        "filename": case.filename,
        "body_bytes": len(case.body),
        "samples": len(samples),
        "cpu_p50_ms": round(statistics.median(samples) / 1e6, 3),
        "cpu_p95_ms": round(statistics.quantiles(samples, n=20, method="inclusive")[18] / 1e6, 3),
        "peak_traced_bytes": peak,
        "python": platform.python_version(),
        "machine": platform.machine() or sys.platform,
    }


def main() -> None:
    """Print JSON Lines, emit a fixture, or write a profile for one workload."""
    cases = records()
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("case", nargs="?", choices=tuple(cases), help="benchmark only this case")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--body", action="store_true", help="write the selected case's raw request body")
    mode.add_argument("--profile", type=Path, metavar="HTML", help="profile the selected case into an HTML file")
    args = parser.parse_args()
    if (args.body or args.profile) and args.case is None:
        parser.error("--body and --profile require a case")
    if args.body:
        sys.stdout.buffer.write(cases[args.case].body)
        return
    warm_lint()
    if args.profile:
        from pyinstrument import Profiler  # noqa: PLC0415 - not needed for timings

        case = cases[args.case]
        case.verify(args.case)
        with Profiler() as profiler:
            for _ in range(150):
                case.lint()
        args.profile.write_text(profiler.output_html(), encoding="utf-8")
        return
    for name in (args.case,) if args.case is not None else cases:
        print(json.dumps(measure(name, cases[name])))


if __name__ == "__main__":
    main()
