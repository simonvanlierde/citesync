//! DataCite XML validates against the official Metadata Schema 4.7.
//!
//! The schema is vendored in `datacite-4.7/` and checked with libxml2's `xmllint`,
//! the reference validator: no maintained Rust crate validates XSD 1.0 yet. Without
//! `xmllint` the test skips, unless `CITESYNC_REQUIRE_XMLLINT` is set, as the
//! Rust core workflow does. `XMLLINT` names the binary when it is not on `PATH`.

use citesync_core::export;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn xmllint() -> Option<String> {
    let binary = std::env::var("XMLLINT").unwrap_or_else(|_| "xmllint".into());
    let found = Command::new(&binary)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if found {
        return Some(binary);
    }
    assert!(
        std::env::var_os("CITESYNC_REQUIRE_XMLLINT").is_none(),
        "CITESYNC_REQUIRE_XMLLINT is set but {binary} does not run"
    );
    eprintln!("skipping DataCite schema validation: {binary} not found");
    None
}

/// Returns xmllint's complaint, or `None` when the document is valid.
fn invalid(xmllint: &str, xml: &str) -> Option<String> {
    let schema = tests().join("datacite-4.7/metadata.xsd");
    let mut child = Command::new(xmllint)
        .args(["--noout", "--nonet", "--schema"])
        .arg(schema)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("xmllint starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(xml.as_bytes())
        .expect("xmllint reads the document");
    let output = child.wait_with_output().expect("xmllint finishes");
    (!output.status.success()).then(|| String::from_utf8_lossy(&output.stderr).into_owned())
}

fn codemeta(fields: &str) -> Vec<u8> {
    format!(
        r#"{{"@context": "https://w3id.org/codemeta/3.0", "@type": "SoftwareSourceCode",
            "identifier": "10.5555/x", "publisher": "P", {fields}}}"#
    )
    .into_bytes()
}

#[test]
fn datacite_exports_validate_against_the_4_7_schema() {
    let Some(xmllint) = xmllint() else { return };
    let mut documents = Vec::new();
    for case in fs::read_dir(tests().join("goldens")).expect("goldens are readable") {
        let golden = case
            .expect("case entry")
            .path()
            .join("expected/citation.datacite.xml");
        if let Ok(xml) = fs::read_to_string(&golden) {
            documents.push((golden.display().to_string(), xml));
        }
    }
    assert!(!documents.is_empty(), "no DataCite golden to validate");
    for (label, fields) in [
        (
            "year-only organisation",
            r#""name": "x", "datePublished": "2026",
               "author": [{"@type": "Organization", "name": "Example Lab"}]"#,
        ),
        (
            "year-month person with a contributor",
            r#""name": "x", "datePublished": "2026-10",
               "author": [{"@type": "Person", "givenName": "Luogeng", "familyName": "Hua"}],
               "contributor": [{"@type": "Person", "name": "Antonie van Leeuwenhoek"}]"#,
        ),
        (
            "markup and control characters",
            r#""name": "t</title> & \u0000 “q”", "datePublished": "2026-10-31",
               "author": [{"@type": "Organization", "name": "P&Q <Lab>"},
                          {"@type": "Person", "givenName": "Ma\u0002rie", "familyName": "Curie"}],
               "description": "a\r\nb\n\nc <i>d</i>", "keywords": ["optics", "\u0001", "optics "],
               "license": "LicenseRef-x\u0003 y""#,
        ),
        (
            "licence expression and URL licence",
            r#""name": "x", "datePublished": "0999", "license": "MIT OR Apache-2.0",
               "author": [{"@type": "Person", "familyName": "Plato"}]"#,
        ),
    ] {
        let xml = export("codemeta.json", &codemeta(fields), "datacite", None)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        documents.push((label.into(), xml));
    }
    let failures: Vec<_> = documents
        .iter()
        .filter_map(|(label, xml)| invalid(&xmllint, xml).map(|why| format!("{label}: {why}")))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Proves the validator can fail, so a skipped or broken schema load is not a pass.
#[test]
fn the_schema_rejects_a_record_without_a_creator() {
    let Some(xmllint) = xmllint() else { return };
    let xml = export(
        "codemeta.json",
        &codemeta(
            r#""name": "x", "datePublished": "2026",
               "author": [{"@type": "Person", "givenName": "Marie", "familyName": "Curie"}]"#,
        ),
        "datacite",
        None,
    )
    .expect("DataCite export");
    let start = xml.find("<creators>").expect("creators");
    let end = xml.find("</creators>").expect("creators end") + "</creators>".len();
    let broken = format!("{}{}", &xml[..start], &xml[end..]);
    assert!(invalid(&xmllint, &xml).is_none(), "{xml}");
    assert!(invalid(&xmllint, &broken).is_some(), "{broken}");
}

/// Keywords that clean to nothing or to an earlier keyword are left out.
#[test]
fn datacite_subjects_skip_blank_and_repeated_keywords() {
    let xml = export(
        "codemeta.json",
        &codemeta(
            r#""name": "x", "datePublished": "2026",
               "author": [{"@type": "Organization", "name": "Example Lab"}],
               "keywords": ["optics", "\u0000", "optics\n ", "lens  grind", "lens\u0001 grind"]"#,
        ),
        "datacite",
        None,
    )
    .expect("DataCite export");
    let subjects: Vec<_> = xml
        .lines()
        .filter_map(|line| line.trim().strip_prefix("<subject>"))
        .filter_map(|line| line.strip_suffix("</subject>"))
        .collect();
    assert_eq!(subjects, ["optics", "lens grind"], "{xml}");
}
