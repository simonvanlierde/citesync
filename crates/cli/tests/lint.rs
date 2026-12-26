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
    // The nameless author is also one check refuses.
    assert_eq!(lines.len(), 3, "{text}");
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

/// Every command that prints to stdout stops quietly when the reader has gone,
/// as in `citesync generate pyproject.toml | head`.
#[test]
fn closed_stdout_exits_without_an_error_message() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("CITATION.cff"),
        include_bytes!("../../core/tests/fixtures/CITATION.cff"),
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        include_bytes!("../../core/tests/fixtures/Cargo.toml"),
    )
    .unwrap();
    fs::write(
        root.join("citesync.toml"),
        include_bytes!("../../core/tests/fixtures/citesync.toml"),
    )
    .unwrap();
    let cff = root.join("CITATION.cff");
    let root = root.to_str().unwrap();
    let cff = cff.to_str().unwrap();
    for args in [
        vec!["rules"],
        vec!["generate", cff],
        vec!["export", cff, "--format", "bibtex"],
        vec!["lint", cff, "--json"],
        vec!["check", "--root", root],
        vec!["write", "--dry-run", "--root", root],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(&args)
            .stdout(writer)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "",
            "{args:?} printed an error"
        );
        assert_eq!(output.status.code(), Some(3), "{args:?}");
    }
}

#[test]
fn every_report_format_prints_its_report_and_sets_the_exit_code() {
    let directory = tempfile::tempdir().unwrap();
    let record = directory.path().join("codemeta.json");
    fs::write(
        &record,
        r#"{"@context":"https://w3id.org/codemeta/3.0","bad":1}"#,
    )
    .unwrap();
    let clean = directory.path().join("clean").join("codemeta.json");
    fs::create_dir(clean.parent().unwrap()).unwrap();
    fs::write(
        &clean,
        r#"{"@context":"https://w3id.org/codemeta/3.0","name":"x"}"#,
    )
    .unwrap();
    let run = |format: &str, path: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(["lint", "--format", format])
            .arg(path)
            .output()
            .unwrap()
    };
    let sarif = run("sarif", &record);
    assert_eq!(sarif.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&sarif.stdout).unwrap();
    assert_eq!(report["runs"][0]["results"][0]["ruleId"], "unknown-term");
    assert_eq!(run("sarif", &clean).status.code(), Some(0));
    let jsonl = run("jsonl", &record);
    assert_eq!(jsonl.status.code(), Some(1));
    let line: serde_json::Value = serde_json::from_slice(&jsonl.stdout).unwrap();
    assert_eq!(line["findings"][0]["term"], "bad");
    assert_eq!(run("jsonl", &clean).status.code(), Some(0));
    let json = run("json", &record);
    assert_eq!(json.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(report["findings"][0]["term"], "bad");
}

#[test]
fn a_panic_exits_3_with_a_report_request() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_citesync"))
        .arg("rules")
        .env("CITESYNC_PANIC_FOR_TEST", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{stderr}");
    assert!(stderr.starts_with("error: internal error"), "{stderr}");
    assert!(stderr.contains("citesync/issues"), "{stderr}");

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args(["rules", "--json"])
        .env("CITESYNC_PANIC_FOR_TEST", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let error = report["error"].as_str().unwrap();
    assert!(error.starts_with("internal error: "), "{error}");
    let help = report["errors"][0]["help"].as_str().unwrap();
    assert!(help.contains("citesync/issues"), "{help}");
}

/// Lint must not pass a document that check and export refuse to read.
#[test]
fn lint_and_export_agree_on_what_they_can_read() {
    let directory = tempfile::tempdir().unwrap();
    let codemeta = r#"{"@context":"https://w3id.org/codemeta/3.0","name":"ripple","version":1.10}"#;
    for (name, contents) in [
        (
            "pyproject.toml",
            "[project]\nname = 'ripple'\nversion = 1.10\n",
        ),
        ("pyproject.toml", "[tool.other]\nname = 'ripple'\n"),
        (
            "pyproject.toml",
            "[project]\nname = 'ripple'\nkeywords = 'a'\n",
        ),
        ("codemeta.json", codemeta),
        ("Cargo.toml", "[package]\nname = 'ripple'\nversion = 1.0\n"),
        (
            "Cargo.toml",
            "[package]\nname = 'ripple'\nversion = '1.0.0'\nauthors = ['Ada Example']\n",
        ),
        (
            "pyproject.toml",
            "[project]\nname = 'ripple'\nversion = '1.10'\nauthors = [{name = 'Ada Example'}]\n",
        ),
    ] {
        let path = directory.path().join(name);
        fs::write(&path, contents).unwrap();
        let run = |arguments: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_citesync"))
                .args(arguments)
                .arg(&path)
                .output()
                .unwrap()
                .status
                .code()
        };
        let lint = run(&["lint"]);
        let export = run(&["export", "--format", "cff"]);
        assert_eq!(
            lint == Some(0),
            export == Some(0),
            "{name} {contents:?}: lint {lint:?}, export {export:?}"
        );
    }
}

