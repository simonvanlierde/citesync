# Configuration

`check` and `write` read `citesync.toml` at the project root. It has two
settings, and both are optional for `check`.

```toml
source = "CITATION.cff"

[managed]
"codemeta.json" = "codemeta-3.0"
".zenodo.json" = "zenodo"
"CITATION.bib" = "bibtex"
```

Any other key is an error, and the command exits 3.

## Project root

citesync starts in the current directory and walks up to the first directory
that holds `citesync.toml` or `.git`. Use `--root path/to/project` to choose the
directory yourself. Paths in the config and in findings are relative to the root
and use `/` separators.

## Source

`source` names the file that holds the correct values, the authority. Every other
file is compared with it. `--source` overrides the setting for one run.

Without a source, citesync uses `CITATION.cff` if the project has one, or else the
only supported file it finds. If it finds more than one and none is
`CITATION.cff`, it stops with exit 3 and names them:

```text
error: multiple eligible authorities (package.json, pyproject.toml), select one with --source or `source` in citesync.toml
```

## Which files it reads

At the root, citesync reads `CITATION.cff`, `codemeta.json`, `.zenodo.json`,
`Cargo.toml`, `pyproject.toml`, `package.json`, `PKG-INFO` and `METADATA`. It also
reads the source and each path under `[managed]`. A file in a subdirectory is read
only when you name it as the source or a managed output.

A directory with one of these names, such as `metadata/` on a filesystem that ignores
case, counts as missing unless you name it as the source or a managed output. A
project with `citation.cff` and no `CITATION.cff` stops with exit 3 where file names
are case-sensitive: rename the file, or name it as the source.

citesync skips manifests of packages nobody installs: a private package.json, a
pyproject.toml without `[build-system]` or `[project]`, and a virtual Cargo
workspace. It neither compares them nor picks one as the source, unless you name
it as the source. See
[supported files](formats.md) for what each reader takes from a file.

citesync refuses symlinks. Name the real file instead.

## Managed outputs

`write` only creates or replaces the paths listed under `[managed]`. Each value
names the renderer that makes the file from the source:

| Renderer | Output |
| --- | --- |
| `codemeta-3.0` (or `codemeta`) | codemeta.json with the CodeMeta 3.0 context |
| `codemeta-4.0` | codemeta.json with the CodeMeta 4.0 context |
| `cff` | CITATION.cff |
| `zenodo` | .zenodo.json |
| `bibtex` | biblatex-software `@software` entry |
| `ris` | RIS `COMP` record |

A managed file is made again whole from the source. Anything in it the renderer
can't derive from the source is lost, such as a note added by hand. Run
`citesync write --dry-run` before the first write to see what changes.

Rules for managed paths:

- Give exact paths: no globs, backslashes, `.` or `..` segments, and no `.git` or
  another name for it, such as the Windows short name `GIT~1`.
- The source, `citesync.toml` and package manifests (`Cargo.toml`, `pyproject.toml`,
  `package.json` and other build files) can't be managed outputs.
- Two outputs can't share a path, even one that differs only in case.
- Create the parent directory of a nested output first. Otherwise `write` exits 3
  with `has no parent directory`.

A managed file is not compared as an authored file. `check` reports it as
`export-stale` when it is missing or differs from what the renderer makes.

## CodeMeta 4.0

The `codemeta-3.0` renderer won't replace an existing CodeMeta 4.0 file, so a
write can't downgrade it by accident. `check` and `write` stop with exit 3 instead.
Use `codemeta-4.0` to keep 4.0, or pass `--migrate-codemeta` to replace it with 3.0.

## Cargo workspaces

A `Cargo.toml` with fields set to `{ workspace = true }` takes those values from
its workspace manifest. citesync looks for the workspace in the parent
directories, or at `package.workspace` when it is set. To name the workspace
manifest yourself, pass `--cargo-workspace path/to/Cargo.toml`. The workspace
manifest is read, never compared or written.
