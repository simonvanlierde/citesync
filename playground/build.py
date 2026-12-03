"""Build the current wheel and bundle its locked pure-Python dependencies for the browser."""

# ruff: noqa: INP001

import asyncio
import hashlib
import json
import shutil
import subprocess
import tomllib
from html import escape
from pathlib import Path
from urllib.request import urlopen

from build_docs import build as build_docs
from packaging.markers import Marker, default_environment
from packaging.requirements import Requirement

from citesync.mapping import source_pin
from citesync.playground import lint
from citesync.surface import run

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "playground"
WHEELS = OUTPUT / "wheels"


def _examples() -> tuple[dict[str, str], dict[str, object]]:
    """Build the input samples and the ready-to-download landing preview from one record."""
    name = "decayplot"
    description = "Plot radioactive decay."
    version = "1.4.0"
    creator = {"@type": "Person", "givenName": "Marie", "familyName": "Skłodowska-Curie"}
    author = f"{creator['givenName']} {creator['familyName']}"
    record = {
        "@context": "https://w3id.org/codemeta/3.0",
        "@type": "SoftwareSourceCode",
        "name": name,
        "description": description,
        "version": version,
        "programmingLanguage": "Python",
        "codeRepository": f"https://example.org/{name}",
        "license": "https://spdx.org/licenses/Apache-2.0",
        "author": [creator],
    }
    # Keep two findings in the landing example so readers can try jumping to a source line.
    draft = record | {"publisher": "Example Lab", "ex:detectorModel": "GM-12"}
    text = json.dumps(draft, indent=2, ensure_ascii=False)
    payload = {"filename": "codemeta.json", "text": text}
    generated = asyncio.run(run("generate", payload | {"archive": True}))
    examples = {
        **generated["templates"],
        "CITATION.cff": generated["files"]["CITATION.cff"],
        ".zenodo.json": generated["files"][".zenodo.json"],
        "codemeta.json": json.dumps(record, indent=2, ensure_ascii=False),
    }

    # Import-only formats need source-shaped examples because there is no writer to call.
    metadata = (
        f"Metadata-Version: 2.6\nName: {name}\nVersion: {version}\nSummary: {description}\n"
        f"Author: {author}\nLicense-Expression: Apache-2.0\n"
    )
    dataset = {"name": name, "description": "Radioactive decay measurements.", "version": version}
    examples.update(
        {
            "METADATA": metadata,
            "PKG-INFO": metadata,
            "JuliaProject.toml": examples["Project.toml"],
            "_extension.yaml": examples["_extension.yml"],
            "composer.json": json.dumps(
                {
                    "name": f"radiation/{name}",
                    "description": description,
                    "version": version,
                    "authors": [{"name": author}],
                    "license": "Apache-2.0",
                },
                indent=2,
                ensure_ascii=False,
            ),
            "pom.xml": (
                '<project xmlns="http://maven.apache.org/POM/4.0.0">\n'
                "  <modelVersion>4.0.0</modelVersion>\n"
                f"  <name>{name}</name>\n  <version>{version}</version>\n"
                f"  <developers><developer><name>{escape(author)}</name></developer></developers>\n"
                "</project>\n"
            ),
            "ro-crate-metadata.json": json.dumps(
                {
                    "@context": "https://w3id.org/ro/crate/1.3/context",
                    "@graph": [
                        {"@id": "ro-crate-metadata.json", "@type": "CreativeWork", "about": {"@id": "./"}},
                        {"@id": "./", "@type": "Dataset", **dataset, "author": {"@id": "#author"}},
                        {"@id": "#author", **creator},
                    ],
                },
                indent=2,
                ensure_ascii=False,
            ),
            "croissant.json": json.dumps(
                {"@context": {"sc": "https://schema.org/"}, "@type": "sc:Dataset", **dataset, "creator": creator},
                indent=2,
                ensure_ascii=False,
            ),
        }
    )
    return {"auto": text, **examples}, {"text": text, "generate": generated, "lint": lint(payload)}


