use std::fs;
use std::process::Command;

#[test]
fn text_findings_name_the_term_they_are_about() {
    // The key holds an escape character, which the report must not print raw.
    let directory = tempfile::tempdir().unwrap();
    let record = directory.path().join("codemeta.json");
    fs::write(
        &record,
        r#"{"@context":"https://w3id.org/codemeta/3.0","author":[{"@type":"Person","ni\u001bck":1}]}"#,
    )
    .unwrap();
    let broken = directory.path().join("CITATION.cff");
    fs::write(&broken, "cff-version: [\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .arg("lint")
        .args([&record, &broken])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(
        lines.iter().any(|line| line
            .ends_with(r#": unknown-term: "author.ni\u001bck": "not a CodeMeta 3.0 term""#)),
        "{text}"
    );
    // A finding without a term keeps the file: rule: message shape.
    assert!(
        lines
            .iter()
            .any(|line| line.contains(": unreadable: \"") && !line.contains(": null")),
        "{text}"
    );
}
