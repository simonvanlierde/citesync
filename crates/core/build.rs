//! Embeds the pinned mappings with only the fields the core reads. `MAPPING_SOURCE` pins the full
//! files; this keeps the Wasm small and the first lint fast.

use serde_json::{Map, Value};
use std::{env, fs, path::Path};

const KEYS: [&str; 5] = [
    "schema_version",
    "context_terms",
    "context_types",
    "class_parents",
    "term_ranges",
];
const ROW_KEYS: [&str; 3] = ["format", "term", "path"];

fn pick(object: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .filter_map(|&key| Some((key.to_owned(), object.get(key)?.clone())))
        .collect()
}

#[allow(clippy::expect_used)]
fn main() {
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    for name in ["mapping-local.json", "mapping-4.0.json"] {
        let source = format!("../../src/citesync/{name}");
        println!("cargo::rerun-if-changed={source}");
        let full: Map<String, Value> =
            serde_json::from_slice(&fs::read(&source).expect("pinned mapping"))
                .expect("mapping JSON");
        let mut reduced = pick(&full, &KEYS);
        let rows = full["rows"].as_array().expect("mapping rows");
        let rows = rows
            .iter()
            .map(|row| Value::Object(pick(row.as_object().expect("mapping row"), &ROW_KEYS)))
            .collect();
        reduced.insert("rows".into(), Value::Array(rows));
        fs::write(
            Path::new(&out).join(name),
            serde_json::to_string(&reduced).expect("reduced mapping"),
        )
        .expect("write reduced mapping");
    }
}
