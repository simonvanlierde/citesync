# How people carry over

citesync compares the authors and contributors in each file with the source and
copies them into the outputs it makes. It doesn't assign or translate
contribution roles. See the [role decision](decisions/0005-vocabulary-blind-roles.md).

## What each output keeps

| Output | Authors | Contributors | ORCID | Affiliation | CodeMeta Role entries |
| --- | --- | --- | --- | --- | --- |
| codemeta.json | Kept | Kept | Kept | Dropped | Dropped |
| .zenodo.json | Kept | Kept, with no contributor type | Kept | Dropped | Dropped |
| CITATION.cff | Kept | Dropped | Kept | Dropped | Dropped |
| `jsonld` export | Kept | Kept | Kept | Dropped | Dropped |
| BibTeX, RIS, CSL-JSON | Kept | Dropped | Dropped | Dropped | Dropped |

A managed output is made again whole, so anything in this table that it drops is
lost from that file. Keep a file out of `[managed]` if you maintain those details
in it by hand.

Zenodo needs a `type` for each contributor. Add it to .zenodo.json yourself before
a release, and don't list that file under `[managed]`.

## Person identifiers

A CodeMeta person's `@id` must be an ORCID URL. citesync can't read a file whose
people use a local identifier such as `#marie` or `_:b0`. `export` and `generate`
stop with `invalid ORCID`, and `check` reports the file as `unreadable`. Remove
local identifiers, and the Role entries that point at them, before you use the file
with citesync.

[How values compare](check.md#how-values-compare) explains when two people match.
