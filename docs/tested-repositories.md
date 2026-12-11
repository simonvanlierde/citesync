# Tested on real repositories

The v0.10.0 Python tests ran citesync against metadata snapshots from sourceledger, credit-matrix, jsonvet, r9lab and project-templates. [Fixture notes](../tests/fixtures/README.md) link the inputs to their sources and explain where to find expected findings and exit codes.

For example, the credit-matrix fixture has a longer title in CITATION.cff than in codemeta.json. The jsonvet fixture uses `lint` in Cargo.toml and `linter` in CITATION.cff. Both differences failed check. The r9lab fixture passed while skipping its private package.json and pyproject.toml without a build system.
