"""Add the native candidate to the normal citesync wheel without publishing it."""

# ruff: noqa: INP001, T201

import base64
import csv
import hashlib
import io
import sys
import zipfile
from pathlib import Path


def main(base: Path, binary: Path, platform_tag: str, index: Path) -> None:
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
    base, binary, platform_tag, index = sys.argv[1:]
    main(Path(base), Path(binary), platform_tag, Path(index))
