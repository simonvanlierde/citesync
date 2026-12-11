# Pre-commit hook

citesync ships two hooks for [prek](https://prek.j178.dev) and
[pre-commit](https://pre-commit.com). Add them to `.pre-commit-config.yaml`:

```yaml
repos:
  - repo: https://github.com/simonvanlierde/citesync
    rev: v0.11.0
    hooks:
      - id: citesync
      - id: citesync-write
```

Then run `prek install` to enable them. With pre-commit, replace `prek` with
`pre-commit` in each command on this page.

## What each hook does

The `citesync` hook runs `citesync check` when a commit changes a recognised
metadata file, the config or a
[citation export](export.md#keep-exports-up-to-date). It checks the whole
repository, not just the changed files. An error finding or a failed check
blocks the commit.

The `citesync-write` hook regenerates the outputs listed under `[managed]`, as
[`citesync write`](write.md) does. It only runs on request:

```sh
prek run citesync-write --hook-stage manual --all-files
```

To run the check over the whole repository without committing:

```sh
prek run citesync --all-files
```

If a `[managed]` output uses a name the hook's filter does not recognise, set
`always_run: true` on that hook.

## What the hook installs

The hook installs the citesync wheel for its `rev` from PyPI into its own
environment, so you need no citesync on PATH. The first run downloads it once.
Each `rev` installs its own citesync version.

A platform without a wheel, such as musl Linux, can't install the hook.
[Build citesync from source](getting-started.md#build-from-source) and run it from a local hook
instead:

```yaml
repos:
  - repo: local
    hooks:
      - id: citesync
        name: citesync
        entry: citesync check
        language: system
        pass_filenames: false
        always_run: true
```
