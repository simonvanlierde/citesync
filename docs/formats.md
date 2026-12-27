# Supported files

citesync reads metadata files as data. It never runs package code or a build.
Each file must be UTF-8 and at most 1 MB.

| File | Read and compare | Can be a managed output | Found by `check` |
| --- | --- | --- | --- |
| CITATION.cff | CFF 1.2.0 | Yes, `cff` | At the root |
| codemeta.json | CodeMeta 2.0, 3.0, 3.1 and 4.0 | Yes, `codemeta-3.0` or `codemeta-4.0` | At the root |
| .zenodo.json | Zenodo deposit metadata | Yes, `zenodo` | At the root |
| pyproject.toml | `[project]` metadata (PEP 621) | No | At the root |
| Cargo.toml | `[package]` metadata, with inherited workspace fields | No | At the root |
| package.json | npm package metadata | No | At the root |
| PKG-INFO, METADATA | Python Core Metadata | No | At the root |
| DESCRIPTION | R package metadata, with literal `Authors@R` | No | No |
| pom.xml | Maven project metadata | No | No |
| Project.toml, JuliaProject.toml | Julia package metadata | No | No |
| composer.json | Composer package metadata | No | No |
| _extension.yml, _extension.yaml | Quarto extension metadata | No | At the root |
| BibTeX, RIS | Not read | Yes, `bibtex` or `ris` | Only when managed |

`check` reads a file in a subdirectory only when [`citesync.toml`](config.md)
names it as the source or a managed output. The file's own name selects the
reader, so a nested `pkg/pyproject.toml` is read as a pyproject.toml.
Package manifests are always read-only.

`lint`, `export` and `generate` take the same files. `lint` also reads a JSON file
with any other name as CodeMeta. `export -` and `generate -` read CodeMeta from
stdin.

## Other package files

`check` doesn't pick up DESCRIPTION, pom.xml, Project.toml, JuliaProject.toml or
composer.json on its own. Name one with `--source` or `source` in
[`citesync.toml`](config.md), or pass it to `lint`, `export` or `generate`.

- DESCRIPTION: authors come from `Authors@R`, which may hold only literal
  `person()` and `c()` calls. The `Author` text isn't parsed. A person with no
  family name is read as an organisation.
- pom.xml: a POM with a DOCTYPE is refused. A value that holds `${...}` is left
  out, because citesync doesn't resolve Maven's model or read parent POMs.
- Project.toml: `name-particle` and `name-suffix` in an author table are not read.
- _extension.yml: `author` is one name. `_quarto.yml` is not read.

## Python distribution metadata

A wheel's METADATA or a source distribution's PKG-INFO can be the source or a
compared file. citesync reads Core Metadata versions 1.0, 1.1, 1.2 and 2.1 to 2.6
and needs `Name` and `Version`. It reads the headers only. It doesn't open the
archive, run `setup.py` or read the README in the description body.

A legacy `License` header that isn't valid SPDX is left out, and `lint` warns
with [`metadata-omitted`](rules.md#metadata-omitted). Set `License-Expression`
to keep the licence.

The [release metadata guide](release-metadata.md) shows how to check both files
of a built release against your citation files.
