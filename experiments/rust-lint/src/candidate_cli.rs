//! Run only the snapshot that the in-memory repository planner accepted.

use crate::sync_cli;
use serde_json::json;
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

const SOURCE: &str = "CITATION.cff";
const TARGET: &str = "codemeta.json";
const DECLINED: u8 = 78;

pub(super) fn run(args: &[OsString], stdout: &mut impl Write) -> io::Result<u8> {
    let [operation] = args else {
        return Ok(DECLINED);
    };
    let Some(operation @ ("check" | "write")) = operation.to_str() else {
        return Ok(DECLINED);
    };
    let root = std::env::current_dir()?;
    let Some([source, target]) = snapshot(&root) else {
        return Ok(DECLINED);
    };
    let request = json!({"files": {SOURCE: source, TARGET: target}});
    let Some(mut report) = citesync_rust::named_repo::try_repository_plan(operation, &request)
    else {
        return Ok(DECLINED);
    };
    if std::env::var("CITESYNC_PREVIEW_TRACE").as_deref() == Ok("1") {
        let _ = writeln!(io::stderr(), "citesync preview: rust");
    }
    if operation == "write" {
        if let Some(replacement) = report["files"][TARGET].as_str()
            && let Err(error) = save(&root, &source, &target, replacement)
        {
            let _ = writeln!(io::stderr(), "citesync: cannot save {TARGET}: {error}");
            return Ok(3);
        }
        let object = report
            .as_object_mut()
            .ok_or_else(|| io::Error::other("expected a write report"))?;
        for key in ["files", "diff", "fixed_findings", "skipped", "unreadable"] {
            object.shift_remove(key);
        }
    }
    serde_json::to_writer_pretty(&mut *stdout, &report)?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok(u8::from(report["summary"]["errors"].as_u64() != Some(0)))
}

fn snapshot(root: &Path) -> Option<[String; 2]> {
    // A worktree, ancestor repository or tagged release needs Python's repository rules.
    if !fs::symlink_metadata(root.join(".git")).ok()?.is_dir() {
        return None;
    }
    let tags = Command::new("git")
        .current_dir(root)
        .args(["tag", "--list"])
        .output()
        .ok()?;
    if !tags.status.success() || !tags.stdout.is_empty() {
        return None;
    }
    for entry in fs::read_dir(root).ok()? {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        match entry.file_name().to_str()? {
            ".git" if kind.is_dir() => {}
            "README.md" | SOURCE | TARGET if kind.is_file() => {}
            _ => return None,
        }
    }
    Some([read(&root.join(SOURCE))?, read(&root.join(TARGET))?])
}

fn read(path: &Path) -> Option<String> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    sync_cli::read(path).ok()
}

fn save(root: &Path, source: &str, target: &str, replacement: &str) -> io::Result<()> {
    if read(&root.join(SOURCE)).as_deref() != Some(source)
        || read(&root.join(TARGET)).as_deref() != Some(target)
    {
        return Err(io::Error::other(
            "citation files changed while planning the edit",
        ));
    }
    sync_cli::replace_candidate_target(root, TARGET, target, replacement)
}

#[cfg(test)]
mod tests {
    use super::{SOURCE, TARGET, save};
    use std::{fs, io};

    #[test]
    fn refuses_edits_from_a_stale_snapshot() -> io::Result<()> {
        for changed in [SOURCE, TARGET] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            fs::write(root.join(SOURCE), "citation source")?;
            fs::write(root.join(TARGET), "citation target")?;
            fs::write(root.join(changed), "new bytes")?;
            let before = fs::read(root.join(TARGET))?;
            assert!(save(root, "citation source", "citation target", "replacement").is_err());
            assert_eq!(fs::read(root.join(TARGET))?, before);
        }
        Ok(())
    }
}
