use std::fs;
use std::process::Command;

static SOURCE: &str = "{\"@context\":\"https://w3id.org/codemeta/4.0\",\"name\":\"Lensgrind\",\"version\":\"1.2.3\"}\n";
static TARGET: &str = "\u{feff}# Release metadata\r\n---\r\ncff-version: 1.2.0\r\ntitle: 'Lensgrind'\r\nversion: \"0.1.0\" # Keep the pin\r\n...\r\n";

#[test]
fn check_diff_and_write_use_the_same_plan() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("codemeta.json"), SOURCE)?;
    let target = root.path().join("CITATION.cff");
    fs::write(&target, TARGET)?;
    let run = |subcommand, extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .current_dir(root.path())
            .args([
                subcommand,
                "--source",
                "codemeta.json",
                "--target",
                "CITATION.cff",
                "--term",
                "version",
            ])
            .args(extra)
            .output()
    };
    let report = run("check", &[])?;
    assert_eq!(report.status.code(), Some(1), "{:?}", report.stderr);
    let json: serde_json::Value = serde_json::from_slice(&report.stdout)?;
    assert_eq!(json["findings"][0]["rule"], "version-mismatch");
    assert_eq!(json["summary"]["files"], 2);

    let diff = run("write", &["--diff"])?;
    assert_eq!(diff.status.code(), Some(1), "{:?}", diff.stderr);
    assert!(std::str::from_utf8(&diff.stdout)?.contains("+version: \"1.2.3\" # Keep the pin"));
    assert_eq!(fs::read_to_string(&target)?, TARGET);

    let applied = run("write", &[])?;
    assert_eq!(applied.status.code(), Some(0), "{:?}", applied.stderr);
    let applied_json: serde_json::Value = serde_json::from_slice(&applied.stdout)?;
    assert_eq!(applied_json["fixed"], 1);
    assert_eq!(applied_json["summary"]["errors"], 0);
    assert_eq!(applied_json["findings"], serde_json::json!([]));
    let expected = TARGET.replace("0.1.0", "1.2.3");
    assert_eq!(fs::read_to_string(&target)?, expected);
    assert_eq!(run("write", &[])?.status.code(), Some(0));
    assert_eq!(fs::read_to_string(&target)?, expected);
    Ok(())
}

#[test]
fn a_refused_write_does_not_change_the_target() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("codemeta.json"), SOURCE)?;
    let target = root.path().join("CITATION.cff");
    let original = "cff-version: 1.2.0\nversion: &shared 0.1.0\nother: *shared\n";
    fs::write(&target, original)?;
    let result = Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .current_dir(root.path())
        .args([
            "write",
            "--source",
            "codemeta.json",
            "--target",
            "CITATION.cff",
            "--term",
            "version",
        ])
        .output()?;
    assert_eq!(result.status.code(), Some(3));
    assert!(std::str::from_utf8(&result.stderr)?.contains("anchors"));
    assert_eq!(fs::read_to_string(&target)?, original);
    Ok(())
}

#[test]
fn code_meta_keeps_the_existing_mapped_alternative() -> Result<(), String> {
    let old =
        "{ \"@context\": \"https://w3id.org/codemeta/4.0\", \"softwareVersion\": \"0.1.0\" }\n";
    let cff = "cff-version: 1.2.0\nversion: 1.2.3\n";
    let plan = citesync_rust::sync::plan_sync(
        "CITATION.cff",
        cff,
        "codemeta.json",
        old,
        &["version"],
        true,
    )?;
    assert_eq!(plan.replacement, Some(old.replace("0.1.0", "1.2.3")));
    Ok(())
}

#[test]
fn the_author_crosswalk_moves_cff_comments_with_their_people() -> Result<(), String> {
    let source = r#"{"@context":"https://w3id.org/codemeta/4.0","author":[
        {"givenName":"Grace", "familyName":"Hopper"},
        {"givenName":"Ada", "familyName":"Lovelace"}
    ]}"#;
    let first = "  # Ada's contribution\n  - given-names: Ada # First implementation\n    family-names: Lovelace\n";
    let second = "  # Grace's contribution\n  - given-names: Grace\n    family-names: Hopper\n";
    let header = "cff-version: 1.2.0\nauthors:\n";
    let tail = "# Retain after authors\nlicense: MIT\n";
    let input = format!("{header}{first}{second}{tail}");
    let expected = format!("{header}{second}{first}{tail}");
    let plan = citesync_rust::sync::plan_sync(
        "codemeta.json",
        source,
        "CITATION.cff",
        &input,
        &["author"],
        true,
    )?;
    assert_eq!(plan.report.exit_code(), 1);
    assert_eq!(plan.replacement.as_deref(), Some(expected.as_str()));
    let repeated = citesync_rust::sync::plan_sync(
        "codemeta.json",
        source,
        "CITATION.cff",
        &expected,
        &["author"],
        true,
    )?;
    assert_eq!(repeated.report.exit_code(), 0);
    assert!(repeated.replacement.is_none());
    Ok(())
}

#[test]
fn reads_a_package_source_and_preserves_a_spdx_url_slot() -> Result<(), String> {
    let source = r#"
[project]
name = "lensgrind"
version = "1.2.3"
license = "Apache-2.0"
"#;
    let input = r#"{"@context":"https://w3id.org/codemeta/4.0","version":"0.1.0","license":"https://spdx.org/licenses/MIT"}"#;
    let plan = citesync_rust::sync::plan_sync(
        "pyproject.toml",
        source,
        "codemeta.json",
        input,
        &["version", "license"],
        true,
    )?;
    assert_eq!(
        plan.replacement,
        Some(
            input
                .replace("0.1.0", "1.2.3")
                .replace("/MIT", "/Apache-2.0")
        )
    );
    let unchanged = citesync_rust::sync::plan_sync(
        "pyproject.toml",
        source,
        "codemeta.json",
        &input
            .replace("0.1.0", "v1.2.3.0")
            .replace("/MIT", "/apache-2.0"),
        &["version", "license"],
        true,
    )?;
    assert!(unchanged.replacement.is_none());
    Ok(())
}

#[test]
fn configured_batch_writes_only_after_all_targets_have_plans()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("pyproject.toml"),
        "[project]\nname = 'lensgrind'\nversion = '1.2.3'\n",
    )?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = 'pyproject.toml'\nfiles = ['CITATION.cff', 'codemeta.json']\n",
    )?;
    let cff = root.path().join("CITATION.cff");
    let cm = root.path().join("codemeta.json");
    fs::write(&cff, TARGET)?;
    fs::write(&cm, "{")?;
    let write = || {
        Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .current_dir(root.path())
            .args(["write", "--term", "version", "--json"])
            .output()
    };
    let failed = write()?;
    assert_eq!(failed.status.code(), Some(3), "{:?}", failed.stderr);
    assert_eq!(fs::read_to_string(&cff)?, TARGET);
    assert_eq!(fs::read_to_string(&cm)?, "{");
    fs::write(&cm, SOURCE.replace("1.2.3", "0.1.0"))?;
    let outcome = write()?;
    assert_eq!(outcome.status.code(), Some(0), "{:?}", outcome.stderr);
    let output: serde_json::Value = serde_json::from_slice(&outcome.stdout)?;
    assert_eq!(
        output["written_files"],
        serde_json::json!(["CITATION.cff", "codemeta.json"])
    );
    assert_eq!(output["fixed"], 2);
    assert_eq!(fs::read_to_string(&cff)?, TARGET.replace("0.1.0", "1.2.3"));
    assert_eq!(fs::read_to_string(&cm)?, SOURCE);
    Ok(())
}
