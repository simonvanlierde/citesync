//! Input: a user-typed identifier. Each normalizer must accept its own output unchanged.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(raw) = std::str::from_utf8(data) else {
        return;
    };
    let _ = citesync_core::citation_identifier(raw);
    if let Some(id) = citesync_core::openalex_id(raw) {
        assert_eq!(citesync_core::openalex_id(id), Some(id));
    }
    if let Some(doi) = citesync_core::doi(raw) {
        assert_eq!(
            citesync_core::doi(&doi).as_deref(),
            Some(doi.as_str()),
            "{raw:?}"
        );
    }
    if let Some(id) = citesync_core::arxiv_id(raw) {
        assert_eq!(
            citesync_core::arxiv_id(&id).as_deref(),
            Some(id.as_str()),
            "{raw:?}"
        );
    }
    let (id, version) = citesync_core::arxiv_parts(raw);
    assert_eq!(format!("{id}{version}"), raw);
});
