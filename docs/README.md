# Documentation

Create a `CITATION.cff` from package metadata, then check that it agrees with
your other citation files and manifests. Use the CLI for repeatable checks, the
Playground for local previews and validation, or the HTTP API for integrations.

## Start here

- [Install citesync and check your repository](getting-started.md).
- [Open the playground](https://simonvanlierde.com/citesync/) to paste a file or enter project details. [Playground guide](../playground/README.md)
- [Set up the pre-commit hook](../README.md#pre-commit-hook) to check metadata before committing.

## Work with a repository

- [Create a CITATION.cff](getting-started.md#create-your-citation-file) if you don't have one.
- [Check for differences and preview edits before applying them](getting-started.md#review-and-fix-differences).
- [Check a Python release](release-metadata.md) against both the wheel and source distribution.
- [Export a citation](export.md) or [cite software by DOI, arXiv ID or GitHub URL](cite.md).
- [Keep software and dataset metadata separate](datasets.md).

## Reference

- [HTTP API guide](../api/README.md) for integrations and the [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) for request and response schemas.
- [What runs where](parity.md) across the CLI, Playground and HTTP API.
- [Rust CLI configuration and supported outputs](rust-preview.md).
- [Rule IDs and fixes](rules.md).
- [How people and roles carry over](contributions.md).

## About the project

- [Release notes](../CHANGELOG.md) and the [roadmap](roadmap.md).
- [Contributing](../.github/CONTRIBUTING.md) and [architecture](architecture.md).
- [Security and download verification](assurance.md).
- [Accessibility](accessibility.md).
