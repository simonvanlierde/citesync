# Carry contribution records through citation files

A CodeMeta document can hold people and contribution roles. Citesync compares the
people across files and preserves the roles in CodeMeta. It does not translate a
CRediT role into a Zenodo contributor type.

## The record each tool supplies

| Tool or format | Supplies or preserves | Limit |
| --- | --- | --- |
| CRediT Matrix (main) | Linked `Person` and `Role` records for authors and non-author contributors | People without ORCIDs use document-local identifiers; keep native Matrix JSON for contribution scores |
| CodeMeta | Separate author and contributor people, plus roles | Each role needs its linked Person; keep the original CRediT Matrix project file for scores |
| citesync | Reads people using the pinned codemeta-drift mapping; preserves existing role objects and extra person metadata | It cannot create missing identity information or choose a Zenodo contributor type |
| CITATION.cff | Authors, name parts and available ORCIDs | No general contributor list or CRediT role slot |
| .zenodo.json | Creators, typed contributors and existing affiliations | Its contributor types are a different vocabulary from CRediT |

CodeMeta 3 defines `type` and `id` as aliases of `@type` and `@id`.
Citesync reads either spelling for people. When correcting an existing person's
ORCID, it keeps the existing key spelling. Other person identifiers, such as
profile URLs, fragments and blank-node identifiers, are not ORCIDs. Writes keep
these identifiers and refuse to remove a person if that would discard them.
It preserves unknown role URLs too.

