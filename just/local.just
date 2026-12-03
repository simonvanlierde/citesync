# Stage the local Wasm validation preview without replacing the Pages artifact.
playground-wasm-build:
    cargo build --locked --release --no-default-features --target wasm32-unknown-unknown --lib --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    wasm-bindgen --target web --out-dir experiments/rust-lint/target/playground-wasm experiments/rust-lint/target/wasm32-unknown-unknown/release/citesync_rust.wasm
    cp playground/rust-lint-*.mts experiments/rust-lint/target/playground-wasm/
    tsc --strict --target es2024 --module esnext --moduleResolution bundler --lib es2024,DOM experiments/rust-lint/target/playground-wasm/rust-lint-client.mts
    tsc --strict --target es2024 --module esnext --moduleResolution bundler --lib es2024,WebWorker experiments/rust-lint/target/playground-wasm/rust-lint-worker.mts
    uv run --locked playground/build.py --wasm-lint experiments/rust-lint/target/playground-wasm

# Build writer bindings for the separate local writing harness.
wasm-writer-build:
    cargo build --locked --release --target wasm32-unknown-unknown --lib --manifest-path experiments/rust-lint/Cargo.toml --target-dir experiments/rust-lint/target
    wasm-bindgen --target web --out-dir experiments/rust-lint/target/writer-wasm experiments/rust-lint/target/wasm32-unknown-unknown/release/citesync_rust.wasm
