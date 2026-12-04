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
locally with WebAssembly. The [HTTP API](api/README.md) handles hosted lint and citation lookup.

citesync is experimental. The CLI and configuration can change without notice.

## Usage

Build the Rust CLI from this checkout, then put the executable on your PATH.

```sh
cargo build --locked --release --bin citesync
```

From your repository, run `citesync check`. Use `citesync generate FILE` to generate
citations from one file, or `citesync lint FILE` to check a file on its own.
See the [native packages guide](packaging/native/README.md) for distribution builds
and the [v0.10.0 release](https://github.com/simonvanlierde/citesync/releases/tag/v0.10.0)
for the previous Python CLI.

- [Get started](https://simonvanlierde.com/citesync/docs/getting-started/) to check, preview and update your files.
- [Find supported files](https://simonvanlierde.com/citesync/docs/formats/) to see what citesync can read and write.
- [Export a citation](https://simonvanlierde.com/citesync/docs/export/) for a paper, website or reference manager.

## Browser playground

[Open the playground](https://simonvanlierde.com/citesync/) to paste a metadata file or
enter project details. You can also validate files, preview repository changes and look
up citations. Local files stay in the browser. Looking up a public URL or citation
identifier calls the API. The converter needs a network connection to load. See [what runs where](docs/parity.md).

## Pre-commit hook

Install the pinned Rust binary on PATH first. For [prek](https://prek.j178.dev) or [pre-commit](https://pre-commit.com), in `.pre-commit-config.yaml`:

```yaml
repos:
  - repo: https://github.com/simonvanlierde/citesync
    rev: <commit containing the Rust hook manifest>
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

With pre-commit, replace `prek` with `pre-commit`. The hook revision selects the manifest, not the executable.
If a configured dataset or export uses a name the hook's filter does not recognise,
set `always_run: true` on that hook.

## Development

You need [uv](https://docs.astral.sh/uv/), [just](https://just.systems), Node.js 26,
[pnpm](https://pnpm.io/), and [rustup](https://rustup.rs/) to install the pinned Rust toolchain.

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

`just ci` also builds the Playground and Zensical docs and runs the browser tests.
See the [Playground setup](playground/README.md#run-locally) for the extra build tools.
`just` lists the other tasks.
See [Contributing](.github/CONTRIBUTING.md) and [release verification](https://simonvanlierde.com/citesync/docs/getting-started/#verify-a-release-download).

## Licence

See [LICENSE](LICENSE).
