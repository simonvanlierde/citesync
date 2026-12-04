# Citation exports

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

`citesync export` prints a citation from local metadata. Use
[`citesync cite`](cite.md) for a DOI, arXiv ID or public GitHub repository.

```sh
citesync export --format bibtex
```

## Keep exports up to date

List the files you want to commit in [citesync.toml](config.md):

```toml
exports = ["CITATION.bib", "citation.csl.json"]
```

The suffix selects the format. `citesync write` creates or replaces these files.
Edit the source, not the generated copy. `citesync check` reports a missing or
stale export as [`export-stale`](rules.md#export-stale).

| Suffix | `--format` | Output |
| --- | --- | --- |
| `.bib` | `bibtex` | biblatex-software `@software`. Includes `url` and `year` for BibTeX styles. |
| `.csl.json` | `csl-json` | CSL-JSON `software` record for [Pandoc](pandoc.md) or Zotero. |
| `.apa.txt` | `apa` | APA 7 software reference. Links the DOI, or the repository if no DOI is available. |
| `.jsonld` | `jsonld` | schema.org `SoftwareSourceCode` for a website's structured data. |
| `.datacite.xml` | `datacite` | DataCite Metadata Schema 4.7. Requires a title, DOI, author, publisher and release year. |
| `.ris` | `ris` | RIS `COMP` for reference managers. |
| `.enw` | `endnote` | EndNote tagged `Computer Program` for reference managers. |

For DataCite XML, set `publisher` in codemeta.json to a name or an Organization
with a name. From a list, citesync uses the first organization. An unusable
required value gives exit 3 on export or `export-stale` on check. DataCite XML
uses `Software` for the resource type and `Other` for contributor types. It
does not translate contribution roles or include the SWHID. A source repository from your
project metadata is written as a related identifier. A DOI landing page alone does not identify a
repository when reading DataCite REST metadata.

RIS and EndNote cannot distinguish organizations from people. Review a name
with a comma after importing it into your reference manager.
BibTeX and CSL-JSON use the title without its subtitle for the citation key.
For example, `radiumatlas: Turn lab radiation readings into maps and charts` gives `radiumatlas`.

## Citation files

Use `--format cff`, `--format codemeta` or `--format zenodo` to print
CITATION.cff, codemeta.json or .zenodo.json. **Do not redirect output to an
input file.** The shell empties the file before citesync can read it.

```sh
citesync export --format cff > citation-preview.cff
```

A CFF preview uses the same inputs as [`citesync init`](init.md) and can work
without an existing CITATION.cff. It stops on unreadable inputs. For CodeMeta
and Zenodo previews, the source must exist and be readable. An unreadable
non-source file does not supply fallback values. Use `citesync check` to see
unreadable files and disagreements.

All three previews combine keywords from the available software metadata. They
can use other files for missing fields, unlike [creation by `write`](write.md#create-citation-files),
which uses only the source. A preview is not a guarantee that your files agree.
Omitted values are reported on stderr. CodeMeta can retain
[contribution roles](contributions.md), while other exports report that they
leave those roles out.

To manage these files in your repository, use `init` to create CITATION.cff.
List codemeta.json and .zenodo.json under `files`, not `exports`, to create
or update them with `write`.

## Where the values come from

Export uses the source first. A field the source lacks, such as a DOI for
pyproject.toml, comes from the first other software file with that field.
Derived dataset files do not supply fallback values. An RO-Crate or Croissant
file can supply values if you explicitly select it as the source.

Use `YYYY`, `YYYY-MM` or `YYYY-MM-DD` for the release date. JSON-LD keeps the
date as written. Other bibliography exports omit an unusable date, while
DataCite XML requires a usable release year.
