# Citation exports

`citesync export` prints a citation made from one metadata file. Use
[`citesync cite`](cite.md) for a DOI, arXiv ID or public GitHub repository.

```sh
citesync export CITATION.cff --format bibtex
```

Pass `-` instead of a file to read CodeMeta from stdin. `--json` wraps the text in
a [JSON report](output.md#other-commands). The input can be any file the
[readers](formats.md) support.

| `--format` | Output |
| --- | --- |
| `bibtex` | biblatex-software `@software`. Includes `url` and `year` for BibTeX styles. |
| `csl-json` | CSL-JSON `software` record for [Pandoc](pandoc.md) or Zotero. |
| `apa` | APA 7 reference. Links the DOI, or the repository if there is no DOI. |
| `jsonld` | schema.org `SoftwareSourceCode` for a website's structured data. |
| `datacite` | DataCite Metadata Schema 4.7 XML. Needs a title, DOI, author, publisher and release year. |
| `ris` | RIS `COMP` record for reference managers. |
| `endnote` | EndNote tagged `Computer Program` record. |
| `cff`, `codemeta`, `codemeta-3.0`, `codemeta-4.0`, `zenodo` | A CITATION.cff, codemeta.json or .zenodo.json made from the file. `codemeta` is 3.0. |

When a CITATION.cff has a `preferred-citation`, the formats you paste into a paper
(`bibtex`, `ris`, `csl-json`, `apa` and `endnote`) cite that work, for example as
`@article`, `JOUR` or `Journal Article`. The metadata records (`jsonld`, `datacite`,
`cff`, `codemeta` and `zenodo`) describe the software itself; CFF and CodeMeta
keep the preferred work alongside it. A preferred citation
of a type citesync can't cite, such as `book` or `report`, falls back to the
software, and `generate` notes it.

DataCite XML takes the publisher from codemeta.json, as a name or an Organization
with a name. Without one, export stops with exit 3 and says what is missing.
RIS and EndNote can't tell organizations from people, so review a name with a
comma after you import it.

To get every format at once, run `citesync generate FILE`. It prints them in one
[JSON document](output.md#other-commands) and leaves out any format the file
can't supply, with a note that says why.

## Citation files

`--format cff` prints the CITATION.cff that citesync would make from a package
manifest. Check the author name splits before you commit it.

```sh
citesync export pyproject.toml --format cff > CITATION.cff
```

**Don't redirect the output to the file you export from.** The shell empties the
file before citesync reads it.

## Keep exports up to date

To commit a BibTeX or RIS file and keep it in step with the source, list it under
`[managed]` in [`citesync.toml`](config.md#managed-outputs):

```toml
source = "CITATION.cff"

[managed]
"CITATION.bib" = "bibtex"
"citation.ris" = "ris"
```

`citesync check` then reports a missing or stale file, and `citesync write`
replaces it. Edit the source, not the generated file. Other export formats can't
be managed outputs: generate them in your release steps instead.
