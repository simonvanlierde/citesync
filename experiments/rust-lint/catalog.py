"""Pack the existing offline vocabulary and rule metadata for both Rust targets."""

# ruff: noqa: INP001

import ast
import json
import runpy
import sys
import tomllib
from pathlib import Path


def _main() -> None:
    source = Path("../../src/citesync")
    rules = runpy.run_path(str(source / "rules.py"))
    # Read the literal filename maps without importing the Python runtime dependencies.
    formats = ast.parse((source / "formats.py").read_text(encoding="utf-8"))
    codecs = ast.parse((source / "codecs.py").read_text(encoding="utf-8"))
    unsupported = sorted(
        name
        for node in formats.body
        if isinstance(node, ast.Assign)
        and isinstance(target := node.targets[0], ast.Name)
        and target.id in {"CITATION_FILES", "MANIFESTS", "IMPORTS", "DATASET_FILES"}
        for name, fmt in ast.literal_eval(node.value).items()
        if fmt != "codemeta"
    )
    catalog = {
        "vocab_3": _vocabulary(source / "mapping-local.json"),
        "vocab_4": _vocabulary(source / "mapping-4.0.json"),
        "unsupported": unsupported,
        "group_words": sorted(
            next(
                ast.literal_eval(node.value)
                for node in codecs.body
                if isinstance(node, ast.Assign)
                and isinstance(target := node.targets[0], ast.Name)
                and target.id == "_GROUP_WORDS"
            )
        ),
        "cff_versions": next(
            ast.literal_eval(node.value)
            for node in formats.body
            if isinstance(node, ast.Assign)
            and isinstance(target := node.targets[0], ast.Name)
            and target.id == "CFF_VERSIONS"
        ),
        "mismatch": rules["MISMATCH"],
        "rules": {key: [rule.severity, rule.help, rules["url"](key)] for key, rule in rules["RULES"].items()},
    }
    project = tomllib.loads(Path("../../pyproject.toml").read_text(encoding="utf-8"))["project"]
    cli = ast.parse((source / "cli.py").read_text(encoding="utf-8"))
    schema = next(
        ast.literal_eval(node.value)
        for node in cli.body
        if isinstance(node, ast.Assign)
        and isinstance(target := node.targets[0], ast.Name)
        and target.id == "JSON_SCHEMA_VERSION"
    )
    print(f"cargo:rustc-env=CITESYNC_REPORT_SCHEMA={schema}")  # noqa: T201 - cargo build directive
    print(f"cargo:rustc-env=CITESYNC_REFERENCE_VERSION={project['version']}")  # noqa: T201 - cargo build directive
    output = Path(sys.argv[1]) / "catalog.json"
    output.write_text(json.dumps(catalog, separators=(",", ":"), ensure_ascii=False), encoding="utf-8")


def _vocabulary(path: Path) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"))
    return {key: data[key] for key in ("context_terms", "context_types", "class_parents", "term_ranges")}


if __name__ == "__main__":
    _main()
