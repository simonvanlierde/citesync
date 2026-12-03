use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;

const CFF: &str = "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Lens gauge\n";
const CODEMETA: &str =
    r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Lens gauge","version":"1.0.0"}"#;

fn run(root: &Path, command: &str, status: i32) -> Result<Value, Box<dyn std::error::Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .current_dir(root)
        .args([command, "--json"])
        .output()?;
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[test]
fn malformed_sources_are_reported_without_driving_writes() -> Result<(), Box<dyn std::error::Error>>
{
    for (name, broken) in [
        ("CITATION.cff", "cff-version: ["),
        ("codemeta.json", "{ broken"),
        (".zenodo.json", "[]"),
        ("package.json", "["),
        ("pyproject.toml", "[project"),
    ] {
        let repo = tempfile::tempdir()?;
        let root = repo.path();
        fs::write(root.join(name), broken)?;
        fs::write(root.join("citesync.toml"), format!("source = '{name}'\n"))?;

        let checked = run(root, "check", 1)?;
        assert_eq!(checked["findings"][0]["file"], name);
        assert_eq!(checked["findings"][0]["rule"], "unreadable");

        let peer = if name == "CITATION.cff" {
            "codemeta.json"
        } else {
            "CITATION.cff"
        };
        let original = if peer == "codemeta.json" {
            CODEMETA
        } else {
            CFF
        };
        fs::write(root.join(peer), original)?;
        let written = run(root, "write", 1)?;
        assert_eq!(written["findings"][0]["file"], name);
        assert_eq!(written["findings"][0]["rule"], "unreadable");
        assert_eq!(written["written_files"], json!([]));
        assert_eq!(written["fixed"], 0);
        assert_eq!(fs::read_to_string(root.join(peer))?, original);
    }
    Ok(())
}

#[test]
fn missing_source_checks_all_holders_in_python_order_but_never_writes_a_guess()
-> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("CITATION.cff"), format!("{CFF}version: ''\n"))?;
    fs::write(root.join("codemeta.json"), CODEMETA)?;
    fs::write(
        root.join(".zenodo.json"),
        r#"{"title":"Lens gauge","version":"2.0.0"}"#,
    )?;
    let cargo = "[package]\nname = 'lens-gauge'\nversion = '1.0.0' # do not change\n";
    fs::write(root.join("Cargo.toml"), cargo)?;
    fs::write(
        root.join("citesync.toml"),
        "files = [\".zenodo.json\", \"codemeta.json\"]\nwrite-manifests = [\"version\"]\n",
    )?;

    let checked = run(root, "check", 1)?;
    let found = checked["findings"].as_array().ok_or("missing findings")?;
    let versions: Vec<_> = found
        .iter()
        .filter(|item| item["rule"] == "version-mismatch")
        .collect();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0]["file"], ".zenodo.json");
    assert_eq!(versions[0]["message"], "'2.0.0', codemeta.json has '1.0.0'");
    assert_eq!(versions[1]["file"], "Cargo.toml");
    assert_eq!(versions[1]["message"], "'1.0.0', .zenodo.json has '2.0.0'");

    let written = run(root, "write", 1)?;
    assert_eq!(written["written_files"], json!([]));
    assert_eq!(written["fixed"], 0);
    assert_eq!(fs::read_to_string(root.join("Cargo.toml"))?, cargo);

    fs::write(
        root.join("CITATION.cff"),
        format!("{CFF}version: '1.0.0'\n"),
    )?;
    let written = run(root, "write", 0)?;
    assert_eq!(written["written_files"], json!([".zenodo.json"]));
    assert_eq!(written["fixed"], 1);
    Ok(())
}

#[test]
fn a_manifest_name_is_not_a_citation_title_reference() -> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("citesync.toml"), "source = \"Cargo.toml\"\n")?;
    fs::write(root.join("Cargo.toml"), "[package]\nname = 'lens-gauge'\n")?;
    fs::write(root.join("CITATION.cff"), CFF)?;
    fs::write(
        root.join("codemeta.json"),
        CODEMETA.replace("Lens gauge", "Scale gauge"),
    )?;
    let checked = run(root, "check", 1)?;
    assert_eq!(checked["findings"][0]["rule"], "name-mismatch");
    assert_eq!(
        checked["findings"][0]["message"],
        "'Scale gauge', CITATION.cff has 'Lens gauge'"
    );
    assert_eq!(run(root, "write", 1)?["written_files"], json!([]));
    Ok(())
}

