# Shared structured-name cases

These are unchanged copies of CRediT Matrix's `conformance/names/people-v4.json`,
`real-names-v2.json` and `fetch_real_names.py`. `SOURCE.json` records each file's source path, Git blob revision and SHA-256.
The revision identifies file content, not a release or commit.

To update, review the canonical cases, copy the JSON without reformatting, and record
`git hash-object <file>` and `sha256sum <file>` in `SOURCE.json`.
The tests verify both hashes. Update citesync's parser rules and fixture pin together.

Structured name fields are authoritative. Display names alone do not establish family order.
Each tool keeps its own validation rules; a normalized ORCID is not necessarily checksum-valid.

The files are copied under CRediT Matrix’s MIT license, retained in `LICENSE`.
`real-names-v2.json` says where 2,376 real author names are (PMC id and author position) and holds a
hash of each, not the names. `uv run --script tests/contracts/shared-names/fetch_real_names.py` fetches
them from PubMed Central into `.cache/` beside it; CI does this before the tests, and elsewhere the
real-name test skips until you do. Each article's licence (CC BY or CC0) is in the file.

Citesync preserves the source Unicode spelling and compares names in NFC. The canonical
`codemeta` expectations describe normalized identity, not a required rewrite of source text.
