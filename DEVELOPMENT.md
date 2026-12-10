# Developing citesync

You need [uv](https://docs.astral.sh/uv/) 0.13.9 or later, [just](https://just.systems), Node.js 26,
[pnpm](https://pnpm.io/), and [rustup](https://rustup.rs/) to install the pinned Rust toolchain.

```sh
uv sync
pnpm install --frozen-lockfile
uv tool install prek==0.5.7   # once per machine
prek install           # git hooks
```

Run the checks before submitting a change.

```sh
just check
```

`just ci` also builds the Playground and Zensical docs and runs the browser tests.
`just bench` times lint, generate and citation replay in the Rust core; compare runs on the same
machine only.
See the [Playground setup](playground/README.md#run-locally) for the extra build tools.
`just` lists the other tasks.
See [Contributing](.github/CONTRIBUTING.md) and [release verification](https://simonvanlierde.com/citesync/docs/getting-started/#verify-a-release-download).
