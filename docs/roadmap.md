# Roadmap

## Current release

See the [changelog](../CHANGELOG.md) for what has shipped. citesync is experimental.

## Path to v1.0

A stable CLI, configuration schema and exit-code contract are the goals for v1.0.
Before then:

1. Check that Software Heritage indexes CodeMeta 4.0 and keeps the fields used in the pilot.
   See the [CodeMeta version decision](decisions/0006-field-conversions-from-codemeta-drift-and-codemeta-3.md).
2. Test Safari on a physical iPhone, screen-reader announcements and native EndNote import.
3. List citesync in the Research Software Directory. Try the
   [release metadata check](release-metadata.md) in another project before proposing
   `citesync check` for a research software template. The adoption goal is one template
   and ten outside repositories.

## Design boundaries

- [Keep CRediT roles intact without assigning Zenodo contributor types](decisions/0005-vocabulary-blind-roles.md).
- [Add field locations in codemeta-drift, then update the pin here](decisions/0002-vendored-mapping.md).
- [Read built distribution metadata when a project computes it at build time](formats.md#python-distribution-metadata).
