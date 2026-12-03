# Cite software with Pandoc or Quarto

Generate `citation.csl.json` with [`citesync export`](export.md) or download it from the [playground](https://simonvanlierde.com/citesync/). Use the entry's `id` in Markdown, for example `[@radiumatlas]`. A BibTeX export works too.

With Pandoc:

```sh
pandoc paper.md --citeproc --bibliography citation.csl.json -o paper.html
```

With Quarto, set the bibliography in the document's front matter:

```yaml
bibliography: citation.csl.json
```

See [Pandoc's bibliography guide](https://pandoc.org/MANUAL.html#specifying-bibliographic-data) for other formats. No citesync filter is needed.
