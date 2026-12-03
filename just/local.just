# Stage the local Wasm validation preview without replacing the Pages artifact.
playground-wasm-build: playground-wasm-assets
    uv run --locked playground/build.py --wasm-lint experiments/rust-lint/target/playground-wasm

# Build a full Pages candidate locally. This recipe never uploads or deploys.
playground-cutover-build: playground-wasm-assets
    uv run --locked playground/build.py --wasm-lint experiments/rust-lint/target/playground-wasm --cutover

[private]
playground-wasm-assets: wasm-writer-build
    cargo build --locked --release --no-default-features --target wasm32-unknown-unknown --lib --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    wasm-bindgen --target web --out-dir experiments/rust-lint/target/playground-wasm experiments/rust-lint/target/wasm32-unknown-unknown/release/citesync_rust.wasm
    mkdir -p experiments/rust-lint/target/playground-wasm/writer
    cp experiments/rust-lint/target/writer-wasm/citesync_rust.js experiments/rust-lint/target/writer-wasm/citesync_rust.d.ts experiments/rust-lint/target/writer-wasm/citesync_rust_bg.wasm experiments/rust-lint/target/playground-wasm/writer/
    cp playground/rust-lint-*.mts experiments/rust-lint/target/playground-wasm/
    tsc --strict --target es2024 --module esnext --moduleResolution bundler --lib es2024,DOM experiments/rust-lint/target/playground-wasm/rust-lint-client.mts
    tsc --strict --target es2024 --module esnext --moduleResolution bundler --lib es2024,WebWorker experiments/rust-lint/target/playground-wasm/rust-lint-worker.mts

# Build writer bindings for the separate local writing harness.
wasm-writer-build:
    cargo build --locked --release --target wasm32-unknown-unknown --lib --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    wasm-bindgen --target web --out-dir experiments/rust-lint/target/writer-wasm experiments/rust-lint/target/wasm32-unknown-unknown/release/citesync_rust.wasm

# Compare the local Worker canary with the Python v1 router without deploying.
worker-canary-check: wasm-writer-build
    node experiments/rust-lint/worker-canary.mjs

# Check the rewrite independently of the shipped Python CLI.
rust-rewrite-check:
    cargo fmt --check --manifest-path experiments/rust-lint/Cargo.toml
    cargo clippy --locked --all-targets --manifest-path experiments/rust-lint/Cargo.toml -- -D warnings
    cargo test --locked --manifest-path experiments/rust-lint/Cargo.toml
    cargo build --locked --release --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    cargo build --locked --release --example named_repository --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare.py experiments/rust-lint/target/release/citesync-rust experiments/rust-lint/target/browser-cases.json
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_rules.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_config.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_lookup.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_project.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_maven.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_quarto.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_exports.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_cite_replay.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_release_metadata.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_npm_author.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_named_repository.py experiments/rust-lint/target/release/examples/named_repository
    cargo build --locked --release --example generation --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_generation.py experiments/rust-lint/target/release/examples/generation
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_generate_cli.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_source_gaps.py experiments/rust-lint/target/release/citesync-rust
    PYTHONPATH=src:. uv run --locked --no-sync python experiments/rust-lint/compare_fields.py experiments/rust-lint/target/release/citesync-rust
