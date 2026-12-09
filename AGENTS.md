# AGENTS.md

Notes for coding agents working on citesync. The `justfile` holds every command;
`just` lists them.

## Check

Run `just check` before you call a change done. It runs the Rust, frontend and docs
tooling checks. CI may run extra checks.
`just fmt` fixes what it can first.

## Test

- Rust: `cargo test --locked --workspace NAME`.
- Docs builder and release helpers: `just docs-check`.

## Docs

`README.md` is for users. `DEVELOPMENT.md` has the setup and checks.
Record user-facing changes under `[Unreleased]` in `CHANGELOG.md`.
`.github/CONTRIBUTING.md` has the commit and sign-off rules.
