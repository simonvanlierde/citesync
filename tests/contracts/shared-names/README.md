# Shared structured-name cases

These are unchanged copies of CRediT Matrix's `conformance/names/people-v2.json` and
`real-names-v1.json`. `SOURCE.json` records each file's source path, Git blob revision and SHA-256.
The revision identifies file content, not a release or commit.

To update, review the canonical cases, copy the JSON without reformatting, and record
`git hash-object <file>` and `sha256sum <file>` in `SOURCE.json`.
The tests verify both hashes. Update all three repositories together.

Structured name fields are authoritative. Display names alone do not establish family order.
Each tool keeps its own validation rules; a normalized ORCID is not necessarily checksum-valid.

The files are copied under CRediT Matrix’s MIT license, retained in `LICENSE`. The names in
`real-names-v1.json` come from CC BY articles; each article's PMC id and licence are in the file.

Citesync preserves the source Unicode spelling and compares names in NFC. The canonical
`codemeta` expectations describe normalized identity, not a required rewrite of source text.
