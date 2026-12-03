use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const SOURCE: &str = include_str!("../../../tests/fixtures/synthetic-agree/codemeta.json");
const BIB: &str = include_str!("fixtures/citation-export/software.bib");

fn run(root: &Path, args: &[&str], code: i32) -> std::io::Result<Output> {
    let output = Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .current_dir(root)
        .args(args)
        .output()?;
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

fn report(root: &Path, command: &str, code: i32) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(serde_json::from_slice(
        &run(root, &[command, "--json"], code)?.stdout,
    )?)
}

#[test]
fn checks_previews_and_regenerates_configured_exports() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("docs/citation.bib");
    fs::write(root.path().join("codemeta.json"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = \"codemeta.json\"\nexports = [\"docs/citation.bib\"]\n",
    )?;

    let checked = report(root.path(), "check", 1)?;
    assert_eq!(checked["findings"][0]["rule"], "export-stale");
    assert_eq!(checked["findings"][0]["message"], "missing");
    assert_eq!(checked["summary"]["files"], 1);
    let diff = run(root.path(), &["write", "--diff"], 1)?;
    assert!(String::from_utf8_lossy(&diff.stdout).contains("+++ b/docs/citation.bib"));
    assert!(!root.path().join("docs").exists());

    let written = report(root.path(), "write", 0)?;
    assert_eq!(written["written_files"], json!(["docs/citation.bib"]));
    assert_eq!(written["fixed"], 1);
    assert_eq!(fs::read_to_string(&path)?, BIB);

    fs::write(&path, BIB.replace('\n', "\r\n"))?;
    let repeat = report(root.path(), "write", 0)?;
    assert_eq!(repeat["written_files"], json!([]));
    assert_eq!(fs::read_to_string(&path)?, BIB.replace('\n', "\r\n"));

    fs::write(&path, "obsolete\n")?;
    let checked = report(root.path(), "check", 1)?;
    assert_eq!(
        checked["findings"][0]["message"],
        "differs from what the source gives"
    );
    report(root.path(), "write", 0)?;
    assert_eq!(fs::read_to_string(&path)?, BIB);
    Ok(())
}

#[test]
fn handles_refusals_and_leaves_multi_source_exports_alone() -> Result<(), Box<dyn std::error::Error>>
{
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("codemeta.json"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = \"codemeta.json\"\nexports = [\"citation.datacite.xml\", \"citation.bib\", \"external.jsonld\"]\n",
    )?;
    fs::create_dir(root.path().join("citation.bib"))?;
    let checked = report(root.path(), "check", 1)?;
    assert_eq!(
        checked["findings"][0]["message"],
        "can't be written: a link, a folder, or under a file"
    );
    assert!(
        checked["findings"][1]["message"]
            .as_str()
            .is_some_and(|s| s.starts_with("can't be made: no file gives a publisher"))
    );
    assert_eq!(checked["findings"][2]["rule"], "not-checked");

    fs::write(
        root.path().join(".zenodo.json"),
        r#"{"title":"synthagree"}"#,
    )?;
    let written = report(root.path(), "write", 0)?;
    assert_eq!(written["written_files"], json!([]));
    assert!(written["findings"].as_array().is_some_and(|findings| {
        findings.iter().any(|finding| {
            finding["file"] == "citation.datacite.xml" && finding["rule"] == "not-checked"
        })
    }));
    assert!(!root.path().join("citation.datacite.xml").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn never_follows_export_symlinks_including_parent_directories()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let held = outside.path().join("held.bib");
    fs::write(&held, "keep")?;
    fs::write(root.path().join("codemeta.json"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = \"codemeta.json\"\nexports = [\"linked.bib\", \"linked/citation.bib\"]\n",
    )?;
    symlink(&held, root.path().join("linked.bib"))?;
    symlink(outside.path(), root.path().join("linked"))?;
    let written = report(root.path(), "write", 1)?;
    assert_eq!(written["summary"]["errors"], 2);
    assert_eq!(written["written_files"], json!([]));
    assert_eq!(fs::read_to_string(&held)?, "keep");
    assert!(!outside.path().join("citation.bib").exists());
    Ok(())
}

#[test]
fn does_not_overwrite_exports_for_source_text_with_controls()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("codemeta.json"),
        SOURCE.replace("synthagree", r"synth\u0000agree"),
    )?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = \"codemeta.json\"\nexports = [\"citation.bib\"]\n",
    )?;
    let path = root.path().join("citation.bib");
    fs::write(&path, "original")?;
    let written = report(root.path(), "write", 0)?;
    assert_eq!(written["findings"][0]["rule"], "not-checked");
    assert_eq!(written["written_files"], json!([]));
    assert_eq!(fs::read_to_string(path)?, "original");
    Ok(())
}

#[test]
fn rejects_outputs_that_would_have_to_be_both_files_and_directories()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("codemeta.json"), SOURCE)?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = \"codemeta.json\"\nexports = [\"out.bib\", \"out.bib/nested.ris\"]\n",
    )?;
    let written = report(root.path(), "write", 1)?;
    assert_eq!(written["summary"]["errors"], 2);
    assert_eq!(written["written_files"], json!([]));
    assert!(!root.path().join("out.bib").exists());
    Ok(())
}
