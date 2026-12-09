use citesync_core::{hosted_explain, hosted_lint_report, hosted_rules, hosted_validate};

#[test]
fn raw_and_named_wire_lint_preserve_the_filename_and_line_modes() {
    let label = "https://example.test/codemeta.json";
    let malformed = b"{\r  \"@context\": \"https://w3id.org/codemeta/3.0\",\r  \"name\": @\r}";
    for (name, line) in [(None, 1), (Some("codemeta.json"), 3)] {
        let report = hosted_lint_report(label, name, malformed, "0.11.0-alpha.1");
        assert_eq!(report["tool"]["version"], "0.11.0-alpha.1");
        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["summary"]["errors"], 1);
        assert_eq!(report["findings"][0]["file"], label);
        assert_eq!(report["findings"][0]["line"], line);
        assert_eq!(report["findings"][0]["rule"], "unreadable");
        assert_eq!(
            report["findings"][0]["help"],
            "Fix the file so its parser accepts it."
        );
    }
}

#[test]
fn batch_lint_uses_the_same_code_for_cff_and_codemeta() {
    let json = br#"{"@context":"https://w3id.org/codemeta/3.0","notARealTerm":"example"}"#;
    let cff = b"# comment\ncff-version: 1.2.0\ntitle: Ripple counter\n";
    let bad_cff = b"cff-version: 2.0.0\ntitle: Ripple counter\n";
    let report = hosted_validate(
        [
            ("codemeta.json", Some("codemeta.json"), json.as_slice()),
            ("CITATION.cff", Some("CITATION.cff"), cff.as_slice()),
            ("dir/CITATION.cff", Some("CITATION.cff"), bad_cff.as_slice()),
        ],
        "0.11.0-alpha.1",
    );
    assert_eq!(
        report["summary"],
        serde_json::json!({"files": 3, "errors": 2, "warnings": 0, "info": 0})
    );
    assert_eq!(report["findings"][0]["term"], "notARealTerm");
    assert_eq!(report["findings"][1]["file"], "dir/CITATION.cff");
    let rules = hosted_rules("0.11.0-alpha.1");
    let listed = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule["rule"] == "unreadable")
        .unwrap();
    assert!(listed.get("help").is_none());
    assert_eq!(listed["severity"], "error");
    assert_eq!(
        hosted_explain("unreadable").unwrap()["help"],
        report["findings"][1]["help"]
    );
}

#[test]
fn reports_invalid_utf8_as_a_finding() {
    let report = hosted_lint_report("codemeta.json", None, b"{\xff}", "0.11.0-alpha.1");
    assert_eq!(report["findings"][0]["message"], "not UTF-8 at byte 1");
}

#[test]
fn reports_unsupported_manifests_without_trying_to_parse_them_as_codemeta() {
    let maven = b"<project><modelVersion>4.0.0</modelVersion></project>";
    let report = hosted_lint_report("project/pom.xml", Some("pom.xml"), maven, "0.11.0-alpha.1");
    assert_eq!(
        report["findings"][0]["message"],
        "unsupported metadata format"
    );
    assert_eq!(
        report["findings"][0]["help"],
        "Use a supported metadata format."
    );
    assert_eq!(report["findings"][0]["line"], serde_json::Value::Null);
}

#[test]
fn distribution_metadata_reports_a_licence_the_import_leaves_out() {
    let header = "Metadata-Version: 2.1\nName: lensgrind\nVersion: 1.0\n";
    for (licence, omitted) in [
        ("License: Free for academic use\n", true),
        ("License-Expression: LicenseRef-Lab\n", true),
        ("License: MIT\n", false),
        ("License-Expression: MIT OR Apache-2.0\n", false),
        ("", false),
    ] {
        for name in ["PKG-INFO", "METADATA"] {
            let text = format!("{header}{licence}");
            let report = hosted_lint_report(name, Some(name), text.as_bytes(), "0.11.0");
            let findings = report["findings"].as_array().unwrap();
            assert_eq!(findings.len(), usize::from(omitted), "{name}: {licence:?}");
            if omitted {
                assert_eq!(findings[0]["rule"], "metadata-omitted");
                assert_eq!(findings[0]["term"], "license");
                assert_eq!(findings[0]["severity"], "warning");
                assert_eq!(report["summary"]["warnings"], 1);
            }
        }
    }
}
