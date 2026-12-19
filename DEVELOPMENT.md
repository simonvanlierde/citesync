# Developing citesync

## Set up

Install these tools first:

- [rustup](https://rustup.rs/), which installs the pinned Rust toolchain and Wasm target from `rust-toolchain.toml`.
- [just](https://just.systems), Node.js 26 and [pnpm](https://pnpm.io/).
- [uv](https://docs.astral.sh/uv/) 0.13.9 or later. It runs the Zensical docs build and the git hooks.
- `xmllint`, for the DataCite schema test. On Debian or Ubuntu, install `libxml2-utils`; macOS ships it.
  Without it, the test skips locally but fails in CI.

Then install the dependencies and the git hooks:

```sh
pnpm install --frozen-lockfile
uv tool install prek==0.5.7   # once per machine
prek install
```

The Playground build and the browser tests also need the `wasm-bindgen` CLI at the
version in `Cargo.lock`, and Playwright's browsers:

```sh
binder=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"$/\1/p')
cargo install wasm-bindgen-cli --version "=$binder" --locked
pnpm exec playwright install --with-deps chromium firefox webkit
```

## Check

Run the checks before you submit a change:

```sh
just check
```

The first run compiles the whole workspace, which takes about 10 minutes. `just fmt`
fixes formatting first. For focused tests, run `cargo test --locked --workspace NAME`,
or `cargo test --locked -p xtask` for the docs builder, packaging and release helpers.
They live in `xtask/` and run as `cargo xtask <command>`. `just` lists the other tasks.

`just ci` also builds the Playground and docs and runs the browser tests.
`just playground-check` runs only the browser tests, against a fresh build. Extra
arguments reach Playwright: `just playground-check --project=chromium` runs one engine.
Set `CHROME_PATH` to use a different Chromium. Screenshots and retained traces go to
`test-results/`.
`just bench` times lint, generate and citation replay in the Rust core; compare runs on the same
machine only.

`just bench` times lint, generate and citation replay in the Rust core; compare runs on the same
machine only.

To test the shipped Fetch and Cite forms against the hosted API, run `just playground-build`,
then `CITESYNC_LIVE_API=1 pnpm run test:browser:rust -- rust-hosted.spec.mjs --workers=1`.
The test sends only a pinned public CFF URL and a public DOI to the API. The regular
browser suite never contacts it.

## Run locally

- `just playground` builds the Playground and docs and serves them on <http://127.0.0.1:8468>.
  The local server has no API, so Fetch and online Cite work only on the deployed site.
- `just playground-build` builds only the native CLI, the Wasm module and the app in `site/`.
- `just docs` builds only the docs into `site/docs/`. Edit the Markdown in `docs/`, not the
  staged copy in `_docs-source/`.
- The [Worker guide](api/rust/README.md) builds and tests the HTTP API.

See [Contributing](.github/CONTRIBUTING.md) for the commit and pull request rules.

## Maintainer tasks

<!-- NOTE: cold-install.yml runs every sh block in this file, so blocks below use text fences. -->

The CLI release, the Pages site and the Worker are separate decisions. Releasing one never
publishes or rolls back another.

### Make a release

1. Move the `[Unreleased]` entries in `CHANGELOG.md` into a dated version section.
2. Set the same version in `crates/cli/Cargo.toml`, `CITATION.cff`, `codemeta.json`,
   `info.version` in `api/rust/openapi-v1.json`, and the hook package's version and
   dependency in `pyproject.toml`.
3. After the release review, run `just review-stamp` and merge it.
4. From an up-to-date `main`, sign and push the tag with `.github/scripts/tag-release.sh X.Y.Z`.

The [release handoff](packaging/native/README.md#release-handoff) says what the release workflow
then checks and publishes. To try the Linux package before a release, follow
[verify the Linux package locally](packaging/native/README.md#verify-the-linux-package-locally).

To rebuild the last Python release, start from its tag, which holds the package source,
lockfile and release workflow:

```text
git worktree add --detach ../citesync-v0.10.0 v0.10.0
cd ../citesync-v0.10.0
uv build
```

### Publish the site

The [Pages workflow](.github/workflows/pages.yml) builds the Playground and docs, runs both
browser suites and uploads `rust-pages-preview`. Merging does not deploy it.

1. Note the run ID of the last successful Pages deployment, for rollback.
2. Publish `main` with `gh workflow run pages.yml --ref main`.
3. Check the docs URLs and anchors, the content security policy, offline processing, and Fetch
   and Cite on the live site.

To roll back, republish a run's `github-pages` artifact with
`gh workflow run pages.yml --ref main -f rollback_run=<run ID>`. The workflow accepts successful
Pages deployments from `main`. It also accepts the site from before the switch to Rust, built at
`68d2b9d` and kept until 2027-03-04 as
[run 47236438260](https://github.com/simonvanlierde/citesync/actions/runs/47236438260).
Neither step redeploys the Worker. A tab opened before a switch may need a reload, because the
previous deployment's hashed assets are gone.

To serve a downloaded artifact locally, set `PLAYGROUND_DIR` to the extracted directory and run
`node playground/serve-proof.mjs`. Another public origin needs the same-origin API paths before
Fetch and Cite work there. Don't weaken the content security policy to add them.

### Deploy the Worker

The [Worker maintainer guide](api/README.md) covers the deploy workflow, its secrets, the
restore command and CPU measurement.

### Refresh the social card

The Playground and docs share the [1200 × 630 social card](playground/og.png), rendered from
[playground/og-card.html](playground/og-card.html). After editing the HTML, run `just og-card`.
It regenerates the image with Playwright's Chromium and updates its cache key in `zensical.toml`.
