# Governance

Simon van Lierde maintains citesync. The maintainer triages issues, reviews and merges pull
requests, handles security reports and publishes releases. Only maintainers can merge to
`main` or publish to PyPI.

## How decisions are made

Discuss user-facing changes in an issue before implementing them. Record the reasons
for major decisions in [docs/decisions/](docs/decisions/) or in the issue or pull request.

## Python support

We support released CPython versions from 3.13 onward. Version drops follow
[Scientific Python SPEC 0](https://scientific-python.org/specs/spec-0000/) and are
recorded in the changelog as breaking changes.

## Releases

The maintainer signs the release tag and approves the PyPI publish.
See the [release steps](.github/CONTRIBUTING.md#make-a-release).

## Adding a maintainer

An existing maintainer lists the new maintainer here and grants write access to the
repository and owner access to the PyPI project.

## If the maintainer is unavailable

A named person can take over the GitHub repository. The recovery details for PyPI and
Zenodo are in an emergency-access vault. If no one can continue, archive the repository
with a note in the README. Anyone can fork the project under its [licence](LICENSE).
