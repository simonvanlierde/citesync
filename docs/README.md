# Documentation

Create a `CITATION.cff` from package metadata, then check that it agrees with
your other citation files and manifests. Use the CLI for repeatable checks, the
Playground for local previews and validation, or the HTTP API for integrations.

## Start here

- [Install citesync and check your repository](getting-started.md).
- [Use the playground](../playground/README.md) to paste a file or enter project details in the browser.
- [Set up the pre-commit hook](pre-commit.md) to check metadata before committing.

## Use citesync

- [Check metadata](check.md) for differences, and [regenerate managed files](write.md).
- [Check a Python release](release-metadata.md) against both the wheel and source distribution.
- [Export a citation](export.md) or [cite software by DOI, arXiv ID or GitHub URL](cite.md).
- [Use citesync with Pandoc and Quarto](pandoc.md).

## Reference

- [Configuration](config.md), [supported files](formats.md) and [JSON output](output.md).
- [Rule IDs and fixes](rules.md).
- [HTTP API](api.md) for integrations and the [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) for request and response schemas.
- [What runs where](parity.md) across the CLI, Playground and HTTP API.
- [How people carry over](contributions.md).

## Project

- [Security and download verification](assurance.md) and [accessibility](accessibility.md).
- [Release notes](../CHANGELOG.md) and the [roadmap](roadmap.md).
- [Contributing](../.github/CONTRIBUTING.md), [architecture](architecture.md) and [design decisions](decisions/index.md).
