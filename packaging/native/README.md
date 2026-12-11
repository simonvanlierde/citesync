# Native packages

CiteSync is one Rust executable. The wheel installs that executable as a
command and contains no Python application code. The native archive holds
the same executable, the license and the notice. It runs without Python or
Cargo. Neither package builds the executable during installation.

The distribution workflow builds and runs this matrix:

| OS | Targets | Wheel |
| --- | --- | --- |
| Linux with glibc 2.28 or newer | x86-64, ARM64 | `manylinux_2_28` |
| macOS 11 or newer | Intel, Apple silicon | `macosx_11_0` |
| Windows | x86-64, ARM64 | `win_amd64`, `win_arm64` |

The matrix does not ship a musl wheel or native musl archive. An unpinned
`uvx citesync` on an unsupported target may resolve an older Python release.
Use `uvx citesync@<rust-release>` to select the Rust release explicitly.
Check the native target and the release checksum before unpacking an archive.

## Verify the Linux package locally

Run from the root of the repository. This proof assumes an x86-64 glibc host
with Git, Rust, uv, a uv-managed or system Python and prek. The resulting wheel has a
local Linux tag and is not for publication.

```sh
cp LICENSE NOTICE packaging/native/
(cd packaging/native && uv run --no-project --with maturin==1.16.0 maturin build --release --compatibility linux --out ../../target/local-dist)
cargo xtask dist pack target/local-dist x86_64-unknown-linux-gnu --local-linux
cargo xtask dist smoke target/local-dist x86_64-unknown-linux-gnu --local-linux
```

The smoke test checks the archive and replays a saved citation with no
Python or compiler on PATH. It installs the pinned wheel from a fresh file index with builds disabled. It
checks both executable copies against the wheel, then runs the Git hooks in
a separate consumer repository, with citesync off PATH. The hooks take the
wheel from the same file index and setuptools from PyPI, so this step needs
a network connection. CI runs the same test from the downloaded
artifact on each target.

## Use the hooks

The hooks use `language: python`. prek and pre-commit install the
repository's [pyproject.toml](../../pyproject.toml), a package with no code that requires
`citesync==` the version in the CLI crate, so each hook revision installs
the wheel released from that commit. A test in `xtask` fails when the two versions differ. Installing a hook never builds Rust,
and a platform without a wheel cannot install it. Both hooks pass no filenames. The default hook
checks the project without editing it. The manual hook regenerates only
outputs named in `[managed]`.

```sh
prek run citesync --all-files
prek run citesync-write --hook-stage manual --all-files
```

## Verify a download

Each release has a `SHA256SUMS-<target>` file for the wheel, archive and
dependency inventory of each target. Every file has a signed provenance
bundle (`.intoto.jsonl`) beside it. These commands check the Linux x86-64
archive of 0.11.0. Change the version and target together for another
download, and use the matching `.whl` name to check a wheel.

```sh
target=x86_64-unknown-linux-gnu
gh release download v0.11.0 --repo simonvanlierde/citesync \
  --pattern "citesync-0.11.0-$target.tar.gz" --pattern "SHA256SUMS-$target"
sha256sum --ignore-missing --check "SHA256SUMS-$target"
gh attestation verify "citesync-0.11.0-$target.tar.gz" \
  --repo simonvanlierde/citesync \
  --signer-workflow simonvanlierde/citesync/.github/workflows/python-release.yml \
  --source-ref refs/tags/v0.11.0
```

On macOS, use `shasum -a 256 --ignore-missing --check` instead of `sha256sum`.
[GitHub CLI](https://cli.github.com/) checks the signature against the
[Sigstore trust roots](https://docs.sigstore.dev/cosign/signing/overview/) and
shows the repository, release workflow and tag. Don't install a file that
fails either check. To verify offline, pass the downloaded
`<file>.intoto.jsonl` with `--bundle`.

## Release handoff

A signed `vX.Y.Z` tag on the default branch starts the
[release workflow](../../.github/workflows/python-release.yml). It checks
the tag signature with the scripts on the default branch, then runs the
[distribution workflow](../../.github/workflows/rust-distribution.yml) on
the tagged commit. The version comes from [the CLI crate](../../crates/cli/Cargo.toml).
A build on a tag rejects a mismatch between the tag and the Cargo version.
The wheel uses the equivalent Python version, such as `0.11.0a1` for
`0.11.0-alpha.1`.

The publishing job runs as a top-level job in the protected `pypi`
environment with trusted publishing. It consumes only artifacts checked
by the distribution matrix and does not check out the repository.
The publishing job saves the verified release files before uploading wheels
to PyPI. If an upload stops partway through, rerun only the failed publish job.
It skips wheels PyPI already has only if their SHA-256 hashes match.
The release job attaches the verified archives, checksums, dependency
inventories and provenance bundles to a GitHub draft release, then publishes
the draft with the notes for that version from the [changelog](../../CHANGELOG.md).
