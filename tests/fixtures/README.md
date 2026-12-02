# Test fixtures

`SOURCES.txt` records the repository, commit, path and SHA-256 for each copied
metadata file. The copies keep their original licences.

Each directory has two sets of expectations. `cases.json` lists the findings from
the comparison rules. `record.json` gives the expected parsed CodeMeta fields,
with bare ORCID iDs and normalized whitespace. Review both against the rules
when the behavior changes.

The synthetic all-agree set checks that npm contributors are not read as authors
and that the Zenodo reader picks the repository URL even if a paper DOI comes first.
`test_check.py` introduces one disagreement at a time in a copy.

- simonvanlierde/sourceledger: MIT
- simonvanlierde/credit-matrix: MIT
- simonvanlierde/jsonvet: MIT
- CMLPlatform/r9lab: AGPL-3.0
- simonvanlierde/project-templates: MIT
