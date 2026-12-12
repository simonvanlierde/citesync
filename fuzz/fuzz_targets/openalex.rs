//! Input: NUL-separated work response, references response and selected work JSON, as the
//! Playground passes them.
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
    let mut parts = data.splitn(3, |&byte| byte == 0);
    let work = parts.next().unwrap_or_default();
    let references = parts.next().unwrap_or_default();
    let selected = serde_json::from_slice(parts.next().unwrap_or_default()).unwrap_or(Value::Null);
    let id = "W2741809807";
    let Ok(work) = citesync_core::openalex_work(id, work) else {
        return;
    };
    let _ = citesync_core::openalex_target(&work);
    let _ = citesync_core::openalex_evidence(id, &work, references, &selected);
});
