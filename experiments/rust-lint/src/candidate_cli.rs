//! Run only the snapshot that the in-memory repository planner accepted.

use crate::{sync_cli, text_report, use_color};
use serde_json::{Value, json};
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
    let plan = |operation| citesync_rust::named_repo::try_repository_plan(operation, &request);
    let Some(report) = plan(operation) else {
        return Ok(DECLINED);
    };
    let failed = count(&report["summary"], "errors") != 0;
    let fixable = if operation == "check" && failed {
        // A failed check also reports what a dry-run write can fix. If the
        // planner cannot answer both, let Python report the entire check.
        let Some(preview) = plan("write") else {
            return Ok(DECLINED);
        };
        Some(fixable_count(&report, &preview))
    } else {
        None
    };
    if std::env::var("CITESYNC_PREVIEW_TRACE").as_deref() == Ok("1") {
        let _ = writeln!(io::stderr(), "citesync preview: rust");
    }
    let replacement = report["files"][TARGET].as_str();
    if let Some(replacement) = replacement
        && let Err(error) = save(&root, &source, &target, replacement)
    {
        let _ = writeln!(io::stderr(), "citesync: cannot save {TARGET}: {error}");
        return Ok(3);
    }
    match render(stdout, operation, &report, fixable, replacement.is_some()) {
        Ok(()) => Ok(u8::from(failed)),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(141),
        Err(error) => Err(error),
    }
}

fn count(report: &Value, key: &str) -> u64 {
    report[key].as_u64().unwrap_or_default()
}

fn fixable_count(check: &Value, preview: &Value) -> usize {
    let findings = check["findings"].as_array().into_iter().flatten();
    preview["fixed_findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|fixed| {
            findings.clone().any(|finding| {
                ["file", "term", "rule"]
                    .iter()
                    .all(|key| fixed[key] == finding[key])
            })
        })
        .count()
}

fn render(
    stdout: &mut impl Write,
    operation: &str,
    report: &Value,
    fixable: Option<usize>,
    wrote: bool,
) -> io::Result<()> {
    if operation == "write" {
        if wrote {
            writeln!(stdout, "wrote {TARGET}")?;
        }
        // The named writer accepts only a reproved pair with no visible findings.
        writeln!(
            stdout,
            "{} fixed, 0 left in 2 files",
            count(report, "fixed")
        )?;
    } else {
        text_report(stdout, report, false, use_color("auto"))?;
        if let Some(fixable) = fixable {
            writeln!(stdout, "{fixable} fixable with `citesync write`")?;
        }
    }
    stdout.flush()?;
    Ok(())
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
