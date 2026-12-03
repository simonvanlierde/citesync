# Can Rust edit a CFF author without reformatting the file?

The test uses `tests/write/planted/CITATION.cff`. Python's `write` changes the second
author's `given-names` from `"Alan M."` to `"Alan"`. The Rust experiment applies only
that edit, keeping every other byte unchanged. The test also checks that a second
edit changes nothing and that invalid YAML and duplicate keys report locations.

Run from the repository root:

```sh
cargo test --locked --manifest-path experiments/rust-cff/Cargo.toml
cargo build --locked --manifest-path experiments/rust-cff/Cargo.toml --release --target wasm32-unknown-unknown
```

The second command needs the `wasm32-unknown-unknown` target. It builds the library
for Wasm but does not run it in a browser.

To verify the Python reference:

```sh
(
    set -e
    fixture=$(mktemp -d)
    trap 'rm -r -- "$fixture"' EXIT
    cp -R tests/fixtures/synthetic-agree/. "$fixture/"
    cp tests/write/planted/CITATION.cff "$fixture/CITATION.cff"
    uv run --locked citesync write --source codemeta.json --root "$fixture"
    cmp "$fixture/CITATION.cff" tests/write/expected/CITATION.cff
)
```

This tests the editing layer. The caller supplies the field and value. The
experiment does not implement metadata mapping, author matching, sequence edits
or the CLI, Worker or playground. Those paths still use Python.
