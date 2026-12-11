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

`just ci` adds the real-name test, the coverage gate and the browser tests that CI runs.
`just` lists the other tasks.
See [Contributing](.github/CONTRIBUTING.md) and [release verification](https://simonvanlierde.com/citesync/docs/getting-started/#verify-a-release-download).