def main() -> None:
    """Produce a same-origin wheel bundle and runtime manifest from uv.lock."""
    WHEELS.mkdir(exist_ok=True)
    for old in WHEELS.glob("*.whl"):
        old.unlink()
    subprocess.run(["uv", "build", "--wheel", "--out-dir", str(WHEELS)], cwd=ROOT, check=True)  # noqa: S603, S607
    project = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))["project"]
    locked = {p["name"]: p for p in tomllib.loads((ROOT / "uv.lock").read_text(encoding="utf-8"))["package"]}
    environment: dict[str, str] = {key: str(value) for key, value in default_environment().items()} | {
        "python_version": "3.14",
        "python_full_version": "3.14.0",
        "sys_platform": "emscripten",
        "platform_machine": "wasm32",
    }
    queue = [Requirement(r).name for r in project["dependencies"]]
    seen = set()
    while queue:
        name = queue.pop()
        if name in seen:
            continue
        seen.add(name)
        package = locked[name]
        wheel = next(w for w in package["wheels"] if w["url"].endswith("-none-any.whl"))
        url = wheel["url"]
        if not url.startswith("https://files.pythonhosted.org/"):
            msg = "Browser wheels must come from the locked PyPI artifacts."
            raise ValueError(msg)
        with urlopen(url, timeout=60) as response:  # noqa: S310
            content = response.read()
        if hashlib.sha256(content).hexdigest() != wheel["hash"].removeprefix("sha256:"):
            msg = f"Hash mismatch for {name}"
            raise ValueError(msg)
        (WHEELS / url.rsplit("/", 1)[1]).write_bytes(content)
        for dependency in package.get("dependencies", []):
            marker = dependency.get("marker")
            if not marker or Marker(marker).evaluate(environment):
                queue.append(dependency["name"])
    manifest = {
        "version": project["version"],
        "wheels": [
            {"name": p.name, "sha256": hashlib.sha256(p.read_bytes()).hexdigest()} for p in sorted(WHEELS.glob("*.whl"))
        ],
    }
    (OUTPUT / "runtime.json").write_text(json.dumps(manifest) + "\n", encoding="utf-8")
    package = ROOT / "src" / "citesync"
    pin = source_pin()
    mapping = json.loads((package / "mapping-local.json").read_text(encoding="utf-8"))
    (OUTPUT / "lookup.json").write_text(json.dumps({"rows": mapping["rows"], **pin}) + "\n", encoding="utf-8")
    examples, preview = _examples()
    (OUTPUT / "example-preview.json").write_text(json.dumps(preview, ensure_ascii=False) + "\n", encoding="utf-8")
    _site(manifest, examples)
    build_docs()


def _site(manifest: dict[str, object], examples: dict[str, str]) -> None:
    assets = (
        "style.css",
        "fonts/plex.css",
        "fonts/plex-sans-latin.woff2",
        "fonts/plex-sans-latin-ext.woff2",
        "fonts/plex-sans-vietnamese.woff2",
        "fonts/plex-sans-greek.woff2",
        "fonts/plex-sans-cyrillic.woff2",
        "fonts/plex-sans-cyrillic-ext.woff2",
        "fonts/ibm-plex-mono-400-latin.woff2",
        "fonts/ibm-plex-mono-400-latin-ext.woff2",
        "fonts/newsreader-400-latin.woff2",
        "fonts/newsreader-400-latin-ext.woff2",
        "fonts/newsreader-400-italic-latin.woff2",
        "fonts/newsreader-400-italic-latin-ext.woff2",
        "theme.mjs",
        "main.mjs",
        "detect.mjs",
        "picker.mjs",
        "lookup.mjs",
        "locations.mjs",
        "workflows.mjs",
        "lookup.json",
        "example-preview.json",
        "worker.mjs",
        "runtime.json",
    )
    digest = hashlib.sha256(json.dumps(manifest).encode())
    for name in assets:
        digest.update((OUTPUT / name).read_bytes())
    folder = "assets/" + digest.hexdigest()[:16]
    site = ROOT / "site"
    if site.exists():
        shutil.rmtree(site)
    target = site / folder
    target.mkdir(parents=True)
    for name in assets:
        (target / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(OUTPUT / name, target / name)
    shutil.copytree(WHEELS, target / "wheels")
    html = (
        (OUTPUT / "index.html")
        .read_text(encoding="utf-8")
        .replace("<!-- examples -->", escape(json.dumps(examples, ensure_ascii=False)))
        .replace("<!-- footer -->", _footer("./", str(manifest["version"])))
    )
    for name in ("theme.mjs", "fonts/plex-sans-latin.woff2", "fonts/plex.css", "style.css", "main.mjs"):
        html = html.replace(f'"{name}"', f'"{folder}/{name}"')
    html = html.replace('href="https://simonvanlierde.com/citesync/docs/', 'href="docs/')
    # Platforms cache a link preview by image URL, so the card URL carries the PNG's hash.
    card = hashlib.sha256((OUTPUT / "og.png").read_bytes()).hexdigest()[:8]
    html = html.replace('/og.png"', f'/og.png?v={card}"')
    (site / "index.html").write_text(html, encoding="utf-8")
    for name in ("favicon.svg", "logo.svg", "og.png"):
        shutil.copyfile(OUTPUT / name, site / name)


def _footer(prefix: str, version: str) -> str:
    return (
        (OUTPUT / "footer.html")
        .read_text(encoding="utf-8")
        .replace("https://simonvanlierde.com/citesync/", prefix)
        .replace("{version}", escape(version))
    )


if __name__ == "__main__":
    main()
