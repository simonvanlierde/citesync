# Shared structured-name cases

These files come from CRediT Matrix under the [MIT licence](LICENSE). `SOURCE.json`
records each source path, Git blob revision and SHA-256.

To update the fixtures, copy the files unchanged. Update the pins with
`git hash-object <file>` and `sha256sum <file>`. The tests verify both hashes.

Structured name fields are authoritative. Display names alone do not establish
family name order. citesync preserves the source's Unicode spelling and compares
names in NFC. A normalized ORCID is not necessarily checksum-valid.

`real-names-v2.json` stores PubMed Central locations, hashes and licences, not the
names. Run `uv run --script tests/contracts/shared-names/fetch_real_names.py` to
fetch the names into the fixture's `.cache/` directory. CI fetches them before the
Python tests. Locally, the real-name test skips if the cache is absent.
