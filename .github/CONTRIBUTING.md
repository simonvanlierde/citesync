# Contributing

Read the [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities through the
[private reporting process](SECURITY.md).

## Report a bug or ask for a feature

Use the bug or feature form in [GitHub Issues](https://github.com/simonvanlierde/citesync/issues).
For a bug, include the version, what you ran, what you expected and what happened.

## Scope and response

One person maintains citesync. Expect a reply within about two weeks.
Open an issue before starting a feature or another large change. Send small fixes directly.

## Set up and check

Follow the [development setup](../DEVELOPMENT.md). It lists the checks, the
browser tests and the API wire tests. Run `just check` before you send a change.

Add tests for new behavior. For a fix, run the regression test before and after the change.

## Profile

See the [API measurement guide](../api/README.md#measure-performance) for Worker timings.

## When you change a compared field

If a field's location changes, update codemeta-drift first and pin the new mapping
here. Value conversions stay in citesync. Update the Rust fixtures and the relevant
[rule](../docs/rules.md) or [configuration guide](../docs/config.md).
The [architecture guide](../docs/architecture.md) shows where to start.

## Write commits and pull requests

- Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) for commits and
  PR titles. The title becomes the squash commit subject. Use an imperative, lower-case
  summary with no period. For a revert, use `revert: <original subject>`.
- Follow the [PR template](pull_request_template.md) and include what you tested.
- Record user-facing changes under `[Unreleased]` in [CHANGELOG.md](../CHANGELOG.md).
  Mark breaking changes and put upgrade steps first.

## Sign off your commits

Use `git commit -s` to add the `Signed-off-by:` line from the
[Developer Certificate of Origin](https://developercertificate.org/).

To sign off existing commits, run `git fetch origin && git rebase --signoff origin/main`.
In a fork, use the remote for this repository instead of `origin` (often `upstream`).
If you've already pushed your branch, use `git push --force-with-lease` to update it.

## Who maintains this

See [Governance](../GOVERNANCE.md).
