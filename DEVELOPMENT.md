# Developing citesync

You need [uv](https://docs.astral.sh/uv/) 0.13.9 or later, [just](https://just.systems), Node.js 26,
[pnpm](https://pnpm.io/), and [rustup](https://rustup.rs/) to install the pinned Rust toolchain.
uv runs the Zensical docs build and the git hooks. The repository's own tooling is Rust:
`cargo xtask` lists the docs, packaging and Pages rollback tasks.

```sh
pnpm install --frozen-lockfile
uv tool install prek==0.5.7   # once per machine
prek install           # git hooks
```

Run the checks before submitting a change.

```sh
just check
```

`just ci` also builds the Playground and Zensical docs and runs the browser tests.
See the [Playground setup](playground/README.md#run-locally) for the extra build tools.
`just` lists the other tasks.
See [Contributing](.github/CONTRIBUTING.md) and [release verification](https://simonvanlierde.com/citesync/docs/getting-started/#verify-a-release-download).
