use citesync_core::{ReportFormat, rules, validate, validate_within};

#[test]
fn raw_and_named_wire_lint_preserve_the_filename_and_line_modes() {
    let label = "https://example.test/codemeta.json";
    let malformed = b"{\r  \"@context\": \"https://w3id.org/codemeta/3.0\",\r  \"name\": @\r}";
    for (name, line) in [(None, 1), (Some("codemeta.json"), 3)] {
        let report = citesync_core::validate(
            [(label, name, malformed)],
            citesync_core::ReportFormat::Json,
            "0.11.0-alpha.1",
        );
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
    let report = validate(
        [
            ("codemeta.json", Some("codemeta.json"), json.as_slice()),
            ("CITATION.cff", Some("CITATION.cff"), cff.as_slice()),
            ("dir/CITATION.cff", Some("CITATION.cff"), bad_cff.as_slice()),
        ],
        ReportFormat::Json,
        "0.11.0-alpha.1",
    );
    assert_eq!(
        report["summary"],
        serde_json::json!({"files": 3, "errors": 2, "warnings": 0, "info": 0})
    );
    assert_eq!(report["findings"][0]["term"], "notARealTerm");
    assert_eq!(report["findings"][1]["file"], "dir/CITATION.cff");
    let rules = rules("0.11.0-alpha.1");
    let listed = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule["rule"] == "unreadable")
        .unwrap();
    assert!(listed.get("help").is_none());
    assert_eq!(listed["severity"], "error");
}

#[test]
fn reports_invalid_utf8_as_a_finding() {
    let report = citesync_core::validate(
        [("codemeta.json", None, b"{\xff}")],
        citesync_core::ReportFormat::Json,
        "0.11.0-alpha.1",
    );
    assert_eq!(report["findings"][0]["message"], "not UTF-8 at byte 1");
}

