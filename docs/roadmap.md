# Roadmap

Last reviewed: 2026-12-01

## Mission and vision

**Mission:** Keep software citation metadata accurate and in sync across every metadata file in a repository, from one source of truth.

**Vision:** Research software repositories treat citation metadata like tests and linters—checked on every commit, derived from shared community crosswalks, and easy to generate in a browser or on the command line without manual copy-paste.

citesync sits in a small family of open-science metadata tools: it consumes CodeMeta crosswalks from [codemeta-drift](https://github.com/simonvanlierde/codemeta-drift) and reads dataset metadata produced by [sourceledger](https://github.com/simonvanlierde/sourceledger).

## Where citesync is now (v0.8.0)

Version 0.8.0 ships the core workflow: `init`, `check`, `write`, `export`, `cite`, `explain`, dataset metadata checks, required-field checks, and the [release metadata guide](release-metadata.md) comparing built wheels and source distributions with citation files. The browser playground supports file and form modes, field lookup, and searchable documentation. See the [release notes](../CHANGELOG.md) for the full history.

## Path to v1.0

v1.0 marks a stable CLI, configuration schema, and exit-code contract—removing the experimental notice from the README. Four tracks remain before tagging v1.0:

1. **CodeMeta type and structure checks.** Bulk linting is implemented for CodeMeta files on `main`. Adopt the type and structure checks from `codemeta-drift` next. [Bulk linting](check.md#lint-many-files)
2. **CodeMeta 4.0 and archival verification.** Test whether Software Heritage indexes a CodeMeta 4.0 record and preserves the fields used in the pilot. [CodeMeta version decision](decisions/0006-field-conversions-from-codemeta-drift-and-codemeta-3.md)
3. **Accessibility and export verification.** Verify physical iPhone Safari, screen-reader control announcements, and native EndNote import.
4. **Directory listing and outside adoption.** List citesync in the Research Software Directory, use the worked release example in an outside project, and use that feedback to propose `citesync check` for a research software template. The adoption goal is one template shipping the check and ten outside repositories running it.

## Design boundaries

- Keep CRediT roles intact in CodeMeta. Supply Zenodo contributor types explicitly. [Contribution role decision](decisions/0005-vocabulary-blind-roles.md)
- Add new field locations to `codemeta-drift` and adopt them in citesync through a reviewed mapping update. [Mapping decision](decisions/0002-vendored-mapping.md)
- Read package metadata as data. For projects that compute metadata at build time, use the output of the existing build. [Python distribution metadata](formats.md#python-distribution-metadata)