#[test]
fn keyword_subset_of_a_manifest_does_not_make_two_citations_agree()
-> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("citesync.toml"), "source = \"Cargo.toml\"\n")?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = 'lens-gauge'\nkeywords = ['gauge']\n",
    )?;
    fs::write(
        root.join("CITATION.cff"),
        format!("{CFF}keywords: [gauge, lens]\n"),
    )?;
    fs::write(
        root.join("codemeta.json"),
        CODEMETA.replace(
            "\"1.0.0\"}",
            "\"1.0.0\",\"keywords\":[\"gauge\",\"mirror\"]}",
        ),
    )?;
    let checked = run(root, "check", 1)?;
    assert_eq!(checked["findings"][0]["rule"], "keywords-mismatch");
    assert_eq!(
        checked["findings"][0]["message"],
        "missing lens; extra mirror (compared with CITATION.cff)"
    );
    let written = run(root, "write", 1)?;
    assert_eq!(written["written_files"], json!([]));
    Ok(())
}

#[test]
fn compares_citation_author_lists_without_a_source_list() -> Result<(), Box<dyn std::error::Error>>
{
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("citesync.toml"), "source = \".zenodo.json\"\n")?;
    fs::write(
        root.join("CITATION.cff"),
        format!("{CFF}authors:\n  - given-names: Grace\n    family-names: Hopper\n"),
    )?;
    fs::write(
        root.join("codemeta.json"),
        CODEMETA.replace(
            "\"1.0.0\"}",
            "\"1.0.0\",\"author\":[{\"@type\":\"Person\",\"givenName\":\"Ada\",\"familyName\":\"Lovelace\"}]}",
        ),
    )?;
    fs::write(root.join(".zenodo.json"), r#"{"title":"Lens gauge"}"#)?;
    let checked = run(root, "check", 1)?;
    assert_eq!(checked["findings"][0]["rule"], "author-mismatch");
    assert_eq!(checked["findings"][0]["file"], "codemeta.json");
    assert_eq!(
        checked["findings"][0]["message"],
        "'Ada Lovelace', CITATION.cff has 'Grace Hopper'"
    );
    assert_eq!(run(root, "write", 1)?["written_files"], json!([]));
    Ok(())
}

#[test]
fn writes_unambiguous_fields_even_when_a_source_gap_remains()
-> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("CITATION.cff"), CFF)?;
    fs::write(root.join("codemeta.json"), CODEMETA)?;
    let target = root.join(".zenodo.json");
    fs::write(&target, r#"{"title":"Out of date","version":"2.0.0"}"#)?;
    let written = run(root, "write", 1)?;
    assert_eq!(written["written_files"], json!([".zenodo.json"]));
    assert_eq!(written["fixed"], 1);
    assert_eq!(written["findings"][0]["rule"], "version-mismatch");
    let data: Value = serde_json::from_slice(&fs::read(target)?)?;
    assert_eq!(data["title"], "Lens gauge");
    assert_eq!(data["version"], "2.0.0");
    Ok(())
}

#[test]
fn writing_a_dataset_licence_does_not_hide_a_version_gap() -> Result<(), Box<dyn std::error::Error>>
{
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("CITATION.cff"), CFF)?;
    fs::write(root.join("codemeta.json"), CODEMETA)?;
    fs::write(root.join("citesync.toml"), "dataset-license = 'CC0-1.0'\n")?;
    let path = root.join("dataset.codemeta.json");
    let original = r#"{"@context":"https://w3id.org/codemeta/4.0","@type":"https://schema.org/Dataset","name":"Lens gauge","version":"2.0.0","license":"https://spdx.org/licenses/MIT"}"#;
    fs::write(&path, original)?;

    let written = run(root, "write", 1)?;
    assert_eq!(written["written_files"], json!(["dataset.codemeta.json"]));
    assert_eq!(written["fixed"], 1);
    assert_eq!(written["findings"][0]["rule"], "version-mismatch");
    assert_eq!(written["findings"][0]["file"], "dataset.codemeta.json");
    assert_eq!(
        written["findings"][0]["message"],
        "'2.0.0', codemeta.json has '1.0.0' (edit it by hand)"
    );
    assert_eq!(
        fs::read_to_string(path)?,
        original.replace("/MIT", "/CC0-1.0")
    );
    Ok(())
}

