"""Stage the private Wasm module and generate the API config with its service binding."""

# ruff: noqa: INP001

import json
import shutil
import sys
from pathlib import Path

API = Path(__file__).resolve().parent


def stage(wasm: Path) -> None:
    """Leave the tracked Python-only configuration available for rollback."""
    modules = API / "build" / "wasm"
    modules.mkdir(parents=True, exist_ok=True)
    for name in ("citesync_rust.js", "citesync_rust_bg.wasm"):
        shutil.copyfile(wasm / name, modules / name)
    source = API.parent / "experiments" / "rust-lint" / "worker-compute.mjs"
    shutil.copyfile(source, modules / source.name)

    config = (API / "wrangler.jsonc").read_text(encoding="utf-8")
    worker = json.loads("\n".join(line for line in config.splitlines() if not line.lstrip().startswith("//")))
    worker.setdefault("services", []).append({"binding": "CITESYNC_COMPUTE", "service": "citesync-compute"})
    (API / "wrangler.rust.json").write_text(json.dumps(worker, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
