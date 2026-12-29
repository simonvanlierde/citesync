//! The R, Maven, Julia, Composer and Quarto readers on converted values and untrusted input.

use citesync_core::{Input, Options, ReportFormat, discover_paths, export, validate};
use serde_json::Value;

fn codemeta(name: &str, text: &str) -> Result<Value, String> {
    let out = export(name, text.as_bytes(), "codemeta-3.0", None)?;
    serde_json::from_str(&out).map_err(|error| error.to_string())
}

fn findings(name: &str, text: &str) -> Vec<(String, String)> {
    let report = validate(
        [(name, Some(name), text.as_bytes())],
        ReportFormat::Json,
        "0",
    );
    report["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|finding| {
            let text = |key: &str| finding[key].as_str().unwrap_or_default().to_owned();
            (text("rule"), text("term"))
        })
        .collect()
}

#[test]
fn hostile_and_malformed_files_are_errors_to_export_and_lint() {
    let deep = |open: &str| open.repeat(100_000 / open.len());
    let r = |authors: &str| format!("Package: pkg\nVersion: 1.0\nAuthors@R: {authors}\n");
    let cases = [
        (
            "pom.xml",
            "<!DOCTYPE project [<!ENTITY a \"aaaa\">]><project><name>&a;</name></project>".into(),
        ),
        (
            "pom.xml",
            "<!DOCTYPE project SYSTEM \"file:///etc/passwd\"><project/>".into(),
        ),
        (
            "pom.xml",
            "<project><name>&unknown;</name></project>".into(),
        ),
        ("pom.xml", "<project><name>open".into()),
        ("pom.xml", "<other/>".into()),
        (
            "pom.xml",
            "<project xmlns=\"https://example.org/ns\"/>".into(),
        ),
        ("pom.xml", deep("<a>")),
        ("DESCRIPTION", "not a field".into()),
        ("DESCRIPTION", " continued".into()),
        ("DESCRIPTION", "Package: pkg\nPackage: pkg\n".into()),
        ("DESCRIPTION", "Package: pkg\n\nPackage: two\n".into()),
        ("DESCRIPTION", "Package: -\n".into()),
        ("DESCRIPTION", r("system('id')")),
        ("DESCRIPTION", r("person(\"Ada\"")),
        ("DESCRIPTION", r("person(\"Ada\\")),
        ("DESCRIPTION", r("person(\"\\u{110000}\")")),
        ("DESCRIPTION", r(&deep("c("))),
        ("Project.toml", "name = ".into()),
        ("Project.toml", format!("a = {}", deep("["))),
        (
            "Project.toml",
            "name = 'a'\nauthors = 'Ada Example'\n".into(),
        ),
        ("Project.toml", "name = 'a'\nauthors = [1]\n".into()),
        (
            "Project.toml",
            "name = 'a'\nauthors = ['<ada@example.org>']\n".into(),
        ),
        ("composer.json", "[]".into()),
        ("composer.json", deep("[")),
        ("composer.json", "{\"name\": 1}".into()),
        ("_extension.yml", "title: [".into()),
        ("_extension.yml", "- title".into()),
        ("_extension.yml", format!("title: {}", deep("["))),
        ("_extension.yml", "title: a\ntitle: b\n".into()),
        ("_extension.yml", "title: a\nauthor: [Ada Example]\n".into()),
    ];
    for (name, text) in cases {
        let shown: String = text.chars().take(80).collect();
        assert!(codemeta(name, &text).is_err(), "{name}: {shown}");
        assert!(
            findings(name, &text).contains(&("unreadable".into(), String::new())),
            "{name}: {shown}"
        );
    }
}

#[test]
fn values_are_converted_as_each_row_says() -> Result<(), String> {
    let r = codemeta(
        "DESCRIPTION",
        "Package: pkg\nVersion: 1.0\nDate: 1 March\nLicense: GPL-2 | LGPL (== 2.1)\n\
         URL: https://example.org, https://github.com/example-lab/pkg/\n\
         Authors@R: person('Example Lab', role = c('aut', 'ctb'))\n",
    )?;
    assert_eq!(r["name"], "pkg");
    assert_eq!(r["datePublished"], Value::Null);
    assert_eq!(r["codeRepository"], "https://github.com/example-lab/pkg");
    assert_eq!(
        r["license"],
        serde_json::json!([
            "https://spdx.org/licenses/GPL-2.0-only",
            "https://spdx.org/licenses/LGPL-2.1-only"
        ])
    );
    assert_eq!(r["author"][0]["@type"], "Organization");
    assert_eq!(r["author"][0]["name"], "Example Lab");
    assert_eq!(r["contributor"], Value::Null);
    let tracker = codemeta(
        "DESCRIPTION",
        "Package: pkg\nVersion: 1.0\nBugReports: https://gitlab.com/example-lab/pkg/-/issues\n\
         Authors@R: person('Ada', 'Example', role = 'aut')\n",
    )?;
    assert_eq!(
        tracker["codeRepository"],
        "https://gitlab.com/example-lab/pkg"
    );

    let pom = codemeta(
        "pom.xml",
        "<project><artifactId>a</artifactId><version>${revision}</version>\
         <parent><version>9</version></parent><url>https://example.org</url>\
         <developers><developer><name>Ada Example</name></developer></developers>\
         <licenses><license><name>mit</name></license><license><name>Apache-2.0</name></license>\
         </licenses></project>",
    )?;
    assert_eq!(pom["name"], "a");
    assert_eq!(pom["version"], Value::Null);
    assert_eq!(
        pom["license"],
        serde_json::json!([
            "https://spdx.org/licenses/MIT",
            "https://spdx.org/licenses/Apache-2.0"
        ])
    );

    let composer = codemeta(
        "composer.json",
        r#"{"name":"example-lab/a","license":"(mit or Apache-2.0)","authors":[{"name":"Ada Example"}],"time":"2026-03-01T10:00:00Z"}"#,
    )?;
    assert_eq!(composer["datePublished"], "2026-03-01");
    assert_eq!(composer["license"].as_array().map(Vec::len), Some(2));
    Ok(())
}

#[test]
fn lint_reports_the_description_values_it_leaves_out() {
    let text = "Package: pkg\nVersion: 1.0\nLicense: file LICENSE\nDate: soon\n\
                Author: Ada Example\nURL: https://example.org\n";
    let omitted: Vec<_> = ["author", "codeRepository", "datePublished", "license"]
        .map(|term| ("metadata-omitted".into(), term.into()))
        .into();
    assert_eq!(findings("DESCRIPTION", text), omitted);
}

#[test]
fn discovery_reads_extension_files_but_no_other_import() -> Result<(), String> {
    let paths = discover_paths(&Input::Missing, Options::default())?;
    for name in ["_extension.yml", "_extension.yaml"] {
        assert!(paths.contains(name), "{name}");
    }
    for name in [
        "DESCRIPTION",
        "Project.toml",
        "JuliaProject.toml",
        "composer.json",
        "pom.xml",
    ] {
        assert!(!paths.contains(name), "{name}");
        let named = Options {
            source: Some(name),
            ..Options::default()
        };
        assert!(discover_paths(&Input::Missing, named)?.contains(name));
    }
    Ok(())
}
