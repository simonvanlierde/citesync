use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const DOI: &str = "10.12345/Example";
const URL: &str = "https://api.crossref.org/works/10.12345%2FExample";
const BODY: &str = r#"{"message":{"DOI":"10.12345/Example","title":["Lens Calibration"],"type":"journal-article"}}"#;

fn run(path: &Path, args: &[&str]) -> Output {
    run_for(DOI, path, args)
}

fn run_for(id: &str, path: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args(["cite", id, "--replay"])
        .arg(path)
        .args(args)
        .output()
        .unwrap()
}

fn parse(output: &Output, code: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{} {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn bundle() -> Value {
    serde_json::from_str(include_str!("fixtures/citation-capture.json")).unwrap()
}

#[test]
fn replays_api_browser_and_cli_captures() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = bundle();
    let path = dir.path().join("capture.json");
    // The browser downloads the bare bundle and the API can include it in a report.
    fs::write(&path, bundle.to_string()).unwrap();
    let args = ["--json", "--format", "csl-json"];
    let result = parse(&run(&path, &args), 0);
    assert_eq!(result["schema_version"], 1);
    assert_eq!(result["tool"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(result["input"], json!({"provider":"doi","value": DOI}));
    assert_eq!(result["work"]["source"], URL);
    assert_eq!(
        result["provenance"]["responses"],
        bundle["manifest"]["responses"]
    );
    assert_eq!(
        result["provenance"]["mapping_sha256"],
        bundle["manifest"]["mapping_sha256"]
    );
    let pin = include_str!("../../../src/citesync/MAPPING_SOURCE");
    for key in ["tag", "commit"] {
        let value = pin
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key} ")))
            .unwrap();
        assert_eq!(result["provenance"]["mapping"][key], value, "{key}");
    }
    fs::write(&path, json!({"capture": bundle}).to_string()).unwrap();
    assert_eq!(parse(&run(&path, &args), 0), result);

    // --save-responses writes the manifest and original response bytes as separate files.
    fs::write(
        dir.path().join("responses.json"),
        bundle["manifest"].to_string(),
    )
    .unwrap();
    fs::write(dir.path().join("response-1.bin"), BODY).unwrap();
    assert_eq!(parse(&run(dir.path(), &args), 0), result);
    let text = run(&path, &["--format", "csl-json"]);
    assert_eq!(text.status.code(), Some(0));
    assert_eq!(
        text.stdout,
        result["citation"]["text"].as_str().unwrap().as_bytes()
    );
}

#[test]
fn rejects_malformed_captures_without_trying_online() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    for (pointer, replacement, message) in [
        (
            "/manifest/mapping_sha256",
            json!("wrong"),
            "different schema or mapping",
        ),
        (
            "/manifest/schema_version",
            json!(2),
            "different schema or mapping",
        ),
        (
            "/manifest/responses/0/sha256",
            json!("wrong"),
            "checksum differs",
        ),
        (
            "/manifest/responses/0/provider",
            json!("datacite"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/url",
            json!("https://example.org/works/10.12345%2FExample"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/url",
            json!("https://api.crossref.org/works/10.12345%2FExample#fragment"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/url",
            json!("https://api.crossref.org/works/10.12345 Example"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/retrieved_at",
            json!("0000-01-02T03:04:05+00:00"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/retrieved_at",
            json!("2026-02-31T03:04:05+00:00"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/retrieved_at",
            json!("2026-02-01T03:04:05+01:00"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/file",
            json!("../response-1.bin"),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses/0/status",
            json!(301),
            "invalid response at position 1",
        ),
        (
            "/manifest/responses",
            json!([]),
            "lacks a response for crossref",
        ),
        (
            "/files/response-1.bin",
            json!("!!!!"),
            "cannot read citation capture",
        ),
        (
            "/files/response-1.bin",
            json!(42),
            "expected a base64 citation response",
        ),
        ("/files", json!({}), "cannot read citation capture"),
    ] {
        let mut capture = bundle();
        *capture.pointer_mut(pointer).unwrap() = replacement;
        fs::write(&path, capture.to_string()).unwrap();
        let reply = run(&path, &["--json"]);
        let error = parse(&reply, 3);
        assert!(reply.stderr.is_empty());
        assert_eq!(error["schema_version"], 1);
        assert!(
            error["errors"][0]["message"]
                .as_str()
                .unwrap()
                .contains(message),
            "{pointer}: {error}"
        );
    }
    fs::write(&path, b"not-json").unwrap();
    assert_eq!(
        parse(&run(&path, &["--json"]), 3)["errors"][0]["message"],
        "cannot read citation capture"
    );
}

#[test]
fn citation_usage_errors_have_one_json_envelope() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    for extra in [
        &["--json", "--preferred"][..],
        &["--json", "--capture"],
        &["--json", "--format", "apa"],
        &["--json", "--openalex", "invalid"],
    ] {
        let output = run(&path, extra);
        let error = parse(&output, 2);
        assert_eq!(error["schema_version"], 1);
        assert_eq!(error["tool"]["name"], "citesync");
        assert_eq!(error["errors"].as_array().unwrap().len(), 1);
        assert!(output.stderr.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn refuses_nonregular_capture_responses() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("responses.json"),
        bundle()["manifest"].to_string(),
    )
    .unwrap();
    let original = dir.path().join("original");
    fs::write(&original, BODY).unwrap();
    let link = dir.path().join("response-1.bin");
    std::os::unix::fs::symlink(original, link).unwrap();
    let failed = parse(&run(dir.path(), &["--json"]), 3);
    assert_eq!(
        failed["errors"][0]["message"],
        "expected a regular file in the citation capture"
    );
}

fn capture_with(entries: &[(&str, &str, u16, &str)]) -> Value {
    let mut capture = bundle();
    capture["manifest"]["responses"] = json!([]);
    capture["files"] = json!({});
    for (index, (provider, url, status, body)) in entries.iter().enumerate() {
        let file = format!("response-{}.bin", index + 1);
        capture["manifest"]["responses"].as_array_mut().unwrap().push(json!({
            "provider": provider, "url": url, "status": status, "file": file,
            "retrieved_at": "2026-01-02T03:04:05.321Z", "sha256": Sha256::digest(body.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>(),
        }));
        capture["files"][file] = json!(STANDARD.encode(body));
    }
    capture
}

#[test]
fn replays_datacite_only_after_a_recorded_crossref_miss() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let source = "https://api.datacite.org/dois/10.12345%2FExample";
    let datacite = r#"{"data":{"attributes":{"doi":"10.12345/Example","titles":[{"title":"Lens dataset"}],"types":{"resourceTypeGeneral":"Dataset"},"creators":[{"name":"Sample, Robin","givenName":"Robin","familyName":"Sample"}],"publicationYear":2026}}}"#;
    let capture = capture_with(&[
        ("crossref", URL, 404, ""),
        ("datacite", source, 200, datacite),
    ]);
    fs::write(&path, capture.to_string()).unwrap();
    let result = parse(&run(&path, &["--json"]), 0);
    assert_eq!(result["work"]["kind"], "dataset");
    assert_eq!(result["work"]["source"], source);
    assert_eq!(result["work"]["record"]["author"][0]["family"], "Sample");
    assert_eq!(
        result["provenance"]["responses"],
        capture["manifest"]["responses"]
    );

    fs::write(
        &path,
        capture_with(&[("datacite", source, 200, datacite)]).to_string(),
    )
    .unwrap();
    let failed = parse(&run(&path, &["--json"]), 3);
    assert_eq!(
        failed["errors"][0]["message"],
        "citation capture lacks a response for crossref"
    );
    // The Worker gives the same message for a DOI neither provider knows.
    fs::write(
        &path,
        capture_with(&[("crossref", URL, 404, ""), ("datacite", source, 404, "")]).to_string(),
    )
    .unwrap();
    let failed = parse(&run(&path, &["--json"]), 3);
    assert_eq!(
        failed["errors"][0]["message"],
        "DOI '10.12345/Example': no record at Crossref or DataCite"
    );
}

#[test]
fn replays_openalex_identifier_and_scoped_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let openalex = "https://api.openalex.org/works/W1234";
    let references = "https://api.openalex.org/works/W1234/references";
    let work = r#"{"id":"https://openalex.org/W1234","doi":"https://doi.org/10.12345/Example","authorships":[{"raw_author_name":"Robin Sample","contributor_roles":[{"id":"role-1","display_name":"Software"}]}]}"#;
    let crossref = r#"{"message":{"DOI":"10.12345/Example","title":["Lens Calibration"],"type":"journal-article","author":[{"given":"Ada","family":"Example"}]}}"#;
    let capture = capture_with(&[
        ("openalex", openalex, 200, work),
        ("crossref", URL, 200, crossref),
        (
            "openalex",
            references,
            200,
            r#"{"references":[{"raw_reference_string":"Example publication","raw_doi":null,"work_id":null}]}"#,
        ),
    ]);
    fs::write(&path, capture.to_string()).unwrap();
    let result = parse(
        &run_for("W1234", &path, &["--json", "--openalex", "W1234"]),
        0,
    );
    let global_json = Command::new(env!("CARGO_BIN_EXE_citesync"))
        .args(["--json", "cite", "W1234", "--openalex", "W1234", "--replay"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(parse(&global_json, 0), result);
    let no_json = run_for("W1234", &path, &["--openalex", "W1234"]);
    assert_eq!(no_json.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&no_json.stderr),
        "error: --openalex requires --json to include its evidence\n"
    );
    assert_eq!(
        result["input"],
        json!({"provider":"openalex","value":"W1234"})
    );
    assert_eq!(result["work"]["record"]["author"][0]["name"], "Ada Example");
    assert_eq!(
        result["openalex"]["authorships"][0]["raw_author_name"],
        "Robin Sample"
    );
    assert_eq!(
        result["openalex"]["references"][0]["raw_reference_string"],
        "Example publication"
    );
    assert_eq!(
        result["provenance"]["responses"],
        capture["manifest"]["responses"]
    );
}

#[test]
fn replays_github_at_the_captured_revision_and_keeps_preferred_separate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let sha = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
    let commits = format!(r#"[{{"sha":"{sha}"}}]"#);
    let source = format!("https://raw.githubusercontent.com/example/lens/{sha}/CITATION.cff");
    let cff = r#"cff-version: 1.2.0
message: Cite this software.
title: Lens toolkit
authors:
  - given-names: Ada
    family-names: Example
preferred-citation:
  type: article
  title: Lens Calibration
  authors:
    - given-names: Robin
      family-names: Sample
"#;
    let capture = capture_with(&[
        (
            "github",
            "https://api.github.com/repos/example/lens/commits?per_page=1",
            200,
            &commits,
        ),
        ("github", &source, 200, cff),
    ]);
    fs::write(&path, capture.to_string()).unwrap();
    let result = parse(
        &run_for(
            "https://github.com/example/lens",
            &path,
            &["--json", "--preferred"],
        ),
        0,
    );
    assert_eq!(result["selected"], "preferred");
    assert_eq!(result["work"]["revision"], sha);
    assert_eq!(result["work"]["source"], source);
    assert_eq!(result["work"]["record"]["name"], "Lens toolkit");
    assert_eq!(
        result["work"]["preferred"]["record"]["name"],
        "Lens Calibration"
    );
    assert!(
        result["citation"]["text"]
            .as_str()
            .unwrap()
            .contains("Lens Calibration")
    );
}

#[test]
fn replays_arxiv_with_optional_captured_name_enrichment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let id = "HEP-TH/9901001v1";
    let canonical = "hep-th/9901001v1";
    let source = "https://export.arxiv.org/api/query?id_list=HEP-TH%2F9901001v1";
    let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom">
      <entry>
        <id>https://arxiv.org/abs/hep-th/9901001v1</id>
        <title>Lens Calibration</title>
        <published>2026-01-02T03:04:05Z</published>
        <author><name>Robin van Sample</name></author>
        <link rel="alternate" href="https://arxiv.org/abs/hep-th/9901001v1"/>
      </entry>
    </feed>"#;
    let datacite = r#"{"data":{"attributes":{"doi":"10.48550/arXiv.hep-th/9901001","creators":[{"name":"van Sample, Robin","givenName":"Robin","familyName":"van Sample"}]}}}"#;
    let enriched = capture_with(&[
        ("arxiv", source, 200, atom),
        (
            "datacite",
            "https://api.datacite.org/dois/10.48550%2FarXiv.hep-th%2F9901001",
            200,
            datacite,
        ),
    ]);
    fs::write(&path, enriched.to_string()).unwrap();
    let result = parse(&run_for(id, &path, &["--json"]), 0);
    assert_eq!(result["work"]["revision"], canonical);
    assert_eq!(
        result["work"]["record"]["author"][0]["name"],
        "Robin van Sample"
    );
    assert_eq!(
        result["work"]["record"]["author"][0]["family"],
        "van Sample"
    );
    assert_eq!(
        result["provenance"]["responses"],
        enriched["manifest"]["responses"]
    );
    let atom_only = capture_with(&[("arxiv", source, 200, atom)]);
    fs::write(&path, atom_only.to_string()).unwrap();
    let result = parse(&run_for(id, &path, &["--json"]), 0);
    assert_eq!(
        result["work"]["record"]["author"][0]["name"],
        "Robin van Sample"
    );
    assert!(result["work"]["record"]["author"][0]["family"].is_null());
    assert_eq!(
        result["provenance"]["responses"],
        atom_only["manifest"]["responses"]
    );
}

#[test]
fn rejects_sequence_shaped_objects_and_a_null_capture_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let mut capture = bundle();
    capture["capture"] = Value::Null;
    fs::write(&path, capture.to_string()).unwrap();
    assert_eq!(
        parse(&run(&path, &["--json"]), 3)["errors"][0]["message"],
        "cannot read citation capture"
    );

    let mut capture = bundle();
    let row = capture["manifest"]["responses"][0].clone();
    capture["manifest"]["responses"][0] = json!([
        row["provider"],
        row["url"],
        row["status"],
        row["retrieved_at"],
        row["sha256"],
        row["file"]
    ]);
    fs::write(&path, capture.to_string()).unwrap();
    assert_eq!(
        parse(&run(&path, &["--json"]), 3)["errors"][0]["message"],
        "cannot read citation capture"
    );
}

#[test]
fn replay_accepts_ten_verified_rows_and_refuses_eleven() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let other_urls: Vec<_> = (0..10)
        .map(|index| format!("https://api.crossref.org/works/10.12345/Example-{index}"))
        .collect();
    let mut entries = vec![("crossref", URL, 200, BODY)];
    entries.extend(
        other_urls[..9]
            .iter()
            .map(|url| ("crossref", url.as_str(), 404, "")),
    );
    fs::write(&path, capture_with(&entries).to_string()).unwrap();
    assert_eq!(
        parse(&run(&path, &["--json"]), 0)["provenance"]["responses"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    entries.push(("crossref", other_urls[9].as_str(), 404, ""));
    fs::write(&path, capture_with(&entries).to_string()).unwrap();
    assert_eq!(
        parse(&run(&path, &["--json"]), 3)["error"],
        "citation capture has an invalid response list"
    );
}

fn padded_body(size: usize) -> String {
    let mut body = BODY.to_owned();
    body.push_str(&" ".repeat(size - BODY.len()));
    body
}

#[test]
fn responses_are_accepted_up_to_the_limit_and_refused_one_byte_over() {
    const LIMIT: usize = 4_000_000;
    for (size, accepted) in [(LIMIT, true), (LIMIT + 1, false)] {
        let body = padded_body(size);
        let capture = capture_with(&[("crossref", URL, 200, &body)]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture.json");
        fs::write(&path, capture.to_string()).unwrap();
        fs::write(
            dir.path().join("responses.json"),
            capture["manifest"].to_string(),
        )
        .unwrap();
        fs::write(dir.path().join("response-1.bin"), &body).unwrap();
        for replay in [path.as_path(), dir.path()] {
            let output = run(replay, &["--json"]);
            if accepted {
                parse(&output, 0);
            } else {
                let message = parse(&output, 3)["errors"][0]["message"].clone();
                assert!(
                    message
                        .as_str()
                        .unwrap()
                        .ends_with("citation response exceeds 4 MB"),
                    "{replay:?}: {message}"
                );
            }
        }
    }
}

#[test]
fn a_capture_holds_at_most_ten_responses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let urls: Vec<String> = (1..=10)
        .map(|index| format!("https://api.github.com/repos/example/lens{index}/commits?per_page=1"))
        .collect();
    for count in [10, 11] {
        let mut entries = vec![("crossref", URL, 200, BODY)];
        entries.extend(
            urls.iter()
                .take(count - 1)
                .map(|url| ("github", url.as_str(), 404, "")),
        );
        fs::write(&path, capture_with(&entries).to_string()).unwrap();
        let output = run(&path, &["--json"]);
        if count == 10 {
            parse(&output, 0);
        } else {
            assert_eq!(
                parse(&output, 3)["errors"][0]["message"],
                "citation capture has an invalid response list"
            );
        }
    }
}

#[test]
fn usage_errors_are_reported_before_any_lookup() {
    let dir = tempfile::tempdir().unwrap();
    for (args, message) in [
        (
            &["cite", DOI, "--capture"][..],
            "error: --capture requires --json\n",
        ),
        (
            &["cite", DOI, "--replay", "missing.json"],
            "error: not a capture file or directory: \"missing.json\"\n",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_citesync"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), message);
    }
}

#[test]
fn replays_an_openalex_work_that_resolves_to_arxiv() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let work = r#"{"id":"https://openalex.org/W1234","primary_location":{"landing_page_url":"https://arxiv.org/abs/hep-th/9901001v1"}}"#;
    let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom">
      <entry>
        <id>https://arxiv.org/abs/hep-th/9901001v1</id>
        <title>Lens Calibration</title>
        <published>2026-01-02T03:04:05Z</published>
        <author><name>Robin Sample</name></author>
      </entry>
    </feed>"#;
    let capture = capture_with(&[
        (
            "openalex",
            "https://api.openalex.org/works/W1234",
            200,
            work,
        ),
        (
            "arxiv",
            "https://export.arxiv.org/api/query?id_list=hep-th%2F9901001v1",
            200,
            atom,
        ),
    ]);
    fs::write(&path, capture.to_string()).unwrap();
    let result = parse(&run_for("W1234", &path, &["--json"]), 0);
    assert_eq!(result["work"]["revision"], "hep-th/9901001v1");
    assert_eq!(result["work"]["record"]["name"], "Lens Calibration");
}

#[test]
fn github_replay_requires_a_full_lowercase_commit_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.json");
    let commits = "https://api.github.com/repos/example/lens/commits?per_page=1";
    let cff = "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: Lens toolkit\nauthors:\n  - name: Ada Example\n";
    for sha in [
        "deadbeef",
        "DEADBEEFDEADBEEFDEADBEEFDEADBEEFDEADBEEF",
        "../../../../other/repository/0123456789",
    ] {
        let history = format!(r#"[{{"sha":"{sha}"}}]"#);
        let source = format!("https://raw.githubusercontent.com/example/lens/{sha}/CITATION.cff");
        let capture = capture_with(&[
            ("github", commits, 200, &history),
            ("github", &source, 200, cff),
        ]);
        fs::write(&path, capture.to_string()).unwrap();
        let failed = parse(
            &run_for("https://github.com/example/lens", &path, &["--json"]),
            3,
        );
        assert_eq!(
            failed["errors"][0]["message"],
            "https://github.com/example/lens: GitHub did not return a commit for the default branch",
            "{sha}"
        );
    }
}
