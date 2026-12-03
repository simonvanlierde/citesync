use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn cli(root: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .current_dir(root)
        .args(args)
        .output()
}

fn report(output: &Output, code: i32) -> Result<Value, serde_json::Error> {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
}

const SOURCE: &str = "cff-version: 1.2.0\ntitle: Rain gauge\nversion: '1.2.3'\nlicense: MIT\n";

#[test]
fn uses_project_terms_and_checks_selected_required_fields_after_a_fill()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("CITATION.cff"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        r#"
files = ["codemeta.json"]
ignore = ["name-mismatch"]
[required-fields]
"codemeta.json" = ["license"]
".zenodo.json" = ["identifier"]
[fill-missing]
"codemeta.json" = ["license"]
"#,
    )?;
    let target = root.path().join("codemeta.json");
    fs::write(
        &target,
        r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Locally named","version":"1.0.0"}"#,
    )?;

    let before = report(&cli(root.path(), &["check", "--format", "json"])?, 1)?;
    assert_eq!(before["summary"]["errors"], 3);
    assert!(before["native_scope"].is_object());
    let after = report(&cli(root.path(), &["write", "--json"])?, 1)?;
    assert_eq!(after["fixed"], 2);
    assert_eq!(after["written_files"], json!(["codemeta.json"]));
    assert_eq!(after["summary"]["errors"], 1);
    assert_eq!(
        after["findings"][0]["message"],
        "required file is missing (edit it by hand)"
    );
    let changed: Value = serde_json::from_slice(&fs::read(&target)?)?;
    assert_eq!(changed["license"], "MIT");
    assert_eq!(changed["version"], "1.2.3");
    assert_eq!(changed["name"], "Locally named");
    let repeat = report(&cli(root.path(), &["write"])?, 1)?;
    assert_eq!(repeat["fixed"], 0);
    assert_eq!(repeat["written_files"], json!([]));
    Ok(())
}

#[test]
fn dataset_context_type_and_licence_are_repaired_without_changing_software()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("CITATION.cff"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        r#"
codemeta-version = "4.0"
dataset-codemeta = "measurements.json"
dataset-license = "CC-BY-4.0"
"#,
    )?;
    let dataset = root.path().join("measurements.json");
    fs::write(
        &dataset,
        r#"{"@context":["https://w3id.org/codemeta/3.0",{"example":"https://example.org/"}],"type":["SoftwareSourceCode"],"license":"https://spdx.org/licenses/MIT","example:held":true}"#,
    )?;
    let software = root.path().join("codemeta.json");
    let unchanged = r#"{"@context":"https://w3id.org/codemeta/4.0","@type":"SoftwareSourceCode","license":"MIT"}"#;
    fs::write(&software, unchanged)?;
    let before = report(&cli(root.path(), &["check"])?, 1)?;
    assert_eq!(before["summary"]["errors"], 3);
    let after = report(&cli(root.path(), &["write"])?, 0)?;
    assert_eq!(after["fixed"], 3);
    assert_eq!(after["written_files"], json!(["measurements.json"]));
    let found: Value = serde_json::from_slice(&fs::read(dataset)?)?;
    assert_eq!(
        found["type"],
        json!(["SoftwareSourceCode", "https://schema.org/Dataset"])
    );
    assert_eq!(found["@context"][0], "https://w3id.org/codemeta/4.0");
    assert_eq!(
        found["@context"][1],
        json!({"example":"https://example.org/"})
    );
    assert_eq!(found["license"], "https://spdx.org/licenses/CC-BY-4.0");
    assert_eq!(found["example:held"], true);
    assert_eq!(fs::read_to_string(software)?, unchanged);
    assert_eq!(
        fs::read_to_string(root.path().join("CITATION.cff"))?,
        SOURCE
    );
    Ok(())
}

#[test]
fn writes_only_manifest_terms_enabled_in_the_configuration()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("CITATION.cff"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        r#"
manifests = ["pyproject.toml", "Cargo.toml"]
write-manifests = ["version"]
"#,
    )?;
    let pyproject = root.path().join("pyproject.toml");
    let cargo = root.path().join("Cargo.toml");
    let first = "[project]\r\nname = 'lensgrind'\r\nversion = '0.1.0' # Python pin\r\nlicense = 'Apache-2.0'\r\n";
    let second =
        "[package]\nname = \"lensgrind\"\nversion = \"0.1.0\" # Rust pin\nlicense = \"MIT\"\n";
    fs::write(&pyproject, first)?;
    fs::write(&cargo, second)?;
    let before = report(&cli(root.path(), &["check"])?, 1)?;
    assert_eq!(before["summary"]["errors"], 3);
    let after = report(&cli(root.path(), &["write"])?, 1)?;
    assert_eq!(after["fixed"], 2);
    assert_eq!(after["summary"]["errors"], 1);
    assert_eq!(after["findings"][0]["rule"], "license-mismatch");
    assert_eq!(
        fs::read_to_string(&pyproject)?,
        first.replace("0.1.0", "1.2.3")
    );
    assert_eq!(
        fs::read_to_string(&cargo)?,
        second.replace("0.1.0", "1.2.3")
    );
    Ok(())
}

