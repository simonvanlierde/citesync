//! The release shell scripts: the notes gate keeps pending changes out of a tagged
//! distribution, and the review stamp hashes the tree the review saw, whatever the git config.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../.github/scripts")
        .join(name)
}

fn release_notes(changelog: &str) -> Output {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("CHANGELOG.md");
    std::fs::write(&path, changelog).unwrap();
    Command::new("bash")
        .arg(script("release-notes.sh"))
        .args(["v0.7.0".as_ref(), path.as_os_str()])
        .output()
        .expect("bash runs the release script")
}

#[test]
fn release_notes_refuse_pending_changes() {
    for pending in ["", "### Added\n\n- Import Maven metadata.\n"] {
        let result = release_notes(&format!(
            "# Changelog\n\n## [Unreleased]\n\n{pending}\n## [0.7.0] - 2026-11-26\n\n### Added\n\n- Import Composer metadata.\n"
        ));
        let (stdout, stderr) = (
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
        if pending.is_empty() {
            assert!(result.status.success(), "{stderr}");
            assert!(stdout.contains("Import Composer"));
        } else {
            assert_eq!(result.status.code(), Some(1));
            assert!(stderr.contains("Unreleased"));
            assert!(stdout.is_empty());
        }
    }
}

#[test]
fn release_notes_require_a_dated_release_heading() {
    let result = release_notes("## [Unreleased]\n\n## [0.7.0]\n\n- Import Maven metadata.\n");
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("dated"));
    assert!(result.stdout.is_empty());
}

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("HOME", repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?}");
}

fn stamp(repo: &Path, config: &[(&str, &str)]) -> String {
    let mut command = Command::new("bash");
    command
        .arg(script("review-stamp.sh"))
        .current_dir(repo)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_COUNT", config.len().to_string());
    for (index, (key, value)) in config.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    let output = command.output().expect("bash runs the stamp script");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_stamp_covers_every_file_but_itself() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Josiah Carberry"]);
    git(&repo, &["config", "user.email", "josiah@example.org"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("café data.txt"), "a\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "first"]);
    let first = stamp(&repo, &[]);
    assert_eq!(stamp(&repo, &[("core.quotePath", "false")]), first);

    std::fs::create_dir(repo.join(".github")).unwrap();
    std::fs::write(repo.join(".github/release-review"), &first).unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "stamp"]);
    assert_eq!(stamp(&repo, &[]), first);

    std::fs::write(repo.join("café data.txt"), "b\n").unwrap();
    git(&repo, &["commit", "-qam", "change"]);
    assert_ne!(stamp(&repo, &[]), first);
}
