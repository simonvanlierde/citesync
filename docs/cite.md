# Cite a DOI, arXiv ID or GitHub repository

`citesync cite` looks up public metadata. To cite a local project, use
[`citesync export`](export.md) instead.

```sh
citesync cite 10.7717/peerj.4375 --format csl-json
citesync cite arxiv:2205.01833v1 --format ris
citesync cite https://github.com/simonvanlierde/citesync --format bibtex
```

BibTeX is the default. BibTeX, CSL-JSON and RIS support papers, preprints,
software and datasets. CFF and CodeMeta support software and datasets. CFF
requires a title and at least one named author.

- For an exact release, use its version DOI. A concept DOI identifies a
  different record. DOI lookups use Crossref and DataCite.
- For an exact preprint version, include the arXiv version suffix. To cite
  the published paper, look up its DOI separately.
- A GitHub URL reads the root CITATION.cff or codemeta.json at the default
  branch's current commit. Add `--preferred` to cite the separate
  `preferred-citation` in a CFF that supplies one.

Review imported author names. For an arXiv preprint, citesync tries DataCite
for structured names. If a name is still one string, citesync splits only
two-word names and leaves known group names whole. It can still split a group
name it does not recognize.

A DataCite name without a name type, such as "Example, Ada", is split at the
comma only when it reads as a person's.

Titles, container titles, descriptions and publishers come out as plain text:
citesync drops HTML, JATS and MathML tags and decodes entities. A superscript or
subscript loses its position, so check titles with formulas or powers.

## Inspect authors and references

```sh
citesync cite 10.7717/peerj.4375 --json --openalex W2741809807
```

`--json` includes the normalized work, citation, notes and provenance in the
[JSON report](output.md#other-commands). Provenance records the mapping and each provider
URL, retrieval time and response hash. Crossref's deposited CRediT roles
describe that work. Crossref licence entries stay in the captured response
rather than becoming one licence for the work.

`--openalex` adds evidence for a matching DOI or arXiv ID. The reference
list keeps printed text, source DOI and OpenAlex match separate. Unmatched
references stay in the list. Review author identities and observed roles
before copying assignments to a roster. A matching name on another work is
not proof of identity. You can also pass an OpenAlex work ID as the main
identifier if it resolves to a DOI or arXiv ID.

## Replay a citation offline

```sh
citesync cite 10.7717/peerj.4375 --save-responses citation-capture
```

Use a new directory. Check each provider's reuse terms before sharing the
captured responses.

```sh
citesync cite 10.7717/peerj.4375 --replay citation-capture
```

To replay a capture downloaded from the Playground or returned by the API,
pass the capture JSON file to `--replay`. The Playground can download captures
but not replay them. To save a CLI capture as a file, take the `capture` object
from the JSON report:

```sh
citesync cite 10.7717/peerj.4375 --json --capture | jq .capture > citation-capture.json
citesync cite 10.7717/peerj.4375 --replay citation-capture.json
```

Replay checks each response against its hash in the capture manifest. It also
checks that the capture's primary read mapping matches `mapping-local.json` in
this build. These checks do not prove that the manifest or bytes came from the
named providers. Replay uses the current engine and write mappings, so the same
verified capture can render differently in a different release.
Keep the manifest and response files together with their original filenames.
Use the same identifier and lookup options. You can change `--format`
without making a network request. To archive a response with Sourceledger,
[record the file using its original URL and retrieval time](https://simonvanlierde.com/sourceledger/recipes.html#record-a-file-another-tool-downloaded).

## Exit codes

- `0` prints a citation.
- `2` means invalid arguments or an unsupported identifier.
- `3` means lookup or rendering failed. This includes a missing record,
  unavailable provider, unsupported combination of work and output format,
  or invalid capture.
