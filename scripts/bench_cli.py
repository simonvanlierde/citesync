"""Measure fresh citesync processes against deterministic local fixtures."""

import json
import platform
import statistics
import subprocess
import sys
import time
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "tests" / "fixtures"
RECORD = FIXTURES / "synthetic-agree" / "codemeta.json"


def measure(case: str, args: list[str], status: int, *, files: int | None = None, samples: int = 30) -> None:
    """Check the workload, then report wall time including startup and output."""
    times = []
    for run in range(samples + 3):
        start = time.perf_counter_ns()
        result = subprocess.run(  # noqa: S603 - fixed citesync workloads
            [sys.executable, "-m", "citesync", *args], cwd=ROOT, capture_output=True, check=False, timeout=30
        )
        elapsed = (time.perf_counter_ns() - start) / 1e6
        if result.returncode != status or (
            files is not None and run == 0 and json.loads(result.stdout)["summary"]["files"] != files
        ):
            msg = f"{case}: expected exit {status}, got {result.returncode} ({result.stderr.decode(errors='replace')})"
            raise RuntimeError(msg)
        if run >= 3:
            times.append(elapsed)
    print(
        json.dumps(
            {
                "case": case,
                "files": files,
                "samples": samples,
                "wall_p50_ms": round(statistics.median(times), 3),
                "wall_p95_ms": round(statistics.quantiles(times, n=20, method="inclusive")[18], 3),
                "wall_stdev_ms": round(statistics.stdev(times), 3),
                "python": platform.python_version(),
                "machine": platform.machine(),
            }
        ),
        flush=True,
    )


def main() -> None:
    """Benchmark help, version, check, write preview and small and large lint scans."""
    measure("help", ["--help"], 0)
    measure("version", ["--version"], 0)
    measure("check", ["check", "--json", "--root", str(RECORD.parent)], 0, files=6)
    measure("write-diff", ["write", "--diff", "--root", "tests/write/planted"], 1)
    measure("lint-one", ["lint", "--json", str(RECORD)], 0, files=1)
    valid = RECORD.read_bytes()
    variants = (valid, valid.replace(b'"license"', b'"licence"'), b"not json")
    with TemporaryDirectory() as tmp:
        for size in (100, 1000):
            corpus = Path(tmp) / str(size)
            for i in range(size):
                folder = corpus / str(i)
                folder.mkdir(parents=True)
                (folder / RECORD.name).write_bytes(variants[i % len(variants)])
            measure(f"lint-{size}", ["lint", "--json", str(corpus)], 1, files=size)


if __name__ == "__main__":
    main()