The [merged Matrix exporter](https://github.com/simonvanlierde/credit-matrix/pull/185)
returns an attribution fragment with linked people and roles. Merge that fragment
into a software CodeMeta document. Local identifiers link roles within that document;
they do not establish a persistent identity across documents. This producer change
is on Matrix main; use a release that includes it before relying on published packages.

[Matrix's integration test](https://github.com/simonvanlierde/credit-matrix/tree/a8a55c648bbb45862d60fbdbd6d51cd75eea3cc3/integrations/codemeta)
runs its built CLI against citesync revision `2a95043`, which includes the
codemeta-drift 0.4.0 mapping. Use citesync 0.3.0 or later for the required identity fixes.
The test verifies linked people, role preservation, author/contributor separation,
repeat-write idempotence and explicit gaps for missing Zenodo contributor types.
It does not validate a Zenodo deposit.

## Run the checked example

From a development checkout, run:

```sh
uv run pytest tests/test_contribution_contract.py
```

The [example files](../tests/contracts/contributions/README.md) contain one author
with an ORCID and a software role, one author without an ORCID, and a non-author
contributor with an existing Zenodo type. Name parts include a particle, a hyphen
and non-ASCII characters.

The tests launch the installed CLI against copies in temporary directories. They
compare the written people with hand-checked expected values and verify that a
second write changes nothing. They also check a CodeMeta target rewritten from
CFF, role preservation, correction of an aliased `id`, and a warning for a role
whose linked Person was removed.

A new Zenodo contributor without a chosen type remains a reported mismatch;
write leaves that contributor list intact. Set
[`zenodo-contributor-type`](config.md) to supply a default for new contributors.
An existing empty target list opts in; an absent list stays absent. A passing check
does not establish that every contribution has reached every format.

The hand-written fixture checks the citesync boundary without installing Matrix.
The existing [playground CI job](../.github/workflows/pages.yml) also runs the
Matrix integration tests using `credit-matrix@0.11.0`, pinned in `package.json`
and `pnpm-lock.yaml`. Run the same check locally:

```sh
pnpm install --frozen-lockfile
uv run --frozen pytest tests/test_matrix_consumer.py
```

These tests use Matrix's native roster and hand-checked attribution expectation,
plus the existing target expectations. They check linked people and roles,
local identities, idempotence and explicit Zenodo contributor types. The
[fixture notes](../tests/contracts/contributions/README.md) record provenance.
This checks citation files, not a live Zenodo deposit.

## Worked example: one record, every output

`just contribution-example` copies the checked fixture into a temporary directory and runs
`check`, `write` and a second `write`. The fixture's CITATION.cff and .zenodo.json
carry the abbreviated name `M.`; CodeMeta, the source, has `Marie`.

```text
$ citesync check        # exit 1: author-mismatch in CITATION.cff and .zenodo.json
$ citesync write        # wrote .zenodo.json, wrote CITATION.cff
$ citesync write        # 0 fixed: no diff on the second run
```

```diff
--- before/CITATION.cff
+++ after/CITATION.cff
-  - given-names: M.
+  - given-names: Marie
--- before/.zenodo.json
+++ after/.zenodo.json
-      "name": "Skłodowska-Curie, M.",
+      "name": "Skłodowska-Curie, Marie",
```

codemeta.json does not change, so the `Role` for the first author stays there only.
Changing the source (for example `version`) makes `check` fail again until `write` copies it.
`tests/test_contribution_example.py` covers the repeat write, the failing check and the
losses below.

### What each output cannot hold

The CodeMeta input holds two authors, one `Role` with the CRediT `software` URL, and one
non-author contributor with an affiliation. Citesync converts none of these across formats.

| Output | Role (CRediT URL) | Non-author contributor | Affiliation | Reported by citesync |
| --- | --- | --- | --- | --- |
| codemeta.json (source) | kept | kept | kept | not applicable |
| CITATION.cff | dropped | dropped | dropped | roles only (`leaving out roles`) |
| .zenodo.json | dropped | kept with its hand-set `DataManager` type | kept | `leaving out roles`; `export --format zenodo` also says `leaving out contributor` when the type is missing |
| `export` jsonld | dropped | kept | dropped | roles only (`leaving out roles`) |
| `export` bibtex, ris | dropped | dropped | dropped | roles only (`leaving out roles`) |

`write` and `export` report each dropped role; a dropped non-author contributor or affiliation
is still silent. [ADR 0005](decisions/0005-vocabulary-blind-roles.md) explains why citesync does
not map roles.

### Versions and hashes in this example

| Item | Value |
| --- | --- |
| codemeta-drift mapping | tag `v0.11.0-dev`, commit `d49a4b1c315b2d7a90af14880a18702c4fa82126` |
| mapping-local.json | `1de40697dde28dbcc4b75a8e77cc086228894022b3767b96a0abbe7740d7ced7` |
| mapping-4.0.json | `0d67da5f42490009496eff379ad9e520b9c53dc36075ea907c2f1f18e44bd94c` |
| mapping.schema.json | `7cb67cc7e623d76372f3859b895f2bea4d9ab8a9dbbe8647fae2aa24125dd35d` |
| mapping-vectors.json | `35d58f8afa99663d5309d170924335c4c07f3241416c7119d1dc7a3f4024b87c` |
| CRediT Matrix inputs | commit `a8a55c648bbb45862d60fbdbd6d51cd75eea3cc3`, `credit-matrix@0.11.0` |
| codemeta.json (fixture) | `fa4d64ea720915fdb3e9cd3dd1a30accb5cf8fa389601ee268e1ddd82569cba2` |
| matrix-roster.json | `65d930d8c62987f88d3751f9206cfb3a1541838befd90ae79b81d67a807045fb` |
| matrix-attribution.json | `5f7283afd7d9c6215c0776bacf2f57798ba9143075d8adba835ceec206bee4d0` |

A test fails when these values drift from `MAPPING_SOURCE` or the fixture files.
Update both together.

### The site's metadata reader

The site's `scripts/codemeta.mjs` (`parseCodemeta`, site commit
`3d76d409e4653179cfec79686992ceb162cf1098`) needs only Node and runs offline. On the
fixture's codemeta.json it returns:

```json
{"name":"Example microscopy tools","author":[{"givenName":"Marie","familyName":"Skłodowska-Curie"},{"givenName":"Antonie","familyName":"van Leeuwenhoek"}],"version":"1.0.0"}
```

It skips `Role` objects and drops ORCIDs, contributors and affiliations: the card needs
only names, date, version, DOI and licence. This run is manual; no test here imports
the site's code. A gallery export is not connected: its schema and owner are not agreed.
