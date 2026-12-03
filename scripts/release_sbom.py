"""Include the locked Rust dependencies with the Python release SBOM."""

import json
import sys
import tomllib
from pathlib import Path
from urllib.parse import quote


def main(bom_path: Path, lock: Path) -> None:
    """Record the Cargo registry inputs used to build the bundled executables."""
    bom = json.loads(bom_path.read_bytes())
    for package in tomllib.loads(lock.read_text(encoding="utf-8"))["package"]:
        if not package.get("source", "").startswith("registry+"):
            continue
        name, version = package["name"], package["version"]
        purl = f"pkg:cargo/{quote(name, safe='')}@{quote(version, safe='')}"
        bom["components"].append({"type": "library", "name": name, "version": version, "purl": purl, "bom-ref": purl})
    bom_path.write_text(json.dumps(bom, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
