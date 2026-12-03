"""Add the native candidate to the normal citesync wheel without publishing it."""

# ruff: noqa: INP001, T201

import base64
import csv
import hashlib
import io
import json
import sys
import zipfile
from pathlib import Path


def _rust_notices(cargo: Path) -> tuple[dict[str, bytes], list[str]]:
    metadata = json.loads(cargo.read_bytes())
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    notices: dict[str, bytes] = {}
    expressions: set[str] = set()
    catalog = []
    for package in sorted(metadata["packages"], key=lambda item: (item["name"], item["version"])):
        if package["id"] not in resolved or not package["source"]:
            continue
        label = f"{package['name']}-{package['version']}"
        license_ = package["license"]
        if not license_:
            sys.exit(f"Review the license metadata for {label}.")
        expressions.add(license_.replace("/", " OR "))
        catalog.append(f"{label} | {license_} | {package['repository'] or ''}")
        root = Path(package["manifest_path"]).parent
        files = {
            path
            for path in root.rglob("*")
            if path.is_file() and path.name.casefold().startswith(("licen", "copying", "notice", "copyright"))
        }
        if package["license_file"]:
            files.add(root / package["license_file"])
        if not files and label != "yaml-edit-0.3.6":
            sys.exit(f"No license files found in the crate archive for {label}.")
        # yaml-edit declares Apache-2.0 but omits LICENSE from its registry archive.
        # The wheel already carries the Apache-2.0 text.
        for file in sorted(files):
            if not file.resolve().is_relative_to(root.resolve()):
                sys.exit(f"License file outside the crate archive for {label}.")
            notices[f"rust/{label}/{file.relative_to(root).as_posix()}"] = file.read_bytes()
    notices["rust/README.txt"] = ("Bundled Cargo dependencies\n\n" + "\n".join(catalog) + "\n").encode()
    return notices, sorted(expressions)


def main(base: Path, binary: Path, platform_tag: str, index: Path, cargo: Path) -> None:
    """Write the candidate and a local Simple Repository API page."""
    tag = f"py3-none-{platform_tag}"
    package = index / "citesync"
    package.mkdir(parents=True)
    name = base.name.removesuffix("-py3-none-any.whl")
    info = f"{name}.dist-info"
    wheel = package / f"{name}-{tag}.whl"
    record_path = f"{info}/RECORD"
    script = f"citesync/{binary.name}"
    with zipfile.ZipFile(base) as bundle:
        inputs = {
            path: bundle.read(path) for path in bundle.namelist() if not path.endswith("/") and path != record_path
        }
    metadata = f"{info}/WHEEL"
    entry_points = f"{info}/entry_points.txt"
    inputs[metadata] = (
        inputs[metadata]
        .replace(b"Root-Is-Purelib: true", b"Root-Is-Purelib: false")
        .replace(b"Tag: py3-none-any", f"Tag: {tag}".encode())
    )
    inputs[entry_points] = inputs[entry_points].replace(b"citesync.cli:entry", b"citesync._native_preview:entry")
    inputs["citesync/_native_preview.py"] = Path(__file__).with_name("preview_entry.py").read_bytes()
    inputs[script] = binary.read_bytes()
    notices, expressions = _rust_notices(cargo)
    for name, body in notices.items():
        inputs[f"{info}/licenses/{name}"] = body
    package_metadata = f"{info}/METADATA"
    headers, separator, description = inputs[package_metadata].partition(b"\n\n")
    expression = " AND ".join(f"({item})" for item in sorted({"Apache-2.0", *expressions}))
    headers = headers.replace(b"License-Expression: Apache-2.0", f"License-Expression: {expression}".encode())
    license_headers = "".join(f"\nLicense-File: {name}" for name in sorted(notices)).encode()
    inputs[package_metadata] = headers + license_headers + separator + description

    record = io.StringIO(newline="")
    rows = csv.writer(record)
    for path, data in inputs.items():
        digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
        rows.writerow([path, f"sha256={digest}", len(data)])
    rows.writerow([record_path, "", ""])
    inputs[record_path] = record.getvalue().encode()
    with zipfile.ZipFile(wheel, "x", compression=zipfile.ZIP_DEFLATED) as bundle:
        for path, data in inputs.items():
            member = zipfile.ZipInfo(path)
            member.create_system = 3
            member.external_attr = (0o100755 if path == script else 0o100644) << 16
            bundle.writestr(member, data, compress_type=zipfile.ZIP_DEFLATED)
    digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
    (package / "index.html").write_text(f'<a href="{wheel.name}#sha256={digest}">{wheel.name}</a>\n', encoding="utf-8")
    print(f"{wheel} SHA-256: {digest}")


if __name__ == "__main__":
    base, binary, platform_tag, index, cargo = sys.argv[1:]
    main(Path(base), Path(binary), platform_tag, Path(index), Path(cargo))
