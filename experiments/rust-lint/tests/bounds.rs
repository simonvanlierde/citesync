use citesync_rust::{MAX_BYTES, lint};

#[test]
fn rejects_inputs_beyond_the_browser_size_limit() {
    let report = lint("codemeta.json", &vec![b' '; MAX_BYTES + 1]);
    assert_eq!(report.exit_code(), 1);
    let json = serde_json::json!(report);
    assert_eq!(
        json["findings"][0]["message"],
        "use a metadata file smaller than 1 MB"
    );
}

#[test]
fn nesting_limit_reports_an_error() {
    let input = format!("{}{}", "[".repeat(128), "]".repeat(128));
    let report = lint("codemeta.json", input.as_bytes());
    assert_eq!(report.exit_code(), 1);
    let json = serde_json::json!(report);
    assert_eq!(
        json["findings"][0]["message"],
        "metadata is nested too deeply"
    );
}

#[test]
fn accepts_an_empty_record_with_a_supported_context() {
    let report = lint(
        "codemeta.json",
        br#"{"@context":"https://w3id.org/codemeta/4.0"}"#,
    );
    assert_eq!(report.exit_code(), 0);
    assert_eq!(serde_json::json!(report)["findings"], serde_json::json!([]));
}
