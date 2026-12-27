//! Input: one byte picks the filename hint, the rest is the uploaded file.
#![no_main]

use libfuzzer_sys::fuzz_target;

const NAMES: &[Option<&str>] = &[
    Some("CITATION.cff"),
    Some("codemeta.json"),
    Some(".zenodo.json"),
    Some("Cargo.toml"),
    Some("pyproject.toml"),
    Some("package.json"),
    Some("PKG-INFO"),
    Some("METADATA"),
    Some("_extension.yml"),
    Some("DESCRIPTION"),
    Some("Project.toml"),
    Some("composer.json"),
    Some("pom.xml"),
    Some("citesync.toml"),
    None,
];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, bytes)) = data.split_first() else {
        return;
    };
    let name = NAMES[usize::from(pick) % NAMES.len()];
    citesync_core::validate(
        [("upload", name, bytes)],
        citesync_core::ReportFormat::Json,
        "0.0.0",
    );
});
