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

/// Text from a file, its path or a saved capture must not drive the terminal, in any report.
#[test]
fn no_command_prints_terminal_controls_from_a_file() {
    const UNSAFE: &str = "\u{7f}\u{85}\u{9b}\u{2028}\u{2029}\u{202a}\u{202e}\u{2066}\u{2069}";
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join(".git")).unwrap();
    let codemeta = |name: &str, extra: &str| {
        format!(
            r#"{{"@context":"https://w3id.org/codemeta/3.0","@type":"SoftwareSourceCode","name":"{name}","version":"1.0.0",{extra}"author":[{{"@type":"Person","givenName":"Ada","familyName":"Example"}}]}}"#
        )
    };
    fs::write(root.join("codemeta.json"), codemeta(UNSAFE, "")).unwrap();
    fs::write(
        root.join("CITATION.cff"),
        "cff-version: 1.2.0\nmessage: m\ntitle: ripple\nauthors:\n  - given-names: Ada\n    family-names: Example\n",
    )
    .unwrap();
    fs::write(
        root.join("out.bib"),
        format!("@software{{old, title = {{{UNSAFE}}}}}\n"),
    )
    .unwrap();
    fs::write(
        root.join("citesync.toml"),
        "source = 'CITATION.cff'\n[managed]\n'out.bib' = 'bibtex'\n",
    )
    .unwrap();
    fs::write(
        root.join("bad.json"),
        codemeta("ripple", &format!(r#""x{UNSAFE}":1,"#)),
    )
    .unwrap();
    let missing = format!("{UNSAFE}.json");
    for (arguments, code) in [
        (&["lint", "bad.json"][..], 1),
        (&["lint", "--json", "bad.json"], 1),
        (&["lint", "--format", "jsonl", "bad.json"], 1),
        (&["lint", "--format", "sarif", "bad.json"], 1),
        (&["check"], 1),
        (&["check", "--json"], 1),
        (&["write", "--dry-run"], 1),
        (&["generate", "codemeta.json"], 0),
        (&["export", "--json", "--format", "cff", "codemeta.json"], 0),
        (&["lint", &missing], 3),
        (&["lint", "--json", &missing], 3),
        (&["check", "--root", &missing], 3),
        (&["check", "--source", &missing], 2),
        (&["check", &missing], 2),
        (&[&missing], 2),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(arguments)
            .current_dir(root)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{arguments:?}: {output:?}"
        );
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        let raw = text
            .chars()
            .find(|&ch| UNSAFE.contains(ch) || ch.is_control() && !matches!(ch, '\n' | '\t'));
        assert_eq!(raw, None, "{arguments:?}: {text:?}");
        // The characters are shown escaped, not dropped.
        assert!(
            text.contains("202e") || text.contains("%E2%80%AE"),
            "{arguments:?}: {text:?}"
        );
        if arguments.contains(&"--json") {
            serde_json::from_str::<serde_json::Value>(&text).unwrap();
        }
    }
}

#[test]
fn a_usage_error_report_says_what_is_wrong_and_what_is_valid() {
    let run = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(arguments)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        output
    };
    for (arguments, message, help) in [
        (
            &["export", "--json"][..],
            "the following required arguments were not provided: --format <FORMAT> <FILE>",
            None,
        ),
        (
            &["export", "x.json", "--json", "--format", "nope"],
            "invalid value 'nope' for '--format <FORMAT>'",
            Some("[possible values: apa, bibtex, "),
        ),
        (
            &["check", "--json", "--sources", "x"],
            "unexpected argument '--sources' found",
            Some("tip: a similar argument exists: '--source'"),
        ),
        (
            &["--json"],
            "'citesync' requires a subcommand but one was not provided",
            Some("[subcommands: lint, "),
        ),
    ] {
        let output = run(arguments);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["error"], message);
        assert_eq!(report["errors"][0]["message"], message);
        let found = report["errors"][0]["help"].as_str();
        assert_eq!(found.is_some(), help.is_some(), "{report}");
        assert!(
            found
                .unwrap_or_default()
                .starts_with(help.unwrap_or_default()),
            "{report}"
        );
    }
    // A refused URL is not echoed: CI logs keep stderr.
    for arguments in [
        &["lint-url", "https://ada:secret@example.org/"][..],
        &["lint-url", "https://example.org:8443/?token=secret"],
        &[
            "lint-url",
            "https://example.org/",
            "https://ada:secret@example.org/",
        ],
        &["cite", "https://secret@github.com/ada/ripple"],
        &[
            "cite",
            "10.1000/abc",
            "--openalex",
            "https://secret@openalex.org/",
        ],
    ] {
        for json in [&[][..], &["--json"]] {
            let output = run(&[arguments, json].concat());
            let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
            assert!(!text.contains("secret"), "{text}");
            assert!(text.contains("<hidden>"), "{text}");
        }
    }
}

#[test]
fn an_unreachable_api_is_named_with_the_cause() {
    // Nothing listens on the port once the listener is dropped.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    for arguments in [
        ["lint-url", "https://example.org/codemeta.json"],
        ["cite", "10.1000/abc"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(arguments)
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .env("ALL_PROXY", format!("http://127.0.0.1:{port}"))
            .env("HTTPS_PROXY", format!("http://127.0.0.1:{port}"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3));
        let text = String::from_utf8(output.stderr).unwrap();
        let cause = text.strip_prefix("error: cannot reach the CiteSync API: ");
        assert!(
            cause.is_some_and(|cause| !cause.trim().is_empty()),
            "{text}"
        );
    }
}

/// The JSON error report can't reach a full disk, so stderr gets the message.
#[cfg(target_os = "linux")]
#[test]
fn a_json_report_that_cannot_be_written_falls_back_to_stderr() {
    for (arguments, code) in [
        (&["rules", "--json"][..], 3),
        (&["lint", "--json", "missing.json"], 3),
        (&["lint", "--json"], 2),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .args(arguments)
            .stdout(fs::File::create("/dev/full").unwrap())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.starts_with("error: "), "{arguments:?}: {text}");
    }
}
