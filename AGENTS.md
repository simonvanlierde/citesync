# AGENTS.md

Notes for coding agents working on citesync. The `justfile` holds every command;
`just` lists them.

## Check

Run `just check` before you call a change done. It runs the Rust, frontend and docs
tooling checks that CI runs. `just fmt` fixes what it can first.

## Test

- Rust: `cargo test --locked --workspace` (part of `just check`).
- Browser: `just playground-check`. Extra arguments reach Playwright.

## Docs

`README.md` says how to set up, run and release the project. Record user-facing changes
under `[Unreleased]` in `CHANGELOG.md`.
`.github/CONTRIBUTING.md` has the commit and sign-off rules.
