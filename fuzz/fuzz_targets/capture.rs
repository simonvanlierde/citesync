//! Input: a citation capture bundle, as `citesync cite --replay <file>` reads it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::io::Write as _;

#[path = "../../crates/cli/src/capture.rs"]
#[allow(dead_code)]
mod capture;

// capture.rs saves bundles through the CLI's file module; replay never does.
mod fs {
    pub(crate) fn publish_capture(_: &std::path::Path, _: &[(&str, &[u8])]) -> std::io::Result<()> {
        unreachable!("the target only loads captures")
    }
}

fuzz_target!(|data: &[u8]| {
    let mut file = tempfile::NamedTempFile::new().expect("temp file");
    file.write_all(data).expect("write capture");
    let Ok(held) = capture::Capture::load(file.path()) else {
        return;
    };
    for url in [
        "https://api.crossref.org/works/10.12345%2FExample",
        "https://export.arxiv.org/api/query?id_list=2612.00001",
    ] {
        let _ = held.get(url);
    }
});
