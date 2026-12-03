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

Follow the [development setup](../README.md#development). Run `just py-test -k NAME` for focused
Python tests, `just check` for the local suite, or `just ci` for everything CI runs. For site work, see the
[playground build and browser tests](../playground/README.md#run-locally).
The [architecture guide](../docs/architecture.md) shows where to start in the code.

Add tests for new behavior. For a fix, run the regression test before and after the change.
Fix lint and type warnings, or explain why a suppression is needed.

uv resolves releases at least a week old. For a newer security fix, pin an exact source commit
until the registry release passes the cutoff.
[Dependency policy](https://github.com/simonvanlierde/project-templates/blob/main/docs/tooling.md#dependencies)

## Profile

Run `just bench-suite` to print CLI wall time and API CPU time as JSON Lines.
Use `just bench-cli` or `just bench-api` to select one. The CLI suite starts a new process for each
sample after warming the file cache. It covers help, version, check, write preview, and lint at
one, 100 and 1,000 files. `just bench-lint` still runs the 10,000-file corpus benchmark.

Save the outputs before and after a change. Use the same Python minor version, machine and workload,
and run the two revisions back to back. Compare the median and p95 for each case. The Python 3.14 CI
job uploads both JSON Lines files in `benchmarks-3.14` without enforcing time limits on shared runners.

`just profile` writes CLI import traces, CPU profiles and Memray captures under `profile/`.
Open the HTML files to see where time goes. For an API case, use
`just profile-api cff-100` or see the [API measurement guide](../api/README.md#measure-performance).

## When you change a compared field

1. Update its comparison and message in `src/citesync/rules.py`.
2. If its location changes, update codemeta-drift first and pin the new mapping here.
   Value conversions stay in citesync.
3. Review the [fixture expectations](../tests/fixtures/README.md).
   Use `uv run pytest --update-expected` to refresh them, then review the diff.
4. Update the [configuration reference](../docs/config.md).
5. Run `just mutation-diff`. Use `just mutation` for the full check against
   `tests/mutation-baseline.txt`. Add a survivor to the baseline only if it cannot affect
   behavior, and give the reason. Remove entries the tests now catch.

## Write commits and pull requests

- Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) for commits and
  PR titles. The title becomes the squash commit subject. Use an imperative, lower-case
  summary with no period. For a revert, use `revert: <original subject>`.
- Follow the [PR template](pull_request_template.md) and include what you tested.
- Record user-facing changes under `[Unreleased]` in [CHANGELOG.md](../CHANGELOG.md).
  Mark breaking changes and put upgrade steps first.

## Make a release

1. Update the version in `pyproject.toml`, the release details in `CITATION.cff`, and the pins in
   `README.md`, `docs/output.md` and both examples in `playground/index.html`. Run `uv lock` and `just citation`.
2. Run `just release X.Y.Z` to cut the changelog section if it doesn't exist.
3. Review the release, run `just review-stamp` and merge the release changes to `main`.
4. Run `just release X.Y.Z` on up-to-date `main` to sign and push the tag.
   The [release workflow](workflows/python-release.yml) tests and publishes the artifacts.

## Sign off your commits

Use `git commit -s` to add the `Signed-off-by:` line from the
[Developer Certificate of Origin](https://developercertificate.org/).

To sign off existing commits, run `git fetch origin && git rebase --signoff origin/main`.
In a fork, use the remote for this repository instead of `origin` (often `upstream`).
If you've already pushed your branch, use `git push --force-with-lease` to update it.

## Who maintains this

See [Governance](../GOVERNANCE.md).
