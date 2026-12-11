# Design decisions

These records explain choices that shape citesync, their reasons and their consequences.

## Accepted

- [Any supported file can be the source](0001-pluggable-source.md).
- [Field locations come from a vendored mapping](0002-vendored-mapping.md).
- [Keep contribution roles intact without interpreting them](0005-vocabulary-blind-roles.md).
- [Take field conversions from codemeta-drift and emit CodeMeta 3.0](0006-field-conversions-from-codemeta-drift-and-codemeta-3.md).
- [Check the metadata that ships with a release](0007-check-release-metadata.md).
- [Lint many CodeMeta files offline](0008-lint-codemeta-offline.md).
- [One Rust core for the CLI, Playground and Worker](0009-one-rust-core.md).

## Superseded

- [Write changes only the manifest fields you select](0003-manifests-opt-in.md), superseded by 0009.
- [Use Python 3.13 and ruamel.yaml](0004-python-and-ruamel.md), superseded by 0009.
