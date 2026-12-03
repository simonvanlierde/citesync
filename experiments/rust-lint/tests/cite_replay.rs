use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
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
    assert_eq!(run(doi, "bibtex")?.status.code(), Some(0));
    assert_eq!(run(doi, "ris")?.status.code(), Some(0));
    assert_eq!(run(doi, "cff")?.status.code(), Some(3));
    assert_eq!(run("2510.01234v2", "csl-json")?.status.code(), Some(3));

    fs::write(&response_path, b"tampered")?;
    let result = run(doi, "csl-json")?;
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8(result.stderr)?.contains("checksum differs"));
    Ok(())
}

#[test]
fn replays_portable_crossref_and_rejects_broken_captures() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("portable capture.json");
    let capture = json!({
        "manifest": {
            "schema_version": 1,
            "mapping_sha256": format!("{:x}", Sha256::digest(include_bytes!("../../../src/citesync/mapping-local.json"))),
            "responses": [{
                "provider": "crossref",
                "url": "https://api.crossref.org/works/10.12345%2FExample",
                "status": 200,
                "retrieved_at": "2026-01-01T00:00:00Z",
                "file": "response-1.bin",
                "sha256": format!("{:x}", Sha256::digest(BODY.as_bytes())),
            }],
        },
        "files": { "response-1.bin": STANDARD.encode(BODY) },
    });
    let run = |source: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .args([
                "cite",
                "10.12345/Example",
                "--format",
                "csl-json",
                "--replay",
            ])
            .arg(source)
            .output()
    };
    for (data, bom) in [
        (capture.clone(), false),
        (json!({"capture": capture, "format": "csl-json"}), true),
    ] {
        let bytes = serde_json::to_vec(&data)?;
        fs::write(
            &path,
            if bom {
                [b"\xef\xbb\xbf", bytes.as_slice()].concat()
            } else {
                bytes
            },
        )?;
        let result = run(&path)?;
        assert_eq!(result.status.code(), Some(0), "{:?}", result.stderr);
        assert_eq!(result.stdout, EXPECTED.as_bytes());
        assert!(result.stderr.is_empty());
    }

    let reject =
        |source: &std::path::Path, message: &str| -> Result<(), Box<dyn std::error::Error>> {
            let result = run(source)?;
            assert_eq!(result.status.code(), Some(3));
            assert!(result.stdout.is_empty());
            assert!(String::from_utf8(result.stderr)?.contains(message));
            Ok(())
        };
    let altered = |body: Value| {
        let mut data = capture.clone();
        data["files"]["response-1.bin"] = body;
        data
    };
    let mut at_limit = BODY.as_bytes().to_vec();
    at_limit.resize(4_000_000, b' ');
    let mut valid = altered(json!(STANDARD.encode(&at_limit)));
    valid["manifest"]["responses"][0]["sha256"] = json!(format!("{:x}", Sha256::digest(&at_limit)));
    fs::write(&path, serde_json::to_vec(&valid)?)?;
    let result = run(&path)?;
    assert_eq!(result.status.code(), Some(0), "{:?}", result.stderr);
    assert_eq!(result.stdout, EXPECTED.as_bytes());

    let mut missing = capture.clone();
    missing["files"] = json!({});
    let mut unmapped = capture.clone();
    unmapped["manifest"]["mapping_sha256"] = json!("0".repeat(64));
    let mut wrong_url = capture.clone();
    wrong_url["manifest"]["responses"][0]["url"] = json!("https://example.org");
    let mut null_wrapper = capture.clone();
    null_wrapper["capture"] = Value::Null;
    let array_wrapper = json!({"capture": [&capture["manifest"], &capture["files"]]});
    let mut array_manifest = capture.clone();
    let manifest = &capture["manifest"];
    array_manifest["manifest"] = json!([
        &manifest["schema_version"],
        &manifest["mapping_sha256"],
        &manifest["responses"],
    ]);
    let mut array_response = capture.clone();
    let record = &manifest["responses"][0];
    array_response["manifest"]["responses"][0] = json!([
        &record["provider"],
        &record["url"],
        &record["status"],
        &record["retrieved_at"],
        &record["sha256"],
        &record["file"],
    ]);
    for (data, error) in [
        (altered(json!("!!!!")), "cannot read citation capture"),
        (
            altered(json!(7)),
            "response-1.bin: expected a base64 citation response up to 4 MB",
        ),
        (
            altered(json!(STANDARD.encode("tampered"))),
            "checksum differs for response-1.bin",
        ),
        (
            altered(json!("A".repeat(5_333_340))),
            "expected a base64 citation response up to 4 MB",
        ),
        (
            altered(json!("A".repeat(5_333_336))),
            "citation response exceeds 4 MB",
        ),
        (missing, "cannot read citation capture"),
        (null_wrapper, "cannot read citation capture"),
        (json!([capture]), "cannot read citation capture"),
        (array_wrapper, "cannot read citation capture"),
        (array_manifest, "cannot read citation capture"),
        (array_response, "cannot read citation capture"),
        (
            unmapped,
            "citation capture uses a different schema or mapping",
        ),
        (
            wrong_url,
            "citation capture has an invalid response at position 1",
        ),
    ] {
        fs::write(&path, serde_json::to_vec(&data)?)?;
        reject(&path, error)?;
    }
    for bytes in [
        b"\xff\xfe{".as_slice(),
        b"\xfe\xff\xd8\0",
        b"\0\0\xfe\xff\0\x11\0\0",
    ] {
        fs::write(&path, bytes)?;
        reject(&path, "cannot read citation capture")?;
    }
    fs::File::create(&path)?.set_len(54_000_001)?;
    reject(&path, "citation capture exceeds 54 MB")?;
    #[cfg(unix)]
    {
        fs::write(&path, serde_json::to_vec(&capture)?)?;
        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&path, &link)?;
        reject(&link, "expected a regular file in the citation capture")?;
    }
    Ok(())
}