#[test]
fn reports_unsupported_manifests_without_trying_to_parse_them_as_codemeta() {
    let maven = b"<project><modelVersion>4.0.0</modelVersion></project>";
    let report = citesync_core::validate(
        [("project/pom.xml", Some("pom.xml"), maven)],
        citesync_core::ReportFormat::Json,
        "0.11.0-alpha.1",
    );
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
            let report = citesync_core::validate(
                [(name, Some(name), text.as_bytes())],
                citesync_core::ReportFormat::Json,
                "0.11.0",
            );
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

#[test]
fn every_rule_the_planner_or_lint_emits_is_published() {
    // Findings carry a `Rule`, so `Rule::ALL` is every id the CLI, Wasm and Worker can emit.
    let published = rules("");
    let published: Vec<_> = published["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|rule| rule["rule"].as_str())
        .collect();
    let unpublished: Vec<_> = citesync_core::Rule::ALL
        .iter()
        .map(|rule| rule.id())
        .filter(|id| !published.contains(id))
        .collect();
    assert!(
        unpublished.is_empty(),
        "not in docs/rules.md: {unpublished:?}"
    );
}

#[test]
fn lint_warns_about_an_orcid_that_check_does_not_read() {
    let cff = |orcid: &str| {
        format!(
            "cff-version: 1.2.0\nmessage: Cite it.\ntitle: Ripple\nauthors:\n  - given-names: Marie\n    family-names: Curie\n    orcid: \"{orcid}\"\n"
        )
    };
    let preferred = |orcid: &str| {
        format!(
            "cff-version: 1.2.0\nmessage: Cite it.\ntitle: Ripple\nauthors:\n  - given-names: Pierre\n    family-names: Curie\npreferred-citation:\n  type: article\n  title: Ripple\n  authors:\n    - given-names: Marie\n      family-names: Curie\n      orcid: \"{orcid}\"\n"
        )
    };
    let zenodo = |role: &str, orcid: &str| {
        format!(
            r#"{{"title": "Ripple", "{role}": [{{"name": "Curie, Marie", "orcid": "{orcid}", "type": "Other"}}]}}"#
        )
    };
    let codemeta = |role: &str, id: &str| {
        format!(
            r#"{{"@context": "https://w3id.org/codemeta/3.0", "name": "Ripple", "{role}": [{{"@type": "Person", "@id": "{id}", "givenName": "Marie", "familyName": "Curie"}}]}}"#
        )
    };
    let valid = "https://orcid.org/0000-0002-1825-0097";
    // (file, text, the role warned about, or None when the value reads as an ORCID or is no ORCID slot)
    let cases = [
        ("CITATION.cff", cff("not-an-orcid"), Some("author")),
        (
            "CITATION.cff",
            cff("https://orcid.org/0000-0002-1825"),
            Some("author"),
        ),
        ("CITATION.cff", preferred("#marie"), Some("author")),
        ("CITATION.cff", cff(valid), None),
        (".zenodo.json", zenodo("creators", "_:b0"), Some("author")),
        (
            ".zenodo.json",
            zenodo("contributors", "0000-0002-1825-009"),
            Some("contributor"),
        ),
        (
            ".zenodo.json",
            zenodo("creators", "0000-0002-1825-0097"),
            None,
        ),
        (
            "codemeta.json",
            codemeta("author", "https://orcid.org/person-1"),
            Some("author"),
        ),
        (
            "codemeta.json",
            codemeta("contributor", "http://www.orcid.org/1234"),
            Some("contributor"),
        ),
        ("codemeta.json", codemeta("author", valid), None),
        // A local node id or another IRI is not meant as an ORCID.
        ("codemeta.json", codemeta("author", "#marie"), None),
        ("codemeta.json", codemeta("author", "_:b0"), None),
        (
            "codemeta.json",
            codemeta("author", "https://example.org/people/marie"),
            None,
        ),
    ];
    for (file, text, role) in cases {
        let report = citesync_core::validate(
            [(file, Some(file), text.as_bytes())],
            citesync_core::ReportFormat::Json,
            "",
        );
        let warned: Vec<_> = report["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|finding| finding["rule"] == "metadata-omitted")
            .collect();
        match role {
            Some(role) => {
                assert_eq!(warned.len(), 1, "{file} {text}: {report}");
                assert_eq!(warned[0]["term"], role, "{file} {text}");
                assert_eq!(warned[0]["severity"], "warning", "{file} {text}");
                assert!(
                    warned[0]["message"]
                        .as_str()
                        .is_some_and(|message| message.starts_with("not read as an ORCID iD: ")),
                    "{file} {text}: {report}"
                );
            }
            None => assert!(warned.is_empty(), "{file} {text}: {report}"),
        }
        assert_eq!(report["errors"], serde_json::json!([]), "{file} {text}");
    }
}

#[test]
fn retired_rules_keep_an_anchor_but_are_not_listed() {
    let docs = include_str!("../../../docs/rules.md");
    let (_, retired) = docs.split_once("\n## Retired rules\n").unwrap();
    let listed = rules("");
    for id in [
        "keywords-not-subset",
        "dataset-type-mismatch",
        "context-mismatch",
        "version-behind-tag",
        "zenodo-license-list",
        "zenodo-drops-field",
        "file-missing",
        "required-field-missing",
        "manifest-skipped",
        "not-checked",
    ] {
        assert!(
            retired.contains(&format!("\n### {id}\n")),
            "{id} has no anchor"
        );
        assert!(
            !listed["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rule| rule["rule"] == id),
            "{id} is listed"
        );
    }
    assert_eq!(
        listed["rules"].as_array().unwrap().len(),
        citesync_core::Rule::ALL.len()
    );
}

#[test]
fn every_report_format_carries_the_same_findings() {
    let bad = br#"{"@context":"https://w3id.org/codemeta/3.0","madeUpProperty":1}"#;
    let files = [
        (
            "draft#2/codemeta.json",
            Some("codemeta.json"),
            bad.as_slice(),
        ),
        (
            "/tmp/a b/codemeta.json",
            Some("codemeta.json"),
            bad.as_slice(),
        ),
    ];
    let report = validate(files, ReportFormat::Json, "1.0.0");
    assert_eq!(report["summary"]["errors"], 2);
    let jsonl = validate(files, ReportFormat::Jsonl, "1.0.0");
    let lines: Vec<serde_json::Value> = jsonl["jsonl"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_default())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["file"], "draft#2/codemeta.json");
    assert_eq!(lines[0]["findings"][0]["rule"], "unknown-term");
    let sarif = validate(files, ReportFormat::Sarif, "1.0.0");
    let run = &sarif["runs"][0];
    assert_eq!(run["tool"]["driver"]["version"], "1.0.0");
    assert_eq!(run["tool"]["driver"]["rules"][0]["id"], "unknown-term");
    assert_eq!(
        run["tool"]["driver"]["rules"][0]["defaultConfiguration"]["level"],
        "error"
    );
    let uris: Vec<_> = run["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|result| result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"].clone())
        .collect();
    assert_eq!(
        uris,
        ["file:///tmp/a%20b/codemeta.json", "draft%232/codemeta.json"]
    );
    assert_eq!(
        run["results"][0]["message"]["text"],
        "madeUpProperty: not a CodeMeta 3.0 term"
    );
    assert_eq!(
        "yaml".parse::<ReportFormat>(),
        Err("format must be json, jsonl or sarif".into())
    );
}

/// A Role target names a person by ORCID iD, read as check reads one: an iD spelled with a
/// dotless i in orcid.org, or wrapped in information separators, names nobody.
#[test]
fn role_targets_read_orcid_ids_as_check_does() {
    let valid = "https://orcid.org/0000-0002-1825-0097";
    for (person, dangling) in [
        (valid, false),
        ("https://orcıd.org/0000-0002-1825-0097", true),
        ("\u{1c}0000-0002-1825-0097", true),
    ] {
        let codemeta = serde_json::json!({
            "@context": "https://w3id.org/codemeta/3.0",
            "name": "Ripple",
            "author": [
                {"@type": "Person", "@id": person, "givenName": "Marie", "familyName": "Curie"},
                {"@type": "Role", "schema:author": valid, "roleName": "Software"},
            ],
        })
        .to_string();
        let report = validate(
            [("codemeta.json", Some("codemeta.json"), codemeta.as_bytes())],
            ReportFormat::Json,
            "",
        );
        let found = report["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|finding| finding["rule"] == "role-dangling");
        assert_eq!(found, dangling, "{person:?}: {report}");
    }
}

/// A limited report keeps its size and its true counts, and says what it left out; `validate`,
/// which the CLI uses, reports every finding of the same files.
#[test]
fn a_report_limit_cuts_findings_but_not_the_summary() {
    let context = r#""@context":"https://w3id.org/codemeta/3.0""#;
    let keys = |count: usize| {
        let keys: Vec<_> = (0..count).map(|i| format!(r#""my{i}":0"#)).collect();
        keys.join(",")
    };
    let nested = r#""codemeta:softwareRequirements":{"#;
    // Past the limit, the second author repeats a path and the last one turns a warning on
    // `affiliation` into an error.
    let person = |affiliation: &str| {
        format!(r#"{{"@type":"Person","affiliation":{affiliation},"nick":"x"}}"#)
    };
    let label = format!("{}/codemeta.json", "x".repeat(20_000));
    let cases = [
        (label.as_str(), format!("{{{context},{}}}", keys(500))),
        (
            "nested/codemeta.json",
            format!(
                "{{{context},{}{}{}",
                nested.repeat(100),
                keys(500),
                "}".repeat(101)
            ),
        ),
        (
            "people/codemeta.json",
            format!(
                r#"{{{context},{},"author":[{},{},{}]}}"#,
                keys(500),
                person(r#""Brown University""#),
                person(r#""Brown University""#),
                person("0"),
            ),
        ),
    ];
    let limit = 50_000;
    for files in [&cases[..1], &cases[1..2], &cases[2..], &cases[..]] {
        let files = || {
            files
                .iter()
                .map(|(label, text)| (*label, None, text.as_bytes()))
        };
        let full = validate(files(), ReportFormat::Json, "test");
        let all = full["findings"].as_array().map_or(0, Vec::len);
        assert!(all >= 500, "{all}");
        assert_eq!(full["summary"]["omitted"], serde_json::Value::Null);

        let cut = |format| validate_within(files(), format, "test", limit);
        let report = cut(ReportFormat::Json);
        let kept = report["findings"].as_array().map_or(0, Vec::len);
        let omitted = report["summary"]["omitted"].as_u64().unwrap_or_default() as usize;
        assert!(kept > 0 && omitted > 0, "{kept} {omitted}");
        assert_eq!(kept + omitted, all);
        for count in ["files", "errors", "warnings", "info"] {
            assert_eq!(report["summary"][count], full["summary"][count], "{count}");
        }

        let jsonl = cut(ReportFormat::Jsonl);
        let lines: Vec<serde_json::Value> = jsonl["jsonl"]
            .as_str()
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or_default())
            .collect();
        let left_out: u64 = lines
            .iter()
            .filter_map(|line| line["omitted"].as_u64())
            .sum();
        assert_eq!(left_out as usize, omitted);

        let sarif = cut(ReportFormat::Sarif);
        let run = &sarif["runs"][0];
        assert_eq!(run["properties"]["omitted"], omitted);
        assert_eq!(run["results"].as_array().map_or(0, Vec::len), kept);

        for report in [report, jsonl, sarif] {
            // One finding may pass the limit.
            let size = report.to_string().len();
            assert!(size < 2 * limit, "{size}");
        }
    }
}

#[test]
fn each_wrong_prefix_gets_its_finding_and_a_repeated_file_does_not() {
    let text = br#"{"@context":["https://w3id.org/codemeta/3.0",
        {"codemeta":"https://example.org/a/","schema":"https://example.org/b/"}],"nick":1}"#;
    let file = ("codemeta.json", None, text);
    for files in [vec![file], vec![file, file]] {
        let report = validate(files, ReportFormat::Json, "test");
        let findings: Vec<_> = report["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|finding| (finding["rule"].as_str(), finding["message"].as_str()))
            .collect();
        let prefix = Some("context-prefix-mismatch");
        assert_eq!(
            findings,
            [
                (
                    prefix,
                    Some(r#"codemeta is "https://example.org/a/", not a CodeMeta term namespace"#)
                ),
                (
                    prefix,
                    Some(r#"schema is "https://example.org/b/", not schema.org"#)
                ),
                (Some("unknown-term"), Some("not a CodeMeta 3.0 term")),
            ]
        );
    }
}
