//! Input: one byte picks the provider, format and GitHub file name, then the requested identifier up to the
//! first newline, then the provider's response body.
#![no_main]

use libfuzzer_sys::fuzz_target;

const PROVIDERS: &[&str] = &["crossref", "datacite", "github", "github-preferred"];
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
    let body = rest.get(split + 1..).unwrap_or_default();
    let provider = PROVIDERS[usize::from(pick) % PROVIDERS.len()];
    let format = FORMATS[usize::from(pick / 4) % FORMATS.len()];
    let source = match provider {
        "github" | "github-preferred" => format!(
            "https://raw.githubusercontent.com/example/lens/{}/{}",
            "deadbeef".repeat(5),
            if pick & 32 == 0 {
                "CITATION.cff"
            } else {
                "codemeta.json"
            }
        ),
        _ => "https://api.crossref.org/works/".into(),
    };
    let Ok(result) = citesync_core::cite(provider, identifier, &source, body, format) else {
        return;
    };
    if provider == "datacite" && format == "codemeta" {
        let text = result["citation"]["text"].as_str().unwrap_or_default();
        let codemeta: serde_json::Value = serde_json::from_str(text).unwrap();
        for role in ["author", "contributor"] {
            for person in codemeta[role].as_array().into_iter().flatten() {
                assert!(person["@type"] == "Person" || person["@type"] == "Organization");
            }
        }
    }
});
