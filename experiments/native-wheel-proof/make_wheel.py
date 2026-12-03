"""Wrap a native binary in a private, dependency-free preview wheel."""

# ruff: noqa: INP001, T201

import base64
import csv
import hashlib
import io
import sys
import zipfile
from pathlib import Path

binary, platform_tag, output = sys.argv[1:]
name = "citesync_native_preview-0.0.0"
tag = f"py3-none-{platform_tag}"
info = f"{name}.dist-info"
suffix = ".exe" if platform_tag.startswith("win_") else ""
script = f"{name}.data/scripts/citesync{suffix}"
inputs = {
    script: Path(binary).read_bytes(),
    f"{info}/METADATA": (
        b"Metadata-Version: 2.4\nName: citesync-native-preview\nVersion: 0.0.0\n"
        b"Requires-Python: >=3.13\nSummary: Local native packaging experiment\n\n"
    ),
    f"{info}/WHEEL": (
        f"Wheel-Version: 1.0\nGenerator: citesync-local-preview\nRoot-Is-Purelib: false\nTag: {tag}\n"
    ).encode(),
}
record = io.StringIO(newline="")
rows = csv.writer(record)
for path, data in inputs.items():
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    rows.writerow([path, f"sha256={digest}", len(data)])
rows.writerow([f"{info}/RECORD", "", ""])
inputs[f"{info}/RECORD"] = record.getvalue().encode()
wheel = Path(output) / f"{name}-{tag}.whl"
with zipfile.ZipFile(wheel, "x", compression=zipfile.ZIP_DEFLATED) as bundle:
    for path, data in inputs.items():
        member = zipfile.ZipInfo(path)
        member.create_system = 3
        member.external_attr = (0o100755 if path == script else 0o100644) << 16
        bundle.writestr(member, data, compress_type=zipfile.ZIP_DEFLATED)
print(wheel)
print(f"Wheel SHA-256: {hashlib.sha256(wheel.read_bytes()).hexdigest()}")
