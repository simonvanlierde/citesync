# How people carry over

citesync compares the authors and contributors in each file with the source and
copies them into the outputs it makes. It doesn't assign or translate
contribution roles. See the [role decision](decisions/0005-vocabulary-blind-roles.md).

## What each output keeps

| Output | Authors | Contributors | ORCID | Affiliation | CodeMeta Role entries |
| --- | --- | --- | --- | --- | --- |
| codemeta.json | Kept | Kept | Kept | Dropped | Dropped |
| .zenodo.json | Kept | Kept, with type `Other` | Kept | Dropped | Dropped |
| CITATION.cff | Kept | Dropped | Kept | Dropped | Dropped |
| `jsonld` export | Kept | Kept | Kept | Dropped | Dropped |
| BibTeX, RIS, CSL-JSON | Kept | Dropped | Dropped | Dropped | Dropped |

A managed output is made again whole, so anything in this table that it drops is
lost from that file. Keep a file out of `[managed]` if you maintain those details
in it by hand.

Zenodo needs a `type` for each contributor. citesync writes `Other`, as DataCite XML
does, and never derives a type from a contribution role. To give a contributor a
more specific type, edit .zenodo.json yourself and don't list that file under
`[managed]`.

## Person identifiers

citesync reads a CodeMeta person's `@id` as an ORCID only when it is an ORCID iD.
It reads a file whose people use a local identifier such as `#marie` or `_:b0`, as
CRediT Matrix writes it, and leaves that identifier out of the outputs it makes.
A CodeMeta output keeps another IRI as the person's `@id`.

[How values compare](check.md#how-values-compare) explains when two people match.
