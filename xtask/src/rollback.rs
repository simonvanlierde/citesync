//! Select a previously deployed Pages artifact and unpack only static files.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use serde_json::Value;

use crate::{Result, need};

const WORKFLOW: &str = ".github/workflows/pages.yml";
const LEGACY_RUN: u64 = 47_236_438_260;
const LEGACY_COMMIT: &str = "7749c3345b818845d56987db0d54bfa1a141c451";
const LEGACY_ARTIFACT: u64 = 15_788_839_564;
const LEGACY_DIGEST: &str =
    "sha256:8d17dc5134842ee73d9057e815ff414f39f67c4ecdd891555b1060ffe492e5ca";

#[derive(clap::Subcommand)]
pub enum Action {
    /// Print the artifact ID of a successful Pages deployment from main. Reads GITHUB_REPOSITORY
    /// and GITHUB_REPOSITORY_ID, and calls `gh api`.
    Select {
        /// Numeric ID of the Pages run to republish.
        run_id: String,
    },
    /// Check every entry of the artifact's tar, then write its files into a new directory.
    Unpack {
        archive: PathBuf,
        directory: PathBuf,
    },
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::Select { run_id } => {
            println!("{}", find_artifact(&run_id)?);
            Ok(())
        }
        Action::Unpack { archive, directory } => unpack(&archive, &directory),
    }
}

fn full_match(pattern: &str, text: &str) -> bool {
    Regex::new(&format!("^(?:{pattern})$")).is_ok_and(|regex| regex.is_match(text))
}

/// Return one immutable artifact ID, or refuse to use the run.
pub fn select(run: &Value, jobs: &[Value], artifacts: &[Value], repository_id: u64) -> Result<u64> {
    let legacy = run["id"] == LEGACY_RUN;
    need(
        run["path"] == WORKFLOW
            && run["event"] == "workflow_dispatch"
            && run["conclusion"] == "success"
            && run["head_repository"]["id"] == repository_id
            && full_match("[a-f0-9]{40}", run["head_sha"].as_str().unwrap_or_default()),
        "use a successful Pages dispatch from this repository",
    )?;
    if legacy {
        need(
            run["head_sha"] == LEGACY_COMMIT,
            "the legacy backup must come from its recorded commit",
        )?;
    } else {
        need(
            run["head_branch"] == "main"
                && jobs
                    .iter()
                    .any(|job| job["name"] == "deploy" && job["conclusion"] == "success"),
            "use a Pages run that deployed successfully from main",
        )?;
    }

    let matches: Vec<_> = artifacts
        .iter()
        .filter(|item| item["name"] == "github-pages")
        .collect();
    let [artifact] = matches[..] else {
        return Err("expected exactly one github-pages artifact".into());
    };
    let source = &artifact["workflow_run"];
    let artifact_id = artifact["id"].as_u64().filter(|id| *id >= 1);
    let digest = artifact["digest"].as_str().unwrap_or_default();
    let Some(artifact_id) = artifact_id.filter(|_| {
        artifact["expired"] == false
            && full_match("sha256:[a-f0-9]{64}", digest)
            && source["id"] == run["id"]
            && source["head_repository_id"] == repository_id
            && source["head_sha"] == run["head_sha"]
    }) else {
        return Err("the artifact is expired or does not match the recorded run".into());
    };
    need(
        !legacy || (artifact_id == LEGACY_ARTIFACT && digest == LEGACY_DIGEST),
        "the legacy backup does not match its recorded artifact and digest",
    )?;
    Ok(artifact_id)
}

/// A tar member path as POSIX parts, without `.` components; None if it is absolute or climbs.
fn member_parts(name: &str) -> Option<Vec<String>> {
    if name.starts_with('/') {
        return None;
    }
    let parts: Vec<String> = name
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_owned)
        .collect();
    (!parts.iter().any(|part| part == "..")).then_some(parts)
}

