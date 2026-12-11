# AGENTS.md

Notes for coding agents working on citesync. The `justfile` holds every command;
`just` lists them.

## Check

Run `just check` before you call a change done. It runs the Rust and frontend checks
that CI runs. `just fmt` fixes what it can first.

## Test

- Rust: `cargo test --locked --workspace NAME` (part of `just check`).
- Docs builder, packaging and release helpers: `cargo test --locked -p xtask`. They live in
  `xtask/`, run as `cargo xtask <command>`.
- Browser: `just playground-check`. Extra arguments reach Playwright.

## Docs

`README.md` is for users. `DEVELOPMENT.md` has the setup and checks.
Record user-facing changes under `[Unreleased]` in `CHANGELOG.md`.
`.github/CONTRIBUTING.md` has the commit and sign-off rules and the
release steps (`just review-stamp`, then `.github/scripts/tag-release.sh X.Y.Z`).