#[test]
fn replays_datacite_only_after_a_crossref_miss() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let crossref = dir.path().join("response-1.bin");
    fs::write(&crossref, b"")?;
    let body = include_bytes!("fixtures/citation-export/datacite-response.json");
    fs::write(dir.path().join("response-2.bin"), body)?;
    let timestamp = "2026-01-01T00:00:00+00:00";
    let response = |provider, url, status, file, content: &[u8]| {
        json!({
            "provider": provider,
            "url": url,
            "status": status,
            "retrieved_at": timestamp,
            "file": file,
            "sha256": format!("{:x}", Sha256::digest(content)),
        })
    };
    let crossref_record = response(
        "crossref",
        "https://api.crossref.org/works/10.12345%2FData",
        404,
        "response-1.bin",
        b"",
    );
    let datacite_record = response(
        "datacite",
        "https://api.datacite.org/dois/10.12345%2FData",
        200,
        "response-2.bin",
        body,
    );
    let manifest = |responses| {
        json!({
            "schema_version": 1,
            "mapping_sha256": format!("{:x}", Sha256::digest(include_bytes!("../../../src/citesync/mapping-local.json"))),
            "responses": responses,
        })
    };
    let manifest_path = dir.path().join("responses.json");
    fs::write(
        &manifest_path,
        serde_json::to_vec(&manifest(vec![
            crossref_record.clone(),
            datacite_record.clone(),
        ]))?,
    )?;
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_citesync-rust"))
            .args(["cite", "10.12345/Data", "--format", "csl-json", "--replay"])
            .arg(dir.path())
            .output()
    };
    let result = run()?;
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stderr.is_empty());
    let citation: serde_json::Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(
        citation,
        json!([{
            "id": "metodos-de-lente",
            "type": "dataset",
            "title": "Métodos de lente — versão 2",
            "author": [
                {"family": "Example", "given": "Ada"},
                {"literal": "Lens Methods Group"},
                {"family": "Example", "given": "Jess"}
            ],
            "DOI": "10.12345/Data",
            "URL": "https://example.org/lens",
            "version": "1.2.0",
            "publisher": "Lens Methods Group",
            "issued": {"date-parts": [[2024, 2, 29]]}
        }])
    );

    let mut outage = crossref_record.clone();
    outage["status"] = 503.into();
    let mut mismatch = datacite_record.clone();
    mismatch["url"] = "https://api.datacite.org/dois/10.12345%2FOther".into();
    for (timestamp, reason) in [
        ("2026-02-31T12:02:24Z", "cannot read citation capture"),
        ("2026-01-01T00:00:60Z", "cannot read citation capture"),
        ("2026-01-01T00:00:00+01:00", "invalid response at position"),
    ] {
        for index in 0..2 {
            let mut rows = vec![crossref_record.clone(), datacite_record.clone()];
            rows[index]["retrieved_at"] = timestamp.into();
            fs::write(&manifest_path, serde_json::to_vec(&manifest(rows))?)?;
            let refused = run()?;
            assert_eq!(refused.status.code(), Some(3), "{timestamp} at {index}");
            assert!(refused.stdout.is_empty());
            assert!(String::from_utf8(refused.stderr)?.contains(reason));
        }
    }
    for manifest_value in [
        manifest(vec![datacite_record.clone()]),
        manifest(vec![crossref_record.clone(), mismatch]),
        manifest(vec![outage, datacite_record.clone()]),
    ] {
        fs::write(&manifest_path, serde_json::to_vec(&manifest_value)?)?;
        let refused = run()?;
        assert_eq!(refused.status.code(), Some(3));
        assert!(refused.stdout.is_empty());
    }
    fs::write(
        &manifest_path,
        serde_json::to_vec(&manifest(vec![crossref_record, datacite_record]))?,
    )?;
    fs::write(crossref, b"tampered Crossref miss")?;
    let tampered = run()?;
    assert_eq!(tampered.status.code(), Some(3));
    assert!(tampered.stdout.is_empty());
    assert!(String::from_utf8(tampered.stderr)?.contains("checksum differs for response-1.bin"));
    Ok(())
}
