"""Measure fresh processes on the same explicit paths and JSONL output."""

# ruff: noqa: INP001, T201

import json
import math
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def _main() -> None:
    here = Path(__file__).resolve().parent
    rust = here / "target/release/citesync-rust"
    python = Path(sys.executable).with_name("citesync").absolute()
    cases = json.loads((here / "target/browser-cases.json").read_text(encoding="utf-8"))
    by_name = {case["file"]: case["input"] for case in cases}
    names = ("valid.json", "typo.json", "wrong-type.json", "not-json.json")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for name in names:
            (root / name).write_text(by_name[name], encoding="utf-8")
        batch = [f"{i}.json" for i in range(10_000)]
        for i, name in enumerate(batch):
            (root / name).write_text(by_name[names[i % len(names)]], encoding="utf-8")

        for workload, paths, count, expected in (
            ("startup + clean lint", ["valid.json"], 30, 0),
            ("batch", batch, 15, 1),
        ):
            samples: dict[str, list[float]] = {"Python": [], "Rust": []}
            engines = [("Python", python), ("Rust", rust)]
            for i in range(count + 3):
                for label, executable in engines[:: (-1 if i % 2 else 1)]:
                    command = [executable, "lint", "--format", "jsonl", *paths]
                    start = time.perf_counter()
                    result = subprocess.run(  # noqa: S603 - two known executables
                        command, cwd=root, stdout=subprocess.DEVNULL, check=False, timeout=30
                    )
                    elapsed = time.perf_counter() - start
                    if result.returncode != expected:
                        msg = f"{label} exited {result.returncode}, expected {expected}"
                        raise RuntimeError(msg)
                    if i >= 3:
                        samples[label].append(elapsed)
            for label, times in samples.items():
                median = statistics.median(times)
                p95 = sorted(times)[math.ceil(len(times) * 0.95) - 1]
                print(f"{workload}: {label}: {median * 1000:.2f} ms median, {p95 * 1000:.2f} ms p95 (n={len(times)})")
                if len(paths) > 1:
                    print(f"  {len(paths) / median:,.0f} files/s")


if __name__ == "__main__":
    _main()
