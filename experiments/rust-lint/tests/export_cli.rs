use std::fs;
use std::process::Command;

#[test]
fn export_datacite_dispatches_to_the_pinned_xml_renderer() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("codemeta.json"),
        include_bytes!("fixtures/citation-export/datacite.codemeta.json"),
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