#[test]
fn creates_a_configured_dataset_without_replacing_existing_files()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let software = r#"{"@context":"https://w3id.org/codemeta/4.0","@type":"SoftwareSourceCode","name":"Rain gauge","version":"1.0.0","license":"MIT"}"#;
    let dataset = root.path().join("data/measurements.json");
    fs::write(root.path().join("codemeta.json"), software)?;
    fs::write(
        root.path().join("citesync.toml"),
        r#"
source = "codemeta.json"
codemeta-version = "4.0"
dataset-codemeta = "data/measurements.json"
dataset-license = "CC-BY-4.0"
"#,
    )?;
    assert_eq!(
        report(&cli(root.path(), &["check"])?, 1)?["findings"][0]["rule"],
        "file-missing"
    );
    let diff = cli(root.path(), &["write", "--diff"])?;
    assert_eq!(
        diff.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&diff.stderr)
    );
    assert!(
        std::str::from_utf8(&diff.stdout)?
            .starts_with("--- /dev/null\n+++ b/data/measurements.json")
    );
    assert!(!root.path().join("data").exists());
    let write = report(&cli(root.path(), &["write"])?, 0)?;
    assert_eq!(write["fixed"], 1);
    let first = fs::read(&dataset)?;
    let data: Value = serde_json::from_slice(&first)?;
    assert_eq!(data["@context"], "https://w3id.org/codemeta/4.0");
    assert_eq!(data["@type"], "https://schema.org/Dataset");
    assert_eq!(data["license"], "https://spdx.org/licenses/CC-BY-4.0");
    assert_eq!(report(&cli(root.path(), &["write"])?, 0)?["fixed"], 0);
    assert_eq!(fs::read(dataset)?, first);
    assert_eq!(
        fs::read_to_string(root.path().join("codemeta.json"))?,
        software
    );
    Ok(())
}

#[test]
fn encodes_pep440_source_version_for_cargo_and_pep621_targets()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("CITATION.cff"),
        SOURCE.replace("1.2.3", "v2.1-rc.2"),
    )?;
    fs::write(
        root.path().join("citesync.toml"),
        r#"
manifests = ["pyproject.toml", "Cargo.toml"]
write-manifests = ["version"]
"#,
    )?;
    let cargo = root.path().join("Cargo.toml");
    let pyproject = root.path().join("pyproject.toml");
    fs::write(&cargo, "[package]\nversion = \"0.1.0\" # Cargo\n")?;
    fs::write(&pyproject, "[project]\nversion = '0.1.0' # Python\n")?;
    assert_eq!(report(&cli(root.path(), &["write"])?, 0)?["fixed"], 2);
    assert_eq!(
        fs::read_to_string(cargo)?,
        "[package]\nversion = \"2.1.0-rc.2\" # Cargo\n"
    );
    assert_eq!(
        fs::read_to_string(pyproject)?,
        "[project]\nversion = '2.1rc2' # Python\n"
    );
    assert_eq!(
        report(&cli(root.path(), &["check"])?, 0)?["summary"]["errors"],
        0
    );
    Ok(())
}

#[test]
fn repository_checks_find_the_newest_tag_without_changing_release_metadata()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let package = root.path().join("package");
    let loose = root.path().join(".git/refs/tags");
    fs::create_dir(&package)?;
    fs::create_dir_all(loose.join("nested"))?;
    fs::write(root.path().join(".git/HEAD"), "ref: refs/heads/main\n")?;
    fs::write(
        root.path().join(".git/packed-refs"),
        "# pack-refs with: peeled\na refs/tags/v1.9.0\n^peeled\nb refs/tags/v2.0.0rc1\n",
    )?;
    fs::write(loose.join("v1.10.0"), "a\n")?;
    fs::write(loose.join("nested/v99"), "a\n")?;
    fs::write(package.join("CITATION.cff"), SOURCE)?;
    let checked = report(&cli(&package, &["check", "--json"])?, 0)?;
    let finding = &checked["findings"][0];
    assert_eq!(finding["rule"], "version-behind-tag");
    assert_eq!(finding["severity"], "warning");
    assert_eq!(finding["file"], "CITATION.cff");
    assert_eq!(finding["term"], "version");
    assert_eq!(finding["message"], "1.2.3, the newest tag is v2.0.0rc1");
    let written = report(&cli(&package, &["write", "--json"])?, 0)?;
    assert_eq!(written["findings"][0]["rule"], "version-behind-tag");
    assert_eq!(
        written["findings"][0]["message"],
        "1.2.3, the newest tag is v2.0.0rc1 (edit it by hand)"
    );
    assert_eq!(fs::read_to_string(package.join("CITATION.cff"))?, SOURCE);
    fs::write(
        package.join("citesync.toml"),
        "ignore = [\"version-behind-tag\"]\n",
    )?;
    let ignored = report(&cli(&package, &["check", "--json"])?, 0)?;
    assert_eq!(ignored["findings"], json!([]));

    let worktree = root.path().join("worktree");
    let gitdir = root.path().join(".git/worktrees/example");
    fs::create_dir(&worktree)?;
    fs::create_dir_all(&gitdir)?;
    fs::write(gitdir.join("commondir"), "../..\n")?;
    fs::write(worktree.join(".git"), "gitdir: ../.git/worktrees/example\n")?;
    fs::write(worktree.join("CITATION.cff"), SOURCE)?;
    let checked = report(&cli(&worktree, &["check"])?, 0)?;
    assert_eq!(checked["findings"][0], *finding);
    Ok(())
}

