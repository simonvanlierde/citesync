//! Input: a citation capture bundle, as `citesync cite --replay <file>` reads it. The text
//! `MAPPING_SHA256` stands for the vendored mapping's digest, so the seed still passes the
//! mapping check after the mapping changes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use sha2::{Digest, Sha256};
use std::io::Write as _;
use std::sync::LazyLock;

#[path = "../../crates/cli/src/capture.rs"]
#[allow(dead_code)]
mod capture;

// capture.rs saves bundles through the CLI's file module; replay never does.
mod fs {
    pub(crate) fn publish_capture(_: &std::path::Path, _: &[(&str, &[u8])]) -> std::io::Result<()> {
        unreachable!("the target only loads captures")
    }
}

const PLACEHOLDER: &[u8] = b"MAPPING_SHA256";
static DIGEST: LazyLock<String> = LazyLock::new(|| {
    Sha256::digest(include_bytes!("../../src/citesync/mapping-local.json"))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
});

fuzz_target!(|data: &[u8]| {
    let mut bytes = Vec::with_capacity(data.len());
    let mut rest = data;
    while let Some(at) = rest
        .windows(PLACEHOLDER.len())
        .position(|w| w == PLACEHOLDER)
    {
        bytes.extend_from_slice(&rest[..at]);
        bytes.extend_from_slice(DIGEST.as_bytes());
        rest = &rest[at + PLACEHOLDER.len()..];
    }
    bytes.extend_from_slice(rest);
    let mut file = tempfile::NamedTempFile::new().expect("temp file");
    file.write_all(&bytes).expect("write capture");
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