#[test]
fn sorts_alternative_files_of_the_same_format_by_path() -> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("CITATION.cff"), CFF)?;
    fs::create_dir(root.join("a"))?;
    fs::create_dir(root.join("z"))?;
    fs::write(root.join("a/codemeta.json"), CODEMETA)?;
    fs::write(
        root.join("z/codemeta.json"),
        CODEMETA.replace("1.0.0", "2.0.0"),
    )?;
    fs::write(
        root.join("citesync.toml"),
        "files = [\"z/codemeta.json\", \"a/codemeta.json\"]\n",
    )?;
    let checked = run(root, "check", 1)?;
    assert_eq!(checked["findings"][0]["file"], "z/codemeta.json");
    assert_eq!(
        checked["findings"][0]["message"],
        "'2.0.0', a/codemeta.json has '1.0.0'"
    );
    Ok(())
}

#[test]
fn empty_cff_author_and_keyword_lists_do_not_block_other_comparisons()
-> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::create_dir(root.join("other"))?;
    fs::write(
        root.join("citesync.toml"),
        "files = [\"other/CITATION.cff\", \"codemeta.json\"]\n",
    )?;
    fs::write(
        root.join("CITATION.cff"),
        format!("{CFF}authors: []\nkeywords: null\n"),
    )?;
    fs::write(
        root.join("other/CITATION.cff"),
        format!(
            "{CFF}authors:\n  - given-names: Grace\n    family-names: Hopper\nkeywords: [lens]\n"
        ),
    )?;
    fs::write(
        root.join("codemeta.json"),
        CODEMETA.replace(
            "\"1.0.0\"}",
            "\"1.0.0\",\"author\":[{\"@type\":\"Person\",\"givenName\":\"Ada\",\"familyName\":\"Lovelace\"}],\"keywords\":[\"mirror\"]}",
        ),
    )?;
    let report = run(root, "check", 1)?;
    let rules: Vec<_> = report["findings"]
        .as_array()
        .ok_or("missing findings")?
        .iter()
        .filter_map(|finding| finding["rule"].as_str())
        .collect();
    assert_eq!(rules, ["author-mismatch", "keywords-mismatch"]);
    assert_eq!(run(root, "write", 1)?["written_files"], json!([]));
    Ok(())
}

#[test]
fn an_unported_author_shape_does_not_hide_a_supported_version_mismatch()
-> Result<(), Box<dyn std::error::Error>> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(
        root.join("CITATION.cff"),
        format!(
            "{CFF}version: '1.0.0'\nauthors:\n  - given-names: Grace\n    family-names: Hopper\n"
        ),
    )?;
    let target = root.join(".zenodo.json");
    fs::write(
        &target,
        r#"{"title":"Lens gauge","version":"2.0.0","creators":[{"name":"Hopper, Grace"}]}"#,
    )?;
    let checked = run(root, "check", 1)?;
    let rules: Vec<_> = checked["findings"]
        .as_array()
        .ok_or("missing findings")?
        .iter()
        .filter_map(|finding| finding["rule"].as_str())
        .collect();
    assert_eq!(rules, ["not-checked", "version-mismatch"]);
    let written = run(root, "write", 0)?;
    assert_eq!(written["written_files"], json!([".zenodo.json"]));
    let data: Value = serde_json::from_slice(&fs::read(target)?)?;
    assert_eq!(data["version"], "1.0.0");
    assert_eq!(data["creators"], json!([{"name":"Hopper, Grace"}]));
    Ok(())
}

#[test]
fn rechecks_peer_keywords_against_written_citation_values() -> Result<(), Box<dyn std::error::Error>>
{
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    fs::write(root.join("citesync.toml"), "source = \"Cargo.toml\"\n")?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = 'lens-gauge'\nkeywords = ['optics']\n",
    )?;
    fs::write(
        root.join("CITATION.cff"),
        format!("{CFF}keywords:\n  - lens # keep\n"),
    )?;
    fs::write(
        root.join("codemeta.json"),
        CODEMETA.replace(
            "\"1.0.0\"}",
            "\"1.0.0\",\"keywords\":[\"lens\",\"optics\"]}",
        ),
    )?;
    run(root, "check", 1)?;
    let written = run(root, "write", 0)?;
    assert_eq!(written["written_files"], json!(["CITATION.cff"]));
    assert!(
        fs::read_to_string(root.join("CITATION.cff"))?.contains("  - lens # keep\n  - optics\n")
    );
    run(root, "check", 0)?;
    Ok(())
}
