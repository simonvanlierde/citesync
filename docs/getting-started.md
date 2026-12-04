# Getting started

Install the native executable on your PATH. For this checkout, build it with
the [pinned Rust toolchain](../README.md#development). The executable is
`target/release/citesync` (`citesync.exe` on Windows).

```sh
cargo build --locked --release --bin citesync
```

See the [native packages guide](../packaging/native/README.md) for other ways to
install it. To use the last Python release, follow the
[v0.10.0 guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/docs/getting-started.md).

## Create your citation file

Generate a citation from an existing metadata file. Review it before using it
as your source. The [playground](../playground/README.md) can generate the same
file in the browser.

```sh
citesync export pyproject.toml --format cff > CITATION.cff
```

## Review and fix differences

In your repository, set the source and name each file CiteSync may replace in
`citesync.toml`. Other files can be compared but are not written.

```toml
source = "CITATION.cff"

[managed]
"codemeta.json" = "codemeta-3.0"
```

Check the project, preview the exact replacements, then apply them once you've
reviewed the diff.

```sh
citesync check
citesync write --dry-run
citesync write
```

The [Rust CLI guide](rust-preview.md#authority-and-exit-status) explains how the
source is selected and what exit codes mean.

## Add checks to your workflow

[Set up the pre-commit hook](../README.md#pre-commit-hook) to check metadata
before committing.

### Run in GitHub Actions

Install a pinned executable from a verified archive before running the check.
The executable must be on PATH in the job that checks your checkout.

```yaml
- run: citesync check
```

## Verify a release download

See [download verification](assurance.md#verify-a-release-download).
