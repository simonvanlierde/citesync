# Test fixtures

The [v0.10.0 fixture directory](https://github.com/simonvanlierde/citesync/tree/v0.10.0/tests/fixtures)
holds the repository snapshots, expected records and findings for the Python CLI.
Its `SOURCES.txt` records each copied file's repository, commit, path and SHA-256.

The Rust tests use [their own fixtures](../../crates/core/tests/planner.rs).
