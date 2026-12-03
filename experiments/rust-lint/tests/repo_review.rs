use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const CODEMETA: &str =
    r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Lens gauge","version":"2.0.0"}"#;
const CFF: &str = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lens gauge\nauthors:\n  - given-names: Ada\n    family-names: Lovelace\n";

fn run(root: &Path, args: &[&str], status: i32) -> Result<Output, std::io::Error> {
    let output = Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .current_dir(root)
        .args(args)
        .output()?;
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

#[test]
fn malformed_cff_target_does_not_hide_unrelated_write_plan()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let broken = "cff-version: 1.2.0\ntitle: [";
    let zenodo = r#"{"title":"Lens gauge","version":"1.0.0"}"#;
    fs::write(root.join("CITATION.cff"), broken)?;
    fs::write(root.join("codemeta.json"), CODEMETA)?;
    fs::write(root.join(".zenodo.json"), zenodo)?;

    let diff = run(root, &["write", "--source", "codemeta.json", "--diff"], 1)?;
    assert!(std::str::from_utf8(&diff.stdout)?.contains("+++ b/.zenodo.json"));
    assert!(std::str::from_utf8(&diff.stderr)?.contains("error[unreadable]"));
    assert_eq!(fs::read_to_string(root.join(".zenodo.json"))?, zenodo);

    let report: Value = serde_json::from_slice(
        &run(root, &["write", "--source", "codemeta.json", "--json"], 1)?.stdout,
    )?;
    assert_eq!(report["written_files"], serde_json::json!([".zenodo.json"]));
    assert_eq!(report["findings"][0]["file"], "CITATION.cff");
    assert_eq!(report["findings"][0]["rule"], "unreadable");
    assert_eq!(
        fs::read_to_string(root.join(".zenodo.json"))?,
        zenodo.replace("1.0.0", "2.0.0")
    );
    assert_eq!(fs::read_to_string(root.join("CITATION.cff"))?, broken);
    Ok(())
}

#[test]
fn unreadable_source_allows_peer_checks_but_never_supplies_a_write()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let unsupported = CFF.replace("1.2.0", "0.1.0");
    let manifest =
        "[build-system]\nrequires = []\n[project]\nname = 'lens-gauge'\nversion = '3.0.0'\n";
    fs::write(root.join("CITATION.cff"), &unsupported)?;
    fs::write(root.join("codemeta.json"), CODEMETA)?;
    fs::write(root.join("pyproject.toml"), manifest)?;
    for op in ["check", "write"] {
        let report: Value = serde_json::from_slice(&run(root, &[op, "--json"], 1)?.stdout)?;
        assert_eq!(report["summary"]["files"], 3);
        assert_eq!(report["findings"][0]["rule"], "unreadable");
        assert_eq!(report["findings"][1]["file"], "pyproject.toml");
        assert_eq!(report["findings"][1]["rule"], "version-mismatch");
        assert_eq!(fs::read_to_string(root.join("pyproject.toml"))?, manifest);
        assert_eq!(fs::read_to_string(root.join("CITATION.cff"))?, unsupported);
        assert_eq!(fs::read_to_string(root.join("codemeta.json"))?, CODEMETA);
    }
    Ok(())
}

#[test]
fn npm_author_array_is_an_unreadable_target() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("CITATION.cff"), CFF)?;
    let npm = r#"{"name":"lens-gauge","author":["Jess Example"]}"#;
    fs::write(root.join("package.json"), npm)?;
    fs::write(root.join("citesync.toml"), "write-manifests = ['author']\n")?;
    for op in ["check", "write"] {
        let report: Value = serde_json::from_slice(&run(root, &[op, "--json"], 1)?.stdout)?;
        assert_eq!(report["findings"][0]["file"], "package.json");
        assert_eq!(report["findings"][0]["rule"], "unreadable");
        assert_eq!(fs::read_to_string(root.join("package.json"))?, npm);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn preview_and_write_name_the_resolved_target_and_quote_the_patch_path()
-> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write as _;
    use std::os::unix::fs::symlink;
    use std::process::Stdio;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let resolved = "target\tname.json";
    let before = "{\n  \"name\": \"lens-gauge\",\n  \"author\": \"Jess Example\"\n}\n";
    fs::write(root.join(resolved), before)?;
    symlink(resolved, root.join("package.json"))?;
    fs::write(root.join("CITATION.cff"), CFF)?;
    fs::write(root.join("citesync.toml"), "write-manifests = ['author']\n")?;

    let diff = run(root, &["write", "--diff"], 1)?;
    assert!(std::str::from_utf8(&diff.stdout)?.contains(r#"+++ "b/target\011name.json""#));
    let mut git = Command::new("git")
        .args(["apply", "--check", "-"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .spawn()?;
    git.stdin
        .take()
        .ok_or("missing git input")?
        .write_all(&diff.stdout)?;
    assert!(git.wait()?.success());
    assert_eq!(fs::read_to_string(root.join(resolved))?, before);

    let report: Value = serde_json::from_slice(&run(root, &["write", "--json"], 0)?.stdout)?;
    assert_eq!(report["written_files"], serde_json::json!([resolved]));
    assert_eq!(
        fs::read_link(root.join("package.json"))?,
        Path::new(resolved)
    );
    assert_eq!(
        fs::read_to_string(root.join(resolved))?,
        before.replace("Jess Example", "Ada Lovelace")
    );
    Ok(())
}
