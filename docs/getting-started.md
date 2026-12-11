# Getting started

Install citesync 0.11.0 as the [README](../README.md#usage) shows, then check
that it runs:

```sh
citesync --version
```

The README lists the platforms that have a wheel or archive.

## Build from source

On other platforms, build citesync with the Rust toolchain from a checkout,
then put `target/release/citesync` on your PATH:

```sh
git clone https://github.com/simonvanlierde/citesync.git
cd citesync
cargo build --locked --release --bin citesync
```

## Create your citation file

Make a CITATION.cff from your package manifest. Review the title and author names
before you use it as your source. The [playground](../playground/README.md) can
make the same file in the browser.

```sh
citesync export pyproject.toml --format cff > CITATION.cff
```

## Review and fix differences

In your repository, create `citesync.toml`. Set the source, and list each file
citesync may replace under `[managed]`. citesync compares the other files but never
writes them.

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

`check` exits 1 when a file disagrees with the source. See
[how check works](check.md) for the findings and exit codes,
[configuration](config.md) for the settings, and [write](write.md) for what a write
replaces.

## Add checks to your workflow

[Set up the pre-commit hook](pre-commit.md) to check metadata
before committing.

### Run in GitHub Actions

Install a pinned citesync in the job that checks your checkout. GitHub-hosted
runners include pipx:

```yaml
- uses: actions/checkout@v7
- run: pipx install citesync==0.11.0
- run: citesync check
```

To install from a release archive instead, [verify the download](assurance.md#verify-a-release-download)
before you unpack it.
