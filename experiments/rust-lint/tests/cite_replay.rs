use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const BODY: &str = r#"{"message":{"DOI":"10.12345/Example","title":["Paper about lens calibration"],"type":"journal-article","author":[{"given":"Ada","family":"Valence","ORCID":"https://orcid.org/0000-0002-1825-0097"}],"published":{"date-parts":[[2025,4]]}}}"#;
const EXPECTED: &str = r#"[
  {
    "id": "paper-about-lens-calibration",
    "type": "article-journal",
    "title": "Paper about lens calibration",
    "author": [
      {
        "family": "Valence",
        "given": "Ada"
      }
    ],
    "DOI": "10.12345/Example",
    "issued": {
      "date-parts": [
        [
          2025,
          4
        ]
      ]
    }
  }
]
"#;

struct CaptureDir(PathBuf);

impl Drop for CaptureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn replays_crossref_fixture_and_refuses_tampering() -> Result<(), Box<dyn std::error::Error>> {
    let path =
        std::env::temp_dir().join(format!("citesync-crossref-replay-{}", std::process::id()));
    fs::create_dir(&path)?;
    let dir = CaptureDir(path);
    let response_path = dir.0.join("response-1.bin");
    fs::write(&response_path, BODY)?;
    fs::write(
        dir.0.join("responses.json"),
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "mapping_sha256": format!("{:x}", Sha256::digest(include_bytes!("../../../src/citesync/mapping-local.json"))),
            "responses": [{
                "provider": "crossref",
                "url": "https://api.crossref.org/works/10.12345%2FExample",
                "status": 200,
                "retrieved_at": "2026-01-01T00:00:00+00:00",
                "file": "response-1.bin",
                "sha256": format!("{:x}", Sha256::digest(BODY.as_bytes())),
            }],
        }))?,
    )?;
    let run = |identifier: &str, format: &str| {
        Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .args(["cite", identifier, "--format", format, "--replay"])
            .arg(&dir.0)
            .output()
    };
    let doi = "https://doi.org/10.12345%2FExample";
    let result = run(doi, "csl-json")?;
    assert_eq!(
        result.status.code(),
        Some(0),
        "{:?}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stderr.is_empty());
    assert_eq!(result.stdout, EXPECTED.as_bytes());
    assert_eq!(run(doi, "bibtex")?.status.code(), Some(2));
    assert_eq!(run("2510.01234v2", "csl-json")?.status.code(), Some(2));

    fs::write(&response_path, b"tampered")?;
    let result = run(doi, "csl-json")?;
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8(result.stderr)?.contains("checksum differs"));
    Ok(())
}
