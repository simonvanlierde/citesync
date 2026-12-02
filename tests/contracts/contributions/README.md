# Contribution contract fixture

The CLI tests copy the hand-written inputs into a temporary directory.
`expected.json` is an independent expectation for CFF and Zenodo. Do not generate
it from citesync output. The Role in `codemeta.json` follows
[CRediT Matrix's exporter](https://github.com/simonvanlierde/credit-matrix/blob/b39d3aa992c6779e701a87946cdbf527279e9a69/src/core/export/codemeta.ts).

A matching ORCID allows a name update without dropping an affiliation or a name
particle. A contributor stays a contributor, Zenodo keeps its `DataManager` type,
and no CodeMeta Role becomes a Person or supplies a Zenodo type.
See the [contribution guide](../../../docs/contributions.md) for what each format can keep.

The names, identities and affiliations are fictional combinations.
`0000-0002-1825-0097` is the published fictional Josiah Carberry ORCID. Keep missing
ORCIDs absent.

## Matrix producer inputs

`matrix-roster.json` and `matrix-attribution.json` come from
`src/core/__tests__/fixtures/export-codemeta{,.expected}.json` in CRediT Matrix
commit `a8a55c648bbb45862d60fbdbd6d51cd75eea3cc3`. Their MIT licence is in
`MATRIX-LICENSE`.

- `matrix-roster.json` SHA-256: `65d930d8c62987f88d3751f9206cfb3a1541838befd90ae79b81d67a807045fb`
- `matrix-attribution.json` SHA-256: `5f7283afd7d9c6215c0776bacf2f57798ba9143075d8adba835ceec206bee4d0`

Run `pnpm install --frozen-lockfile` and `just py-test tests/test_matrix_consumer.py`
to compare the pinned producer's output and run the conversion. The Matrix tests
skip without Node dependencies.