/// Validate every tar member before writing any file.
pub fn unpack(archive: &Path, directory: &Path) -> Result<()> {
    let invalid = "the Pages artifact contains an invalid entry";
    let file =
        std::fs::File::open(archive).map_err(|error| format!("{}: {error}", archive.display()))?;
    let mut site = tar::Archive::new(file);
    // None for a directory, the bytes for a regular file.
    let mut entries: BTreeMap<Vec<String>, Option<Vec<u8>>> = BTreeMap::new();
    for entry in site.entries()? {
        let mut entry = entry?;
        let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(|_| invalid)?;
        let parts = member_parts(&name).ok_or(invalid)?;
        need(!entries.contains_key(&parts), invalid)?;
        let content = match entry.header().entry_type() {
            tar::EntryType::Regular => {
                let mut data = Vec::new();
                entry.read_to_end(&mut data)?;
                Some(data)
            }
            tar::EntryType::Directory => None,
            _ => return Err(invalid.into()),
        };
        entries.insert(parts, content);
    }
    need(
        matches!(entries.get(&vec!["index.html".to_owned()]), Some(Some(_))),
        "the Pages artifact has no site entry point",
    )?;
    std::fs::create_dir(directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    for (parts, content) in entries {
        let path = parts
            .iter()
            .fold(directory.to_path_buf(), |path, part| path.join(part));
        match content {
            None => std::fs::create_dir_all(&path)?,
            Some(data) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                crate::write(&path, data)?;
            }
        }
    }
    Ok(())
}

