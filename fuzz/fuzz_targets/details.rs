//! Input: one byte picks the source file name and whether to build the archive, the rest is
//! the file. Runs the Playground's review, draft and generate steps on it.
#![no_main]

use libfuzzer_sys::fuzz_target;

const NAMES: &[&str] = &[
    "CITATION.cff",
    "codemeta.json",
    ".zenodo.json",
    "Cargo.toml",
    "pyproject.toml",
    "package.json",
    "PKG-INFO",
    "METADATA",
    "_extension.yml",
    "DESCRIPTION",
    "Project.toml",
    "composer.json",
    "pom.xml",
];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, bytes)) = data.split_first() else {
        return;
    };
    let name = NAMES[usize::from(pick) % NAMES.len()];
    if let Ok(details) = citesync_core::details(name, bytes, &[]) {
        let _ = citesync_core::draft(&details);
    }
    let _ = citesync_core::generate(name, bytes, pick >= 128, &[], None);
});
