use std::fs;
use std::process::Command;

fn run(root: &std::path::Path, command: &str, extra: &[&str]) -> (i32, serde_json::Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args([command, "--json", "--root"])
        .arg(root)
        .args(extra)
        .output()
        .unwrap();
    let code = output.status.code().unwrap();
    let value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{e}: {:?}", String::from_utf8_lossy(&output.stderr)));
    (code, value)
}

const CFF: &[u8] = include_bytes!("../../core/tests/fixtures/CITATION.cff");
const CARGO: &[u8] = include_bytes!("../../core/tests/fixtures/Cargo.toml");
const CONFIG: &[u8] = include_bytes!("../../core/tests/fixtures/citesync.toml");
const OLD: &[u8] = include_bytes!("../../core/tests/fixtures/codemeta.json");

fn fixture(root: &std::path::Path) {
    fs::write(root.join("CITATION.cff"), CFF).unwrap();
    fs::write(root.join("Cargo.toml"), CARGO).unwrap();
    fs::write(root.join("citesync.toml"), CONFIG).unwrap();
}

#[test]
fn cli_preserves_authored_bytes_and_is_idempotent() {
    for existing in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fixture(root);
        let target = root.join("codemeta.json");
        if existing {
            fs::write(&target, OLD).unwrap();
        }
        let (code, report) = run(root, "write", &["--dry-run"]);
        assert_eq!(code, 1);
        assert_eq!(
            report["edits"][0]["kind"],
            if existing { "replace" } else { "create" }
        );
        assert_eq!(report["authored"][0]["term"], "version");
        if existing {
            assert_eq!(fs::read(&target).unwrap(), OLD);
        } else {
            assert!(!target.exists());
        }
        let (code, applied) = run(root, "write", &[]);
        assert_eq!(code, 1);
        assert_eq!(
            applied["apply"]["applied"],
            serde_json::json!(["codemeta.json"])
        );
        let bytes: Vec<u8> = serde_json::from_value(report["edits"][0]["bytes"].clone()).unwrap();
        assert_eq!(fs::read(target).unwrap(), bytes);
        assert_eq!(fs::read(root.join("CITATION.cff")).unwrap(), CFF);
        assert_eq!(fs::read(root.join("Cargo.toml")).unwrap(), CARGO);
        assert_eq!(fs::read(root.join("citesync.toml")).unwrap(), CONFIG);
        let (code, second) = run(root, "write", &["--dry-run"]);
        assert_eq!(code, 1);
        assert_eq!(second["edits"], serde_json::json!([]));
        assert_eq!(second["authored"], report["authored"]);
    }
}

#[test]
fn cli_rejects_an_identity_alias_even_under_a_different_extension() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fixture(root);
    fs::hard_link(root.join("CITATION.cff"), root.join("codemeta.json")).unwrap();
    let (code, result) = run(root, "write", &[]);
    assert_eq!(code, 3);
    assert!(result["error"].as_str().unwrap().contains("aliases"));
    assert_eq!(fs::read(root.join("codemeta.json")).unwrap(), CFF);
}
