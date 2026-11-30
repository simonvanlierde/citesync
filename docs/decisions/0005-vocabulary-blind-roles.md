# 0005. citesync keeps contribution roles intact and does not interpret them

- Status: accepted
- Date: 2026-10-29

## Context

CodeMeta can hold people with contribution roles, and CRediT is a common role vocabulary. Zenodo has its own contributor types, a different list. Any CRediT-to-Zenodo mapping loses meaning.

## Decision

citesync stays blind to role vocabularies. CRediT lives in [credit-matrix](https://github.com/simonvanlierde/credit-matrix), which prints CodeMeta `Role` objects. citesync compares the people, and preserves existing `Role` objects and their `roleName` values (a credit.niso.org URL for CRediT).

There is no CRediT-to-Zenodo mapping. A new Zenodo contributor gets its type from the `zenodo-contributor-type` config key, or stays for a hand edit.

## Consequences

- `write` never removes or renames a role in an existing codemeta.json.
- CITATION.cff, .zenodo.json and the citation exports have no field for a role, and a new codemeta.json gets only the people. `write` and `export` say so each time they make one of these files from a codemeta.json with roles.
- Zenodo contributors need one configured type or a manual edit.
- The checked people and role contract is in [Contributions](../contributions.md).
