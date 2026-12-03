"""Generate the Rust CLI's rule documentation from the Python registry."""

# ruff: noqa: INP001

import json
import runpy
import sys
from pathlib import Path


def _main() -> None:
    source = runpy.run_path("../../src/citesync/rules.py")
    rows = [
        {
            "rule": rule,
            "severity": entry.severity,
            "summary": entry.summary,
            "url": source["url"](rule),
            "details": entry.details,
            "help": entry.help,
        }
        for rule, entry in source["RULES"].items()
    ]
    output = Path(sys.argv[1]) / "rule_catalog.json"
    output.write_text(json.dumps(rows, separators=(",", ":"), ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    _main()
