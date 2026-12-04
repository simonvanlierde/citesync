# Check a Python release against its citations

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

Check the metadata inside a wheel and source distribution before publishing. The built files can disagree with the checkout.

## Build the artifacts and copy their metadata

The example uses the citesync v0.9.0 checkout with Python and `uv`. For another release, change the artifact and archive member names, package name and citation files.

```sh
release_check=$(mktemp -d) &&
  uv build --out-dir "$release_check/dist" &&
  cp CITATION.cff codemeta.json "$release_check/" &&
  python3 - "$release_check" <<'PY'
import sys
import tarfile
import zipfile
from email.parser import BytesHeaderParser
from pathlib import Path

root = Path(sys.argv[1])
with zipfile.ZipFile(root / "dist/citesync-0.9.0-py3-none-any.whl") as wheel:
    header = wheel.read("citesync-0.9.0.dist-info/METADATA")
    (root / "METADATA").write_bytes(header)
    if "citesync/MAPPING_SOURCE" in wheel.namelist():
        pin = wheel.read("citesync/MAPPING_SOURCE").decode().splitlines()
        print(next(line for line in pin if line.startswith("tag ")))

with tarfile.open(root / "dist/citesync-0.9.0.tar.gz", "r:gz") as sdist:
    header = sdist.extractfile("citesync-0.9.0/PKG-INFO").read()
    (root / "PKG-INFO").write_bytes(header)

expected_name = "citesync"
for filename in ("METADATA", "PKG-INFO"):
    headers = BytesHeaderParser().parsebytes((root / filename).read_bytes())
    if headers.get("Name") != expected_name:
        raise SystemExit(f"{filename}: expected package {expected_name!r}, got {headers.get('Name')!r}")
PY
```

The command copies just the two metadata members and checks their Python package names against the expected name. For a citesync wheel, it also prints the packaged mapping tag.

## Require fields and check both artifacts

The second block requires name, version, authors and licence in both citations and both artifacts. If your project ships `.zenodo.json`, copy it into the temporary directory and add its own requirements.

```sh
checker="$release_check/dist/citesync-0.9.0-py3-none-any.whl"
check_metadata() {
  uvx --from "$checker" citesync check --root "$release_check" --source "$1"
}

cat >"$release_check/citesync.toml" <<'TOML' &&
[required-fields]
"CITATION.cff" = ["name", "version", "author", "license"]
"codemeta.json" = ["name", "version", "author", "license"]
"METADATA" = ["name", "version", "author", "license"]
"PKG-INFO" = ["name", "version", "author", "license"]
TOML
  check_metadata METADATA &&
  check_metadata PKG-INFO
```

For another project, set `checker` to a pinned citesync version, for example `citesync==0.9.0`. In CI, run the two blocks in the same step. Upload the exact artifacts you checked only after both checks pass.

| Field | Wheel and source distribution | Citation files |
| --- | --- | --- |
| Package name and citation title | Python package `Name` checked during extraction | Citation titles checked against each other |
| Version | `Version` | Release version |
| Authors | Author headers | Structured author records |
| Licence | SPDX `License-Expression` | Licence field or URL |
| DOI and release date | The importer supplies neither | Check them separately if the release requires them |

For this release the wheel reports mapping tag `v0.11.0` and both checks report zero errors and warnings. See [Python distribution metadata](formats.md#python-distribution-metadata) for the reader limits.

## Reproduce and repair a stale citation version

Change the version to `0.6.0` in the **temporary copy** of `CITATION.cff`. Run the wheel check again.

```sh
check_metadata METADATA
```

The check exits with status 1 and includes this finding.

```text
CITATION.cff:7:1: error[version-mismatch] version: '0.6.0', METADATA has '0.9.0'
```

Restore the file from the checked-out release and run both checks again.

```sh
cp CITATION.cff "$release_check/CITATION.cff" &&
  check_metadata METADATA &&
  check_metadata PKG-INFO
```

Both checks now pass. When a real release fails, correct the file with the wrong version. If the artifact was wrong, rebuild it and extract its metadata again before running the checks.
