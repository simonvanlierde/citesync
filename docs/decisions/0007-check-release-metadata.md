# 0007. Check the metadata that ships with a release

- Status: accepted
- Date: 2026-11-26

## Context

Citation files can agree in a checkout while the built package carries a different version or licence. Required-field checks also find gaps in existing citation files that `write` currently leaves for a maintainer to fill.

## Decision

Start with a CiteSync release. Use the existing read-only reader for Python distribution metadata to compare the wheel and source distribution with CiteSync's `CITATION.cff` and `codemeta.json`. Record that this checkout has no `.zenodo.json`. Include that file in later comparisons where the project supplies it. Check the required fields each format can carry. Record the input for each comparison, the pinned mapping version, and any values that differ or that a format cannot represent. Publish the commands and a before-and-after example so another project can repeat the check in CI.

Since [0009](0009-one-rust-core.md), `write` rebuilds each managed file whole from the source, so a field the source supplies and the mapping can represent is filled without a separate opt-in. `write --dry-run` shows the addition. Package manifests can't be managed outputs.

Run the pilot using the [single-source model](0001-pluggable-source.md). If a release still requires copying a fact by hand because different inputs own different fields, record that case before proposing per-field source selection.

## Consequences

- CiteSync reads metadata from artifacts produced by the project's existing build. The pilot uses extracted `METADATA` and `PKG-INFO` as inputs.
- Field locations come from [codemeta-drift](0002-vendored-mapping.md). Contribution roles stay in CodeMeta, with Zenodo types supplied explicitly as described in [0005](0005-vocabulary-blind-roles.md).
- The [worked example](../release-metadata.md) is the starting point for an outside pilot and a reusable template check. Running these comparisons verifies agreement on the fields checked. Archive ingestion needs its own test.
