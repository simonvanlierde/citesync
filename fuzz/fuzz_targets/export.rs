//! Input: one byte picks the source file name, one the output format, the rest is the file.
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
const FORMATS: &[&str] = &[
    "cff",
    "zenodo",
    "codemeta-3.0",
    "codemeta-4.0",
    "bibtex",
    "ris",
    "csl-json",
    "apa",
    "endnote",
    "datacite",
    "jsonld",
];

fuzz_target!(|data: &[u8]| {
    let [name, format, bytes @ ..] = data else {
        return;
    };
    let name = NAMES[usize::from(*name) % NAMES.len()];
    let format = FORMATS[usize::from(*format) % FORMATS.len()];
    let _ = citesync_core::export(name, bytes, format, None);
});
