# Roadmap

## Current release

See the [changelog](../CHANGELOG.md) for what has shipped. citesync is experimental.

## Path to v1.0

### Next steps

1. **Check the release you actually ship.** Try the [release metadata check](release-metadata.md)
   on a Python package outside this project. The pilot should show that CI catches a stale
   citation version before upload. If extracting metadata is the main obstacle, try reading
   the wheel and source distribution directly. If the recipe is enough, make it reusable.
2. **Make v1.0 safe to pin.** Document which command-line flags, [config keys](config.md),
   hook IDs, exit codes and [JSON fields](output.md#json) scripts can rely on.
   Test that contract with a CI workflow that uses the hook and reads a JSON report.

After the pilot, propose the check for a research software template. The adoption goal is
one template and ten outside repositories.

## Exploring

- **Validate metadata in the browser.** Let people paste CodeMeta, understand a finding,
  edit the file and recheck it without uploading it. Test the flow on a physical iPhone
  in Safari and with a screen reader.
- **Check what survives outside citesync.** Check whether Software Heritage indexes
  [CodeMeta 4.0](decisions/0006-field-conversions-from-codemeta-drift-and-codemeta-3.md)
  and which release fields it retains.
  Import an [EndNote export](export.md) into EndNote. Report what survives and what is lost.

## Design boundaries

- [Keep CRediT roles intact without assigning Zenodo contributor types](decisions/0005-vocabulary-blind-roles.md).
- [Add field locations in codemeta-drift, then update the pin here](decisions/0002-vendored-mapping.md).
- [Read built distribution metadata when a project computes it at build time](formats.md#python-distribution-metadata).
