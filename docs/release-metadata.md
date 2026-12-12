# Check a Python release against its citations

Check the metadata inside a built wheel and source distribution before you
publish them. The built files can disagree with the checkout, for example when the
build computes the version.

## Copy the metadata out of the build

The example checks release 1.2.0 of a package named `radiumatlas`, built into
`dist/`. Change the package name and version for your project. Run it from the
project root:

```sh
release_check=$(mktemp -d) &&
  unzip -p dist/radiumatlas-1.2.0-*.whl '*.dist-info/METADATA' >"$release_check/METADATA" &&
  tar -xzOf dist/radiumatlas-1.2.0.tar.gz radiumatlas-1.2.0/PKG-INFO >"$release_check/PKG-INFO" &&
  cp CITATION.cff "$release_check/"
```

This copies only the two metadata files and your citation file into an empty
directory. Copy codemeta.json and .zenodo.json as well if your project has them.

## Check both files

```sh
citesync check --root "$release_check" --source CITATION.cff
```

citesync compares METADATA and PKG-INFO with CITATION.cff, and exits 0 when they
agree. In CI, run both blocks in the same step, and upload the files you checked
only after the check passes.

| Field | Wheel and source distribution | Citation files |
| --- | --- | --- |
| Version | `Version` | Release version |
| Authors | `Author` and named `Author-email` contacts | Author list |
| Licence | `License-Expression` | Licence |
| Title and description | Not compared, since a package name isn't a citation title | Not compared with package metadata |
| DOI and release date | Core Metadata has neither | Check them separately |

## When the versions disagree

If CITATION.cff still says 1.1.0, the check exits 1:

```text
"METADATA": version-mismatch: "version differs from CITATION.cff: expected '1.1.0', found '1.2.0'"
"PKG-INFO": version-mismatch: "version differs from CITATION.cff: expected '1.1.0', found '1.2.0'"
```

Correct the file that is wrong. If the build was wrong, build again and copy the
metadata again before you rerun the check.
