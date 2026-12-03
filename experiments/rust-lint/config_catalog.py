"""Generate config vocabulary from the Python policy and pinned mapping rows."""

# ruff: noqa: INP001

import ast
import json
import runpy
import sys
from pathlib import Path


def _assignments(path: Path) -> dict[str, ast.expr]:
    result = {}
    for node in ast.parse(path.read_text(encoding="utf-8")).body:
        if isinstance(node, ast.Assign) and isinstance(target := node.targets[0], ast.Name):
            result[target.id] = node.value
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name) and node.value is not None:
            result[node.target.id] = node.value
    return result


def _keys(node: ast.expr) -> list[str]:
    if not isinstance(node, ast.Dict):
        msg = "expected a config parser dictionary"
        raise TypeError(msg)
    return [ast.literal_eval(key) for key in node.keys if key is not None]


def _main() -> None:
    source = Path("../../src/citesync")
    config = _assignments(source / "config.py")
    formats = _assignments(source / "formats.py")
    citations = ast.literal_eval(formats["CITATION_FILES"])
    manifests = ast.literal_eval(formats["MANIFESTS"])
    imports = ast.literal_eval(formats["IMPORTS"])
    datasets = ast.literal_eval(formats["DATASET_FILES"])
    vocabulary = _assignments(source / "mapping.py")
    terms = ast.literal_eval(vocabulary["TERMS"])
    format_order = [fmt for group in ("FORMATS", "IMPORTED", "DATASETS") for fmt in ast.literal_eval(vocabulary[group])]
    rule_source = runpy.run_path(str(source / "rules.py"))
    slots: dict[str, list[str]] = {}
    mapping = json.loads((source / "mapping-local.json").read_text(encoding="utf-8"))
    for row in mapping["rows"]:
        if row["term"] in terms and row["path"] is not None:
            slots.setdefault(row["format"], []).append(row["term"])
    result = {
        "citations": list(citations),
        "formats": citations | manifests | imports | datasets,
        "format_order": format_order,
        "manifest_files": list(manifests),
        "default_comparable": [*manifests, *datasets],
        "comparable": [*manifests, *datasets, "composer.json", "pom.xml"],
        "manifest_tables": ast.literal_eval(config["_MANIFEST_TABLES"]),
        "lookup_formats": ast.literal_eval(_assignments(source / "surface.py")["LOOKUP_FORMATS"]),
        "known_keys": [*_keys(config["_OVERRIDES"]), *_keys(config["_PARSE"]), "required-fields", "fill-missing"],
        "terms": terms,
        "write_manifest_terms": ast.literal_eval(config["MANIFEST_TERMS"]),
        "zenodo_contributor_types": ast.literal_eval(config["ZENODO_CONTRIBUTOR_TYPES"]),
        "codemeta_versions": ast.literal_eval(formats["CODEMETA_VERSIONS"]),
        "export_suffixes": ast.literal_eval(_assignments(source / "export.py")["SUFFIXES"]),
        "rule_ids": list(rule_source["RULES"]),
        "rule_aliases": {rule.removesuffix("-mismatch"): term for term, rule in rule_source["MISMATCH"].items()},
        "slots": slots,
    }
    output = Path(sys.argv[1]) / "config_catalog.json"
    output.write_text(json.dumps(result, separators=(",", ":"), ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    _main()
