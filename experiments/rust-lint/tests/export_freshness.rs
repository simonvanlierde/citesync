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
fn handles_refusals_and_leaves_unsupported_metadata_exports_alone()
-> Result<(), Box<dyn std::error::Error>> {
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
    assert_eq!(checked["findings"][2]["rule"], "export-stale");
    assert_eq!(checked["findings"][2]["message"], "missing");

    fs::write(
        root.path().join("package.json"),
        r#"{"name":"synthagree","author":["not a single author"]}"#,
    )?;
    let written = report(root.path(), "write", 1)?;
    assert_eq!(written["written_files"], json!([]));
    assert!(written["findings"].as_array().is_some_and(|findings| {
        findings.iter().any(|finding| {
            finding["file"] == "citation.datacite.xml" && finding["rule"] == "not-checked"
        })
    }));
    assert!(!root.path().join("citation.datacite.xml").exists());
    Ok(())
}

#[test]
fn merges_the_source_then_peers_in_metadata_order_without_using_dataset_fields()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    fs::create_dir(path.join("a"))?;
    fs::create_dir(path.join("z"))?;
    fs::write(
        path.join("citesync.toml"),
        r#"source = "codemeta.json"
files = ["z/CITATION.cff", "a/CITATION.cff"]
dataset-codemeta = "measurements.json"
exports = ["citation.csl.json"]
ignore = ["name-mismatch", "version-mismatch"]
"#,
    )?;
    let source = r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Lens gauge"}"#;
    let early = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Old title\nversion: '1.2.3'\n";
    let late = early.replace("1.2.3", "2.0.0");
    fs::write(path.join("codemeta.json"), source)?;
    fs::write(path.join("a/CITATION.cff"), early)?;
    fs::write(path.join("z/CITATION.cff"), &late)?;
    fs::write(
        path.join("measurements.json"),
        r#"{"@context":"https://w3id.org/codemeta/4.0","@type":"https://schema.org/Dataset","name":"Lens gauge","identifier":"https://doi.org/10.5555/data"}"#,
    )?;
    let written = report(path, "write", 0)?;
    assert_eq!(written["written_files"], json!(["citation.csl.json"]));
    let rendered: Value = serde_json::from_slice(&fs::read(path.join("citation.csl.json"))?)?;
    assert_eq!(rendered[0]["version"], "1.2.3");
    assert_eq!(rendered[0]["title"], "Lens gauge");
    assert_eq!(rendered[0]["type"], "software");
    assert!(rendered[0].get("DOI").is_none());
    assert_eq!(fs::read_to_string(path.join("a/CITATION.cff"))?, early);
    assert_eq!(fs::read_to_string(path.join("z/CITATION.cff"))?, late);
    Ok(())
}

#[test]
fn never_writes_an_export_from_a_numeric_cff_title() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    fs::write(
        path.join("citesync.toml"),
        "source = \"CITATION.cff\"\nexports = [\"citation.bib\"]\n",
    )?;
    fs::write(
        path.join("CITATION.cff"),
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: 123\n",
    )?;
    fs::write(path.join("citation.bib"), "leave this alone\n")?;
    let written = report(path, "write", 1)?;
    assert_eq!(written["written_files"], json!([]));
    assert_eq!(written["findings"][0]["rule"], "export-stale");
    assert!(
        written["findings"][0]["message"]
            .as_str()
            .is_some_and(|message| message.starts_with("can't be made: no file gives a title"))
    );
    assert_eq!(
        fs::read_to_string(path.join("citation.bib"))?,
        "leave this alone\n"
    );
    Ok(())
}

#[test]
fn never_refreshes_an_export_from_a_partial_record_set() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    fs::write(
        path.join("citesync.toml"),
        "source = \"codemeta.json\"\nfiles = [\"a/codemeta.json\"]\nexports = [\"citation.bib\"]\n",
    )?;
    fs::write(path.join("codemeta.json"), SOURCE)?;
    fs::create_dir(path.join("a"))?;
    fs::write(path.join("a/codemeta.json"), "{bad json")?;
    fs::write(path.join("citation.bib"), "leave this alone\n")?;
    let written = report(path, "write", 1)?;
    assert_eq!(written["written_files"], json!([]));
    assert_eq!(written["findings"][0]["rule"], "unreadable");
    assert_eq!(written["findings"][1]["rule"], "not-checked");
    assert_eq!(
        fs::read_to_string(path.join("citation.bib"))?,
        "leave this alone\n"
    );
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

#[test]
fn refreshes_exports_from_a_zenodo_peer() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    fs::write(
        path.join("citesync.toml"),
        "source = \"codemeta.json\"\nexports = [\"citation.bib\", \"citation.csl.json\", \"citation.jsonld\"]\n",
    )?;
    fs::write(
        path.join("codemeta.json"),
        r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Lens gauge"}"#,
    )?;
    let zenodo = include_str!("fixtures/citation-export/zenodo.json");
    fs::write(path.join(".zenodo.json"), zenodo)?;
    let checked = report(path, "check", 1)?;
    assert_eq!(checked["findings"][0]["rule"], "export-stale");
    assert_eq!(checked["findings"][1]["rule"], "export-stale");
    let write = report(path, "write", 0)?;
    assert_eq!(checked["findings"][2]["rule"], "export-stale");
    assert_eq!(write["fixed"], 3);
    assert!(
        fs::read_to_string(path.join("citation.bib"))?
            .contains("swhid = {swh:1:rev:0123456789abcdef0123456789abcdef01234567}")
    );
    let csl: Value = serde_json::from_slice(&fs::read(path.join("citation.csl.json"))?)?;
    assert_eq!(csl[0]["version"], "2.0.0");
    assert_eq!(csl[0]["DOI"], "10.5555/software");
    assert_eq!(
        csl[0]["author"][0],
        json!({"family": "Carberry", "given": "Josiah"})
    );
    assert_eq!(
        csl[0]["author"][1],
        json!({"family": "Ames Jr.", "given": "Alix"})
    );
    let jsonld: Value = serde_json::from_slice(&fs::read(path.join("citation.jsonld"))?)?;
    assert_eq!(jsonld["codeRepository"], "https://example.org/lens-gauge");
    assert_eq!(jsonld["contributor"][0]["name"], "Example University");
    assert_eq!(
        jsonld["author"][0]["@id"],
        "https://orcid.org/0000-0002-1825-0097"
    );
    assert_eq!(fs::read_to_string(path.join(".zenodo.json"))?, zenodo);
    assert_eq!(report(path, "write", 0)?["written_files"], json!([]));
    Ok(())
}
