# Getting started

Install citesync with [uv](https://docs.astral.sh/uv/). citesync needs Python 3.13 or newer.

```sh
uv tool install citesync
```

Run the commands below from your repository. To run a one-off check in a repository
with a `CITATION.cff`, use `uvx citesync check` without installing the tool.

## Create your citation file

If you don't have a `CITATION.cff` yet, generate one from your existing metadata.

```sh
citesync init
```

Review the new file before treating it as your source. See [what init reads](init.md).
To generate citations without installing Python, use the [browser playground](../playground/README.md).

## Review and fix differences

Check your repository. By default, citesync compares files against `CITATION.cff`.

```sh
citesync check
```

To keep a different source, set it in [the project config](config.md) before running these commands.
For a one-off check against pyproject.toml, pass `--source pyproject.toml` to `check`, the preview and `write`.
[Check](check.md#findings-and-exit-codes) explains the findings and exit codes.

Preview the edits. An exit code of 1 can mean that the preview found changes to make.

```sh
citesync write --diff
```

If the edits are correct, apply them and look for any remaining findings.

```sh
citesync write
```

[Write](write.md) explains what changes and what stays untouched.

## Add checks to your workflow

[Set up the pre-commit hook](../README.md#pre-commit-hook) or
[require fields for a release](config.md#require-values-in-selected-files).

### Run in GitHub Actions

Commit your citation and source files, then add these steps to a job that runs on
`ubuntu-latest`. Pin the citesync version so that a new release does not change
the checks until you update the workflow.

```yaml
steps:
  - uses: actions/checkout@3d3c42e5aac5ba805da76410c181273ba90b1 # v7.0.1
  - uses: astral-sh/setup-uv@1c37ad07a6a961277cf70c0d37d6f313000f5884 # v10.3.0
  - run: uvx --from citesync==0.10.0 citesync check
```

## Verify a release download

[Verify a wheel or signed Git tag](assurance.md#verify-a-release-download)
before installing a release download.
