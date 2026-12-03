# Supported files

Reading, updating and creating a file are separate operations:

| File | Read and compare | Update an existing file | Create a new file |
| --- | --- | --- | --- |
| CITATION.cff | Yes | Supported fields | `citesync init` |
| codemeta.json | Yes | Supported fields | `citesync write`, when listed in `files` |
| .zenodo.json | Yes | Supported fields | `citesync write`, when listed in `files` |
| Dataset CodeMeta (`dataset.codemeta.json` or configured path) | Yes, shared source fields and dataset licence | Shared fields and Dataset type | `citesync write`, when configured ([dataset guide](datasets.md)) |
| pyproject.toml | Yes, `[project]` metadata | Selected fields, opt-in | No |
| Cargo.toml | Yes, package metadata | Selected fields, opt-in | No |
| package.json | Yes, npm package metadata | Selected fields, opt-in | No |
| composer.json | Yes, PHP Composer metadata | Never | No |
| pom.xml | Yes, static Maven project metadata | Never | No |
| typst.toml | Yes, Typst package metadata (`[package]`) | Selected fields, opt-in | No |
| _extension.yml / _extension.yaml | Yes, a Quarto extension's `title`, `version` and `author` | Selected fields, opt-in | No |
| DESCRIPTION | Yes, static R package metadata | Never | No |
| Project.toml / JuliaProject.toml | Yes, Julia metadata | Never | No |
| PKG-INFO / METADATA | Yes, Python Core Metadata | Never | No |
| ro-crate-metadata.json | Yes, an RO-Crate 1.3 root dataset | Never | No, [sourceledger](https://github.com/simonvanlierde/sourceledger) `release` makes it |
| croissant.json | Yes, a Croissant 1.1 dataset | Never | No, sourceledger `release` makes it |
| Exports: `.bib`, `.csl.json`, `.apa.txt`, `.jsonld`, `.datacite.xml`, `.ris`, `.enw` | Compared whole with what the source gives | Made again whole | `citesync write`, when listed in `exports` ([exports](export.md)) |

At the repository root, `check` discovers citation files, pyproject.toml, Cargo.toml, package.json, Typst and Quarto manifests, and dataset files. Use the other readers as explicit sources. Composer and Maven files can also be listed under [`manifests`](config.md). The dataset CodeMeta file is derived, not a source.

Use [`init`](init.md) to create CITATION.cff from package metadata. See [`write`](write.md) for what it can update and what it preserves.

## Dataset files

The [dataset guide](datasets.md) shows how to write dataset CodeMeta and check RO-Crate and Croissant files produced by sourceledger.

For RO-Crate, citesync reads the `@graph` entry with `@id` `./` and resolves references within that graph. A crate without that root, such as a detached crate whose root is a URL, is [unreadable](rules.md#unreadable). A DOI can be a string, an `@id`, or a PropertyValue's `url` or `doi:` value.

Unresolved person references, licence entities with a local `@id` like `#license`, keywords given as DefinedTerm references and Croissant keys prefixed with `sc:` are not compared. The [pinned mapping](decisions/0002-vendored-mapping.md) defines the fields each reader uses.

## Plugin manifests

citesync reads a Typst package's name, version, authors, licence, description, repository and keywords. It reads a Quarto extension's title, version and single author. An author list makes a Quarto extension manifest unreadable. List nested plugin manifests explicitly:

```toml
manifests = ["typst/typst.toml", "quarto/_extensions/radiumatlas/_extension.yml"]
write-manifests = ["version"]
```

This checks both files and lets write update versions. It does not generate complete package manifests.

## Python distribution metadata

Use an extracted sdist PKG-INFO or wheel METADATA as an explicit source. No package build, import, archive extraction or setup.py execution runs:

```sh
citesync init --source radiumatlas.egg-info/PKG-INFO
citesync write --source radiumatlas.egg-info/PKG-INFO
```

List codemeta.json and .zenodo.json in `files` when creating them. Distribution metadata is not discovered automatically or accepted as a writable manifest; its bytes stay unchanged. The browser accepts either filename, detects pasted headers as METADATA and generates the same citation outputs.

The [Python Core Metadata](https://packaging.python.org/en/latest/specifications/core-metadata/) reader accepts UTF-8 metadata up to 1 MB, in versions 1.0, 1.1, 1.2 and 2.1 to 2.6. It requires Name and Version. Malformed headers, conflicting single values or Project-URL labels, and invalid License-Expression values are errors.

- The reader uses Summary as the description. For the repository URL, it tries Project-URL labels in this order: source, repository, sourcecode, github. If none are present, it uses Home-page. Label matching ignores case, punctuation and spaces.
- Named Author-email contacts can add to Author. Email-only contacts and Maintainer do not supply author names. Separate names with commas and quote an individual name containing a comma, such as `"Sun, Junyi"`. Review any inferred name splits.
- A legacy License header is imported only if it is valid SPDX. Unusable licence text and private LicenseRef values produce a [`metadata-omitted`](rules.md#metadata-omitted) notice. No DOI or ORCID is inferred.

Use the [release metadata guide](release-metadata.md) to compare the metadata from both distribution files.

## Composer import

Run `citesync init --source composer.json`, or open the file in the playground. The [Composer](https://getcomposer.org/doc/04-schema.md) reader uses named authors, a single licence or list of alternatives, and `source.url` or `support.source` for the repository. It also reads an explicit version or release date. No Composer scripts run.

## Maven import

Run `citesync init --source pom.xml`, or open the file in the playground. The [Maven](https://maven.apache.org/pom.html) reader uses the POM's name, description, developers, contributors and SCM URL. It reads absolute HTTP, HTTPS, FTP and SFTP licence URLs and falls back to the version in the parent declaration. It skips values that need Maven interpolation and never loads the parent POM or runs a build.

## R and Julia imports

Pass `citesync init --source DESCRIPTION` or `citesync init --source Project.toml`, or open either file in the playground. JuliaProject.toml is an alias for Project.toml. The readers parse static metadata and do not run project code.

For R, the citation name is `Package: Title`, or `Package` alone if Title is missing. The reader accepts UTF-8 or ASCII, ISO dates and identifiable repository URLs, not a homepage as a fallback.

Use `Authors@R` with literal `person()` calls, optionally joined with `c()`. Given and family names can be strings or string vectors. Use named email, role and comment arguments. `comment = c(ORCID = "...")` preserves an ORCID. `aut` makes an author, and `ctb` without `aut` makes a contributor. `cre` alone does not make an author. Free-text Author and Maintainer fields are not imported, and expressions such as `paste()` are not evaluated.

R's common GPL, LGPL, AGPL and BSD forms are normalized to SPDX. Ambiguous licences, LicenseRef values, terms like `+ file LICENSE` and non-ISO dates are omitted with a notice.

Julia reads string authors and CFF-shaped person or entity tables, including name particles and ORCIDs. Name, version and authors may be absent. Licence and description keys are not imported, and the package UUID is not treated as a DOI.

See [Writing R Extensions](https://cran.r-project.org/doc/manuals/r-release/R-exts.html#The-DESCRIPTION-file) and the [Julia project file reference](https://pkgdocs.julialang.org/v1/toml-files/).
