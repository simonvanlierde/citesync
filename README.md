# citesync

[![python](https://github.com/simonvanlierde/citesync/actions/workflows/python.yml/badge.svg)](https://github.com/simonvanlierde/citesync/actions/workflows/python.yml)
[![PyPI](https://img.shields.io/pypi/v/citesync)](https://pypi.org/project/citesync/)
[![Python versions](https://img.shields.io/pypi/pyversions/citesync)](https://pypi.org/project/citesync/)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/simonvanlierde/citesync/badge)](https://scorecard.dev/viewer/?uri=github.com/simonvanlierde/citesync)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/16151/badge)](https://www.bestpractices.dev/projects/16151)
[![license](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/simonvanlierde/citesync/blob/main/LICENSE)
[![DOI](https://zenodo.org/badge/DOI/10.5281/zenodo.23779706.svg)](https://doi.org/10.5281/zenodo.23779706)

Generate a `CITATION.cff` from package metadata, then check that it agrees with
`codemeta.json`, `.zenodo.json` and your package manifests. Use the CLI or pre-commit
hook to catch differences before a release. The
[browser playground](https://simonvanlierde.com/citesync/) generates citation files
without a local Python installation. The same operations are also available through
the [HTTP API](api/README.md).

citesync is experimental. The CLI and configuration can change without notice.
The Python modules are internal.

## Usage

Install with [uv](https://docs.astral.sh/uv/). citesync needs Python 3.13 or newer.

```sh
uv tool install citesync
```

From your repository, run `citesync check`. If you don't have a `CITATION.cff` yet,
`citesync init` can create one from the metadata you already have.
Use [`citesync lint`](https://simonvanlierde.com/citesync/docs/check/#lint-many-files)
to check metadata files on their own, without a source file.

- [Get started](https://simonvanlierde.com/citesync/docs/getting-started/) to check, preview and update your files.
- [Find supported files](https://simonvanlierde.com/citesync/docs/formats/) to see what citesync can read and write.
- [Export a citation](https://simonvanlierde.com/citesync/docs/export/) for a paper, website or reference manager.

## Browser playground

[Open the playground](https://simonvanlierde.com/citesync/) to paste a metadata file or
enter project details. You can also validate files, preview repository changes and look
up citations. Local files stay in the browser. Looking up a public URL or citation
identifier calls the API. The converter needs a network connection to load. See [what runs where](docs/parity.md).

## Pre-commit hook

For [prek](https://prek.j178.dev) or [pre-commit](https://pre-commit.com), in `.pre-commit-config.yaml`:

```yaml
repos:
  - repo: https://github.com/simonvanlierde/citesync
    rev: v0.9.0
    hooks:
      - id: citesync
      - id: citesync-write
```

Run `prek install` to enable the hook. The `citesync` hook runs when a commit changes a recognised metadata file, config or
[citation export](https://simonvanlierde.com/citesync/docs/export/#keep-exports-up-to-date).
It checks the repository, not just the changed files. An error finding or a failed check
blocks the commit. The `citesync-write` hook only runs on request.

```sh
prek run citesync-write --hook-stage manual --all-files
```

With pre-commit, replace `prek` with `pre-commit`. Both hooks need Python 3.13 or newer.
On releases that include native wheels, the hooks use [uv](https://docs.astral.sh/uv/)
to install the package for the pinned release tag from PyPI. With no uv on PATH,
or with `CITESYNC_ENGINE=python`, they use the Git-installed Python package.
Use that setting for unreleased Git revisions or if PyPI is unavailable.
If a configured dataset or export uses a name the hook's filter does not recognise,
set `always_run: true` on that hook.

## Development

You need [uv](https://docs.astral.sh/uv/), [just](https://just.systems), Node.js 26 and [pnpm](https://pnpm.io/).

```sh
uv sync
pnpm install --frozen-lockfile
uv tool install prek   # once per machine
prek install           # git hooks
```

Run the checks before submitting a change.

```sh
just check
```

`just ci` adds the real-name test, the coverage gate and the browser tests that CI runs.
`just` lists the other tasks.
See [Contributing](.github/CONTRIBUTING.md) and [release verification](https://simonvanlierde.com/citesync/docs/getting-started/#verify-a-release-download).

## Licence

See [LICENSE](LICENSE).
