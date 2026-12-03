# Can Rust edit CFF authors without reformatting the file?

The experiment uses the [planted CFF fixture](../../tests/write/planted/CITATION.cff).
It checks the same nested scalar edit as Python's writer, from `"Alan M."` to `"Alan"`.
It also inserts and reorders authors, leaving all other source bytes alone. Applying
the same plan twice produces identical bytes.

Python emits the requested author order and keeps inline comments with their
authors. In our control, a standalone comment immediately above Alan moved
away from him. Inserting Grace put that comment above Grace. Moving Alan ahead
of Ada left the comment after both authors. The yaml-edit sequence methods also
left a leading comment behind. Rust instead moves each author as one block of
source text, with same-indent comments immediately before the author. A
trailing list comment stays at the end of the list.

This is an editing experiment, not an author matcher or metadata mapper. The
caller supplies the ordered YAML mappings. The experiment keeps each existing
mapping as it is. It handles indented block lists with matching indentation,
rejects anchors, aliases and ambiguous material between entries, and does not
remove authors or update their fields as part of a reorder.

## Run the checks

From the repository root:

```sh
cargo test --locked --manifest-path experiments/rust-cff/Cargo.toml
```

With the Rust `wasm32-unknown-unknown` target and Node installed, run the same
author-order cases under WebAssembly:

```sh
CARGO_TARGET_DIR=target/cff-spike cargo rustc --locked --manifest-path experiments/rust-cff/Cargo.toml \
    --release --example author-order --target wasm32-unknown-unknown -- -C link-arg=--export=main &&
node --input-type=module - target/cff-spike/wasm32-unknown-unknown/release/examples/author-order.wasm <<'JS'
import {readFileSync} from "node:fs";
const {instance} = await WebAssembly.instantiate(readFileSync(process.argv[2]));
if (instance.exports.main(0, 0) !== 0) throw new Error("Rust author-order check failed");
console.log("Wasm author-order checks passed.");
JS
```

## Verify the Python reference

The scalar edit is part of the full expected Python write:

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

For the order comparison, use the same planted CFF with a standalone comment
and an inline comment on each author. In the synthetic CodeMeta source, keep
Alan's `givenName` as `Alan M.` and take Grace's record from `contributor`. Run
`write` for each of the author lists Ada/Grace/Alan, Alan/Ada, and Alan/Grace/Ada.
The Python comparison covers author content and order. The exact-byte Rust checks
deliberately differ on leading comments.

The CLI, Worker and playground still use Python. The Wasm check runs in Node,
not in a browser.
