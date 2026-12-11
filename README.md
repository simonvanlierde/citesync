# citesync

[![Rust core](https://github.com/simonvanlierde/citesync/actions/workflows/rust-core.yml/badge.svg)](https://github.com/simonvanlierde/citesync/actions/workflows/rust-core.yml)
[![PyPI](https://img.shields.io/pypi/v/citesync)](https://pypi.org/project/citesync/)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/simonvanlierde/citesync/badge)](https://scorecard.dev/viewer/?uri=github.com/simonvanlierde/citesync)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/16151/badge)](https://www.bestpractices.dev/projects/16151)
[![license](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/simonvanlierde/citesync/blob/main/LICENSE)
[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.23779706.svg)](https://doi.org/10.5281/zenodo.23779706)

Generate a `CITATION.cff` from package metadata, then check that it agrees with
`codemeta.json`, `.zenodo.json` and your package manifests. Use the CLI or pre-commit
hook to catch differences before a release. The
[browser playground](https://simonvanlierde.com/citesync/) generates citation files
locally with WebAssembly. The [HTTP API](docs/api.md) handles hosted lint and citation lookup.

citesync is experimental. The CLI and configuration can change without notice.

## Usage

Install the native executable from PyPI, or download an archive from the
[release page](https://github.com/simonvanlierde/citesync/releases).

```sh
uv tool install citesync==0.11.0   # or: pipx install citesync==0.11.0
citesync --version
```

Wheels and archives cover Linux (glibc 2.28 or newer), macOS 11 or newer and Windows,
on x86-64 and ARM64. Keep the version pin: on other platforms, an unpinned install
falls back to the 0.10.0 Python release. To run citesync there,
[build it from source](docs/getting-started.md#build-from-source).
[Verify a download](docs/assurance.md#verify-a-release-download)
before you install it.

From your repository, make a `CITATION.cff` from your package manifest, check that
your metadata files agree with it, and lint a file on its own:

```sh
citesync export pyproject.toml --format cff > CITATION.cff
citesync check --source CITATION.cff
citesync lint CITATION.cff
```

- [Get started](https://simonvanlierde.com/citesync/docs/getting-started/) to configure the files citesync may regenerate.
- [Find supported files](https://simonvanlierde.com/citesync/docs/formats/) to see what citesync can read and write.
- [Export a citation](https://simonvanlierde.com/citesync/docs/export/) for a paper, website or reference manager.

The [changelog](CHANGELOG.md) lists the upgrade steps from 0.10.0.

## Browser playground

[Open the playground](https://simonvanlierde.com/citesync/) to paste a metadata file or
enter project details. You can also validate files, preview repository changes and look
up citations. Local files stay in the browser. Looking up a public URL or citation
identifier calls the API. The converter needs a network connection to load. See [what runs where](docs/parity.md).

## Pre-commit hook

citesync ships a `citesync` hook that checks metadata on each commit and a manual
`citesync-write` hook. The [hook guide](docs/pre-commit.md)
has the `.pre-commit-config.yaml` entry.

## Roll back to 0.10.0

The [0.10.0 release](https://github.com/simonvanlierde/citesync/releases/tag/v0.10.0) is the
last Python CLI and needs Python 3.13 or newer. Reinstall it by its exact version:

```sh
uv tool install citesync==0.10.0   # or: pipx install --force citesync==0.10.0
```

For the hooks, set `rev: v0.10.0`. Each hook revision installs its own citesync version. Restore the 0.10.0 project configuration from
version control: 0.10.0 does not read `[managed]`.

## Contributing

See [CONTRIBUTING.md](.github/CONTRIBUTING.md) for how to report a bug or send a change,
and [DEVELOPMENT.md](DEVELOPMENT.md) to set up and check a checkout.

## Licence

See [LICENSE](LICENSE).
