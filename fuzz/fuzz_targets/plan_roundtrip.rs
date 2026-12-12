//! Input: one byte picks the source file name, then the source file, then optionally a NUL and
//! a citesync.toml that replaces the default one. Writing a plan's edits must give a clean plan.
#![no_main]

use citesync_core::{Input, Options, Snapshot, plan};
use libfuzzer_sys::fuzz_target;

const SOURCES: &[&str] = &[
    "CITATION.cff",
    "codemeta.json",
    ".zenodo.json",
    "Cargo.toml",
    "pyproject.toml",
    "package.json",
    "PKG-INFO",
];
const OUTPUTS: &[(&str, &str)] = &[
    ("CITATION.cff", "cff"),
    ("codemeta.json", "codemeta-4.0"),
    (".zenodo.json", "zenodo"),
    ("citation.bib", "bibtex"),
    ("citation.ris", "ris"),
];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let source = SOURCES[usize::from(pick) % SOURCES.len()];
    let (bytes, config) = match rest.iter().position(|&byte| byte == 0) {
        Some(nul) => (&rest[..nul], rest[nul + 1..].to_vec()),
        None => {
            let mut config = format!("source = {source:?}\n[managed]\n");
            for (path, renderer) in OUTPUTS.iter().filter(|(path, _)| *path != source) {
                config.push_str(&format!("{path:?} = {renderer:?}\n"));
            }
            (rest, config.into_bytes())
        }
    };
    let mut snapshot = Snapshot::from([
        ("citesync.toml".into(), Input::Present(config)),
        (source.into(), Input::Present(bytes.to_vec())),
    ]);
    let options = Options {
        write: true,
        ..Options::default()
    };
    let first = match plan(&snapshot, options, &Default::default()) {
        Ok(first) => first,
        Err(error) => {
            assert_ne!(error, "managed output does not produce a stable plan");
            // No managed output is in the snapshot, so only the check that re-plans the written
            // files can find a CodeMeta 4.0 file in the way: a renderer refused its own output.
            // Prefix and suffix, not a substring: other errors quote the input.
            let refused = error.strip_prefix("managed output ").is_some_and(|rest| {
                rest.ends_with(
                    " is CodeMeta 4.0, use codemeta-4.0 or explicitly migrate to codemeta-3.0",
                )
            });
            assert!(!refused, "{error}");
            return;
        }
    };
    for edit in &first.edits {
        snapshot.insert(edit.path.clone(), Input::Present(edit.bytes.clone()));
    }
    let second = plan(&snapshot, options, &Default::default()).expect("plan after write");
    assert!(second.edits.is_empty(), "edits after write");
    assert_eq!(second.authored, first.authored);
});
