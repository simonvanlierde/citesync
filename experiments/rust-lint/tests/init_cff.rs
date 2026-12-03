use citesync_rust::init_cff::init_cff;
use serde_json::{Value, json};

#[test]
fn explicit_codemeta_init_matches_python_output() -> Result<(), Box<dyn std::error::Error>> {
    let source = include_str!("../../../tests/fixtures/synthetic-agree/codemeta.json");
    // Python: copy only codemeta.json into a temp directory, then run citesync init there.
    let expected = concat!(
        "cff-version: 1.2.0\n",
        "message: If you use this software, please cite it as below.\n",
        "type: software\n",
        "title: synthagree\n",
        "abstract: A made-up package whose metadata files all agree.\n",
        "version: 1.2.3\n",
        "date-released: 2026-01-15\n",
        "authors:\n",
        "  - given-names: Ada\n",
        "    family-names: Lovelace\n",
        "    orcid: https://orcid.org/0000-0002-1825-0097\n",
        "  - given-names: Alan\n",
        "    family-names: Turing\n",
        "doi: 10.5281/zenodo.1234567\n",
        "repository-code: https://github.com/example/synthagree\n",
        "license: Apache-2.0\n",
        "keywords:\n",
        "  - alpha\n",
        "  - beta\n",
        "  - gamma\n",
        "  - delta\n",
    );
    let generated = init_cff(source)?;
    assert_eq!(generated.text, expected);
    assert!(generated.skipped.is_empty());
    Ok(())
}

#[test]
fn quoting_and_optional_diagnostics_preserve_data() -> Result<(), Box<dyn std::error::Error>> {
    let source = json!({
        "@context": ["https://example.org/other", null, "https://w3id.org/codemeta/4.0"],
        "name": "a: record # not a comment",
        "softwareVersion": "1.0",
        "author": [{"@type": "Person", "givenName": "Zöe", "familyName": "Carberry", "id": "0000-0002-1825-0097"}],
        "license": ["MIT", "Apache-2.0"],
        "datePublished": "2026-02-29"
    });
    let outcome = init_cff(&source.to_string())?;
    let parsed: yaml_edit::YamlFile = outcome.text.parse()?;
    let doc = parsed.document().ok_or("missing CFF document")?;
    assert_eq!(
        doc.get_string("title").as_deref(),
        Some("a: record # not a comment")
    );
    assert_eq!(doc.get_string("version").as_deref(), Some("1.0"));
    assert!(
        outcome
            .text
            .contains("orcid: https://orcid.org/0000-0002-1825-0097")
    );
    assert_eq!(doc.get_string("license"), None);
    assert!(outcome.skipped.contains_key("license"));
    assert!(outcome.skipped.contains_key("datePublished"));
    Ok(())
}

#[test]
fn refuses_missing_metadata_and_does_not_guess_at_name_splits() {
    let mut source = json!({"@context": "https://w3id.org/codemeta/3.0", "name": "Ex", "author": [{"name": "Ada Lovelace"}]});
    assert!(init_cff(&source.to_string()).is_err());
    source["author"] = json!([{"familyName": "Lovelace"}]);
    source["@context"] = Value::String("https://w3id.org/codemeta/7.0".into());
    assert!(init_cff(&source.to_string()).is_err());
    source["@context"] = Value::String("https://w3id.org/codemeta/3.0".into());
    source["name"] = Value::Null;
    assert!(init_cff(&source.to_string()).is_err());
}

#[test]
fn native_init_and_export_agree_and_never_overwrite_a_citation()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("codemeta.json"),
        r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Lensgrind","version":"1.0.0","author":[{"givenName":"Ada","familyName":"Lovelace"}]}"#,
    )?;
    let cli = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .args(args)
            .current_dir(root.path())
            .output()
    };
    let export = cli(&["export", "--format", "cff"])?;
    assert_eq!(export.status.code(), Some(0), "{:?}", export.stderr);
    let preview = cli(&["init", "--diff"])?;
    assert_eq!(preview.status.code(), Some(0), "{:?}", preview.stderr);
    let destination = root.path().join("CITATION.cff");
    assert!(!destination.exists());
    let init = cli(&["init"])?;
    assert_eq!(init.status.code(), Some(0), "{:?}", init.stderr);
    assert_eq!(std::fs::read(&destination)?, export.stdout);
    assert_eq!(cli(&["init"])?.status.code(), Some(3));
    assert_eq!(std::fs::read(destination)?, export.stdout);
    Ok(())
}
