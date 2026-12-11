# Carry contribution records through citation files

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

citesync compares the people in citation files and keeps existing Role entries in CodeMeta. It never uses a CRediT role to choose a Zenodo contributor type.

## The record each tool supplies

[CRediT Matrix](https://github.com/simonvanlierde/credit-matrix) exports linked `Person` and `Role` records to merge into a software CodeMeta document. Keep the Matrix project file for contribution scores. Local identifiers link roles to people within the document. They are not persistent identifiers.

citesync reads CodeMeta `id` and `type` as aliases of `@id` and `@type`. A correction keeps the identifier key already in use. Profile URLs, fragments and blank-node identifiers are not ORCIDs. A write that would discard one of those identifiers leaves the people list for you to edit.

For a new Zenodo contributor, supply the type yourself or set the [`zenodo-contributor-type` default](config.md). Without a type, write leaves a mismatch for you to resolve. See [how write updates people](write.md#authors-and-contributors).

## Run the checked example

Run `just contribution-example` from a checkout of
[v0.10.0](https://github.com/simonvanlierde/citesync/tree/v0.10.0).
This Python-release example copies the [test fixture](../tests/contracts/contributions/README.md)
to a temporary directory, runs check and write, and verifies that the second write
changes nothing.

## Worked example: one record, every output

The CodeMeta source spells an author's given name `Marie`. CITATION.cff and .zenodo.json use `M.`. Check reports `author-mismatch` in both files. Write uses the shared ORCID to update both names without discarding unrelated person fields. The CodeMeta source is unchanged.

### What each output cannot hold

| Output in this example | CRediT role | Non-author contributor | Contributor affiliation |
| --- | --- | --- | --- |
| codemeta.json (source) | Kept | Kept | Kept |
| CITATION.cff | Omitted | Omitted | Omitted |
| .zenodo.json (updated) | Omitted | Kept with its existing `DataManager` type | Kept |
| `export --format jsonld` | Omitted | Kept | Omitted |
| BibTeX and RIS exports | Omitted | Omitted | Omitted |

Writes or exports that omit roles report `leaving out roles`. A Zenodo export also reports contributors it omits for lack of a type. Other omissions may be silent. A passing check does not show that every contribution reached every format or that Zenodo will accept a deposit. See the [role decision](decisions/0005-vocabulary-blind-roles.md).
