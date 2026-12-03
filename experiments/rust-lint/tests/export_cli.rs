use std::fs;
use std::process::Command;

#[test]
fn export_datacite_dispatches_to_the_pinned_xml_renderer() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("citesync.toml"),
        "source = \"codemeta.json\"\n",
    )?;
    fs::write(
        root.path().join("codemeta.json"),
        include_str!("fixtures/citation-export/datacite.codemeta.json").replace(r"\u0000", ""),
    )?;
    let result = Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
        .current_dir(root.path())
        .args(["export", "--format", "datacite"])
        .output()?;
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        result.stdout,
        include_bytes!("fixtures/citation-export/software.datacite.xml")
    );
    Ok(())
}

#[test]
fn export_dataset_extension_requires_an_explicit_dataset_record() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("dataset.codemeta.json");
    fs::write(
        &source,
        include_bytes!("fixtures/citation-export/dataset.codemeta.json"),
    )?;
    let export = || {
        Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .current_dir(root.path())
            .args([
                "export",
                "--source",
                "dataset.codemeta.json",
                "--format",
                "csl-json",
            ])
            .output()
    };
    let result = export()?;
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        result.stdout,
        include_bytes!("fixtures/citation-export/dataset.csl.json")
    );

    fs::write(
        &source,
        r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Not a dataset"}"#,
    )?;
    let result = export()?;
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("expected the CodeMeta record to declare Dataset")
    );
    Ok(())
}