/// Every reader skips one byte order mark, and none reads a file that starts with two.
#[test]
fn every_format_reads_one_byte_order_mark_and_refuses_two() {
    const CODEMETA: &str = r#"{"@context":"https://w3id.org/codemeta/3.0","@type":"SoftwareSourceCode","name":"ripple","version":"1.0.0","author":[{"@type":"Person","givenName":"Ada","familyName":"Example"}]}"#;
    const CORE: &str = "Metadata-Version: 2.4\nName: ripple\nVersion: 1.0.0\nAuthor: Ada Example\n";
    // The workspace manifest, which only a Cargo member needs, gets the same marks.
    const WORKSPACE: &str =
        "[workspace]\nmembers = ['member']\n[workspace.package]\nversion = '1.0.0'\n";
    for (name, contents) in [
        (
            "CITATION.cff",
            "cff-version: 1.2.0\nmessage: m\ntitle: ripple\nversion: 1.0.0\nauthors:\n  - given-names: Ada\n    family-names: Example\n",
        ),
        ("codemeta.json", CODEMETA),
        (
            ".zenodo.json",
            r#"{"title":"ripple","version":"1.0.0","upload_type":"software","description":"d","creators":[{"name":"Example, Ada"}]}"#,
        ),
        (
            "pyproject.toml",
            "[project]\nname = 'ripple'\nversion = '1.0.0'\nauthors = [{name = 'Ada Example'}]\n",
        ),
        (
            "Cargo.toml",
            "[package]\nname = 'ripple'\nversion.workspace = true\nauthors = ['Ada Example']\n",
        ),
        (
            "package.json",
            r#"{"name":"ripple","version":"1.0.0","author":"Ada Example"}"#,
        ),
        ("PKG-INFO", CORE),
        ("METADATA", CORE),
    ] {
        for (marks, readable) in [("", true), ("\u{feff}", true), ("\u{feff}\u{feff}", false)] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().join("member");
            fs::create_dir(&root).unwrap();
            fs::write(
                directory.path().join("Cargo.toml"),
                format!("{marks}{WORKSPACE}"),
            )
            .unwrap();
            let path = root.join(name);
            fs::write(&path, format!("{marks}{contents}")).unwrap();
            fs::write(
                root.join("citesync.toml"),
                format!("{marks}source = '{name}'\n[managed]\n'out.bib' = 'bibtex'\n"),
            )
            .unwrap();
            let run = |arguments: &[&str], path: &std::path::Path| {
                Command::new(env!("CARGO_BIN_EXE_citesync"))
                    .args(arguments)
                    .arg(path)
                    .output()
                    .unwrap()
            };
            for (arguments, path, passes) in [
                (&["lint"][..], &path, 0),
                (&["export", "--format", "bibtex"], &path, 0),
                (&["generate"], &path, 0),
                (&["write", "--root"], &root, 0),
                (&["check", "--root"], &root, 0),
            ] {
                let output = run(arguments, path);
                let code = output.status.code();
                let failure = if arguments == ["lint"] { 1 } else { 3 };
                assert_eq!(
                    code,
                    Some(if readable { passes } else { failure }),
                    "{name} {marks:?} {arguments:?}: {output:?}"
                );
            }
        }
    }
}
