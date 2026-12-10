//! Input: one byte picks the format, then the requested identifier up to the first newline,
//! then the Atom feed, then optionally a NUL and the DataCite record used for name boundaries.
#![no_main]

use libfuzzer_sys::fuzz_target;

const FORMATS: &[&str] = &["csl-json", "bibtex", "ris", "cff", "codemeta"];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let split = rest
        .iter()
        .position(|&byte| byte == b'\n')
        .unwrap_or(rest.len());
    let Ok(identifier) = std::str::from_utf8(&rest[..split]) else {
        return;
    };
    let rest = rest.get(split + 1..).unwrap_or_default();
    let (atom, datacite) = match rest.iter().position(|&byte| byte == 0) {
        Some(nul) => (&rest[..nul], Some(&rest[nul + 1..])),
        None => (rest, None),
    };
    let format = FORMATS[usize::from(pick) % FORMATS.len()];
    let _ = citesync_core::arxiv_record_id(identifier, atom);
    let _ = citesync_core::hosted_cite_arxiv(
        identifier,
        "https://export.arxiv.org/api/query",
        atom,
        format,
        |_| datacite,
    );
});
