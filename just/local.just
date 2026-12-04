# The Rust preview is checked independently of the Python release jobs.
local-check:
    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