#[test]
fn a_malformed_package_does_not_prevent_other_repository_edits()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("CITATION.cff"), SOURCE)?;
    let broken = root.path().join("package.json");
    fs::write(&broken, "{")?;
    let codemeta = root.path().join("codemeta.json");
    fs::write(
        &codemeta,
        r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Rain gauge","version":"0.1.0"}"#,
    )?;
    let checked = report(&cli(root.path(), &["check", "--json"])?, 1)?;
    assert!(checked["findings"].as_array().is_some_and(|findings| {
        findings.iter().any(|finding| {
            finding["file"] == "package.json"
                && finding["rule"] == "unreadable"
                && finding["line"] == 1
                && finding["column"] == 2
        })
    }));
    let dry = cli(root.path(), &["write", "--diff"])?;
    assert_eq!(dry.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&dry.stderr).contains("package.json:1:2: error[unreadable]"));
    assert!(String::from_utf8_lossy(&dry.stdout).contains("+++ b/codemeta.json"));
    let written = report(&cli(root.path(), &["write", "--json"])?, 1)?;
    assert_eq!(written["written_files"], json!(["codemeta.json"]));
    assert_eq!(fs::read_to_string(&broken)?, "{");
    let data: Value = serde_json::from_slice(&fs::read(codemeta)?)?;
    assert_eq!(data["version"], "1.2.3");
    Ok(())
}

#[test]
fn typst_manifest_checks_and_updates_only_a_publishable_version()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("CITATION.cff");
    fs::write(&source, SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        "manifests = [\"typst.toml\"]\nwrite-manifests = [\"version\"]\n",
    )?;
    let path = root.path().join("typst.toml");
    let original =
        "[package]\nname = 'rain-gauge'\nversion = '0.1.0' # keep the pin\nlicense = 'MIT'\n";
    fs::write(&path, original)?;
    let checked = report(&cli(root.path(), &["check", "--json"])?, 1)?;
    assert_eq!(checked["findings"][0]["rule"], "version-mismatch");
    assert_eq!(checked["findings"][0]["file"], "typst.toml");
    let written = report(&cli(root.path(), &["write", "--json"])?, 0)?;
    assert_eq!(written["written_files"], json!(["typst.toml"]));
    let upgraded = original.replace("0.1.0", "1.2.3");
    assert_eq!(fs::read_to_string(&path)?, upgraded);

    fs::write(&source, SOURCE.replace("1.2.3", "2.0rc1"))?;
    let refused = report(&cli(root.path(), &["write", "--json"])?, 1)?;
    assert_eq!(refused["written_files"], json!([]));
    assert_eq!(refused["findings"][0]["rule"], "version-mismatch");
    assert_eq!(fs::read_to_string(&path)?, upgraded);
    Ok(())
}

#[test]
fn composer_is_checked_only_when_configured_and_never_edited()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("CITATION.cff"), SOURCE)?;
    let path = root.path().join("composer.json");
    let original = r#"{"name":"example/rain-gauge","version":"0.1.0","license":"MIT"}"#;
    fs::write(&path, original)?;
    let default = report(&cli(root.path(), &["check", "--json"])?, 0)?;
    assert_eq!(default["summary"]["files"], 1);
    assert_eq!(default["findings"], json!([]));
    fs::write(
        root.path().join("citesync.toml"),
        "manifests = [\"composer.json\"]\nwrite-manifests = [\"version\"]\n",
    )?;
    let checked = report(&cli(root.path(), &["check", "--json"])?, 1)?;
    assert_eq!(checked["findings"][0]["rule"], "version-mismatch");
    assert_eq!(checked["findings"][0]["file"], "composer.json");
    let written = report(&cli(root.path(), &["write", "--json"])?, 1)?;
    assert_eq!(written["written_files"], json!([]));
    assert_eq!(fs::read_to_string(&path)?, original);
    Ok(())
}
