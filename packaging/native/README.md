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
with Git, Rust, uv and prek. The resulting wheel has a local Linux tag and is
not for publication.

```sh
cp LICENSE NOTICE packaging/native/
(cd packaging/native && uv run --no-project --with maturin==1.16.0 maturin build --release --compatibility linux --out ../../target/local-dist)
uv run --script packaging/native/artifacts.py pack target/local-dist x86_64-unknown-linux-gnu --local-linux
uv run --script packaging/native/artifacts.py smoke target/local-dist x86_64-unknown-linux-gnu --local-linux
```

The smoke test checks the archive and replays a saved citation with no
Python or compiler on PATH. It installs the pinned wheel from a fresh file index with builds disabled. It
checks both executable copies against the wheel, then runs the Git hooks in
a separate consumer repository. CI runs the same test from the downloaded
artifact on each target.

## Use the hooks

Install the exact release you want on PATH before running prek or pre-commit.
Pin that version in the step that installs the executable, and check
`citesync --version` there. A pin on the hook repository selects its manifest,
not the executable on PATH. Both hooks pass no filenames. The default hook
checks the project without editing it. The manual hook regenerates only
outputs named in `[managed]`. If an older Python executable is on PATH,
the manual hook fails without writing.

```sh
prek run citesync --all-files
prek run citesync-write --hook-stage manual --all-files
```

## Release handoff

The [distribution workflow](../../.github/workflows/rust-distribution.yml)
builds and verifies candidates. It does not publish to any registry.
The version comes from [the CLI crate](../../crates/cli/Cargo.toml). A build
on a tag rejects a mismatch between the tag and the Cargo version. The
wheel uses the equivalent Python version, such as `0.11.0a1` for
`0.11.0-alpha.1`.

Keep [the publishing template](rust-release.yml) outside the workflows
directory until the cutover is approved. It verifies the tag against the default branch and the existing allowed keys.
The publishing job must run as a top-level job with the protected release
environment and trusted publishing. It consumes only artifacts checked
by the distribution matrix and does not check out the repository.
The publishing job saves the verified release files before uploading wheels
to PyPI. If an upload stops partway through, rerun only the failed publish job.
It skips wheels PyPI already has only if their SHA-256 hashes match.
Attach the verified archives, checksums, dependency inventories and
provenance bundles to a GitHub draft release before publishing the draft.
