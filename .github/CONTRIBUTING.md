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

Follow the [development setup](../DEVELOPMENT.md). Run `just check` for the
local suite, `cargo test --locked --workspace NAME` for focused Rust tests, or
`cargo test --locked -p xtask` for the docs builder, packaging and release helper tests.
See the [Playground guide](../playground/README.md#run-locally) for browser tests
and the [Worker guide](../api/rust/README.md) for the API wire tests.

Add tests for new behavior. For a fix, run the regression test before and after the change.

## Profile

See the [API measurement guide](../api/README.md#measure-performance) for Worker timings.
The [v0.10.0 guide](https://github.com/simonvanlierde/citesync/blob/v0.10.0/.github/CONTRIBUTING.md#profile)
covers the former Python benchmarks and profilers.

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

## Make a release

Move the `[Unreleased]` entries into a dated version section and set the same
version in `crates/cli/Cargo.toml`, `CITATION.cff`, `codemeta.json` and the hook
package's dependency in `pyproject.toml`. After the
release review, run `just review-stamp`, merge it, then sign and push the tag from
an up-to-date `main` with `.github/scripts/tag-release.sh X.Y.Z`. The
[release handoff](../packaging/native/README.md#release-handoff) says what the
release workflow then checks and publishes.

To rebuild the last Python release, start from its tag. The tag contains the
package source, lockfile and the Python release workflow.

```sh
git worktree add --detach ../citesync-v0.10.0 v0.10.0
cd ../citesync-v0.10.0
uv build
```

## Sign off your commits

Use `git commit -s` to add the `Signed-off-by:` line from the
[Developer Certificate of Origin](https://developercertificate.org/).

To sign off existing commits, run `git fetch origin && git rebase --signoff origin/main`.
In a fork, use the remote for this repository instead of `origin` (often `upstream`).
If you've already pushed your branch, use `git push --force-with-lease` to update it.

## Who maintains this

See [Governance](../GOVERNANCE.md).