/// Read workflow metadata with the job's read-only token.
fn github(path: &str) -> Result<Value> {
    let repository =
        std::env::var("GITHUB_REPOSITORY").map_err(|_| "GITHUB_REPOSITORY is not set")?;
    let output = Command::new("gh")
        .args(["api", &format!("repos/{repository}/{path}")])
        .output()
        .map_err(|error| format!("gh is required to read workflow metadata: {error}"))?;
    need(
        output.status.success(),
        format!(
            "gh api {path} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    )?;
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// Read the run and its latest attempt, then return the approved artifact ID.
fn find_artifact(run_id: &str) -> Result<u64> {
    need(
        full_match("[1-9][0-9]{0,19}", run_id),
        "give the numeric ID of a previous Pages run",
    )?;
    let endpoint = format!("actions/runs/{run_id}");
    let run = github(&endpoint)?;
    need(
        run["id"].as_u64().map(|id| id.to_string()).as_deref() == Some(run_id),
        "the workflow run does not match the supplied ID",
    )?;
    let jobs = if run["id"] == LEGACY_RUN {
        Vec::new()
    } else {
        let attempt = run["run_attempt"]
            .as_u64()
            .ok_or("the workflow run has no attempt number")?;
        let jobs = github(&format!("{endpoint}/attempts/{attempt}/jobs"))?;
        jobs["jobs"]
            .as_array()
            .cloned()
            .ok_or("the jobs listing has no jobs")?
    };
    let artifacts = github(&format!("{endpoint}/artifacts?name=github-pages"))?;
    let artifacts = artifacts["artifacts"]
        .as_array()
        .ok_or("the artifact listing has no artifacts")?;
    let repository_id = std::env::var("GITHUB_REPOSITORY_ID")
        .ok()
        .and_then(|id| id.parse().ok())
        .ok_or("GITHUB_REPOSITORY_ID is not a number")?;
    select(&run, &jobs, artifacts, repository_id)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A successful Pages run with one matching artifact.
    fn metadata(run_id: u64, commit: &str, artifact_id: u64, digest: &str) -> (Value, Value) {
        let run = json!({
            "id": run_id,
            "head_sha": commit,
            "path": WORKFLOW,
            "event": "workflow_dispatch",
            "conclusion": "success",
            "head_repository": {"id": 42},
            "head_branch": "main",
        });
        let artifact = json!({
            "id": artifact_id,
            "name": "github-pages",
            "expired": false,
            "digest": digest,
            "workflow_run": {"id": run_id, "head_sha": commit, "head_repository_id": 42},
        });
        (run, artifact)
    }

    fn with(value: &Value, key: &str, replacement: Value) -> Value {
        let mut value = value.clone();
        value[key] = replacement;
        value
    }

    #[test]
    fn only_pages_deployments_from_main() {
        let jobs = [json!({"name": "deploy", "conclusion": "success"})];
        let (run, artifact) = metadata(
            1234,
            &"1".repeat(40),
            5678,
            &format!("sha256:{}", "2".repeat(64)),
        );
        assert_eq!(
            select(&run, &jobs, std::slice::from_ref(&artifact), 42).ok(),
            Some(5678)
        );
        for (key, value) in [
            ("head_branch", json!("preview")),
            ("path", json!(".github/workflows/test.yml")),
            ("event", json!("pull_request")),
            ("conclusion", json!("failure")),
            ("head_repository", json!({"id": 99})),
            ("head_sha", json!("1".repeat(39))),
        ] {
            assert!(
                select(
                    &with(&run, key, value),
                    &jobs,
                    std::slice::from_ref(&artifact),
                    42
                )
                .is_err(),
                "{key}"
            );
        }
        let skipped = [json!({"name": "deploy", "conclusion": "skipped"})];
        assert!(select(&run, &skipped, std::slice::from_ref(&artifact), 42).is_err());
        assert!(select(&run, &jobs, &[with(&artifact, "expired", json!(true))], 42).is_err());
        assert!(select(&run, &jobs, &[artifact.clone(), artifact.clone()], 42).is_err());
        assert!(select(&run, &jobs, &[with(&artifact, "id", json!(0))], 42).is_err());
    }

    #[test]
    fn legacy_requires_recorded_artifact_and_digest() {
        let (run, artifact) = metadata(LEGACY_RUN, LEGACY_COMMIT, LEGACY_ARTIFACT, LEGACY_DIGEST);
        let run = with(&run, "head_branch", json!("preview"));
        assert_eq!(
            select(&run, &[], std::slice::from_ref(&artifact), 42).ok(),
            Some(LEGACY_ARTIFACT)
        );
        assert!(select(&run, &[], &[with(&artifact, "id", json!(999))], 42).is_err());
    }

    fn site_with(kind: tar::EntryType, root: &Path) -> PathBuf {
        let archive = root.join("site.tar");
        let mut site = tar::Builder::new(std::fs::File::create(&archive).unwrap());
        let mut index = tar::Header::new_ustar();
        index.set_size(2);
        index.set_mode(0o644);
        index.set_entry_type(tar::EntryType::Regular);
        site.append_data(&mut index, "./index.html", &b"ok"[..])
            .unwrap();
        let mut entry = tar::Header::new_ustar();
        entry.set_entry_type(kind);
        entry.set_size(0);
        entry.set_mode(0o644);
        if kind != tar::EntryType::Regular {
            entry.set_link_name("index.html").unwrap();
        }
        site.append_data(&mut entry, "sample", std::io::empty())
            .unwrap();
        site.into_inner().unwrap();
        archive
    }

    #[test]
    fn only_regular_static_files_are_unpacked() {
        for kind in [
            tar::EntryType::Regular,
            tar::EntryType::Symlink,
            tar::EntryType::Link,
            tar::EntryType::Fifo,
        ] {
            let temp = tempfile::tempdir().unwrap();
            let archive = site_with(kind, temp.path());
            let destination = temp.path().join("site");
            if kind == tar::EntryType::Regular {
                unpack(&archive, &destination).unwrap();
                assert_eq!(
                    std::fs::read(destination.join("index.html")).unwrap(),
                    b"ok"
                );
            } else {
                assert!(unpack(&archive, &destination).is_err(), "{kind:?}");
                assert!(!destination.exists());
            }
        }
    }

    #[test]
    fn member_paths_stay_inside_the_site() {
        assert_eq!(
            member_parts("./a//b"),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(member_parts("./"), Some(vec![]));
        assert_eq!(member_parts("/etc/passwd"), None);
        assert_eq!(member_parts("a/../../b"), None);
    }
}
