#![cfg(feature = "writer")]

use serde_json::Value;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const RECORD: &str = r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Fixture"}"#;

fn lint(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_citesync-rust"));
    command.arg("lint").current_dir(root);
    command
}

fn jsonl(output: &Output) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    Ok(std::str::from_utf8(&output.stdout)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

#[test]
fn named_files_list_keeps_order_and_continues_after_bad_operands()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let root = root.path();
    for name in [
        "explicit.json",
        "plain.json",
        "with spaces.json",
        "a\u{2028}b.json",
    ] {
        fs::write(root.join(name), RECORD)?;
    }
    fs::write(root.join("ro-crate-metadata.json"), "{}")?;
    let mut paths = Vec::new();
    writeln!(paths, "./explicit.json\r")?;
    writeln!(paths, "{}\r", root.join("explicit.json").display())?;
    write!(
        paths,
        "\r\nplain.json\r\nwith spaces.json\nmalformed\0.json\nmissing.json\nro-crate-metadata.json\na\u{2028}b.json"
    )?;
    fs::write(root.join("paths.txt"), paths)?;

    let result = lint(root)
        .args([
            "--files-from=paths.txt",
            "--format",
            "jsonl",
            "explicit.json",
        ])
        .output()?;
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stderr.is_empty());
    let rows = jsonl(&result)?;
    assert_eq!(
        rows.iter()
            .filter_map(|row| row["file"].as_str())
            .collect::<Vec<_>>(),
        [
            "explicit.json",
            "plain.json",
            "with spaces.json",
            "malformed\0.json",
            "missing.json",
            "ro-crate-metadata.json",
            "a\u{2028}b.json"
        ]
    );
    assert_eq!(
        rows[3]["findings"][0]["message"],
        "cannot read: open: embedded null character in path"
    );
    assert_eq!(rows[4]["findings"][0]["rule"], "unreadable");
    assert_eq!(
        rows[5]["findings"][0]["message"],
        "no root data entity (an @graph entry with @id ./), so citesync can't read it"
    );
    assert_eq!(rows[6]["findings"], serde_json::json!([]));
    Ok(())
}

#[test]
fn npm_lint_refuses_a_person_list_at_a_single_person_slot() -> Result<(), Box<dyn std::error::Error>>
{
    let root = tempfile::tempdir()?;
    let path = root.path().join("package.json");
    for (input, message) in [
        ("{}", None),
        (
            r#"{"author":[]}"#,
            Some("unexpected shape (author holds a list, but this file takes one author)"),
        ),
        (
            r#"{"contributors":[[]]}"#,
            Some(
                "unexpected shape (contributor holds a list, but this file takes one contributor)",
            ),
        ),
    ] {
        fs::write(&path, input)?;
        let output = lint(root.path())
            .args(["--format", "jsonl", "package.json"])
            .output()?;
        assert_eq!(output.status.code(), Some(i32::from(message.is_some())));
        let rows = jsonl(&output)?;
        assert_eq!(rows[0]["findings"][0]["message"].as_str(), message);
    }
    Ok(())
}

#[test]
fn missing_list_is_a_run_failure_before_any_positional_output()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("codemeta.json"), RECORD)?;
    let args = ["--files-from", "missing.txt", "codemeta.json"];
    let result = lint(root.path())
        .args(["--format", "jsonl"])
        .args(args)
        .output()?;
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("missing.txt: cannot read the list of paths")
    );

    let result = lint(root.path()).arg("--json").args(args).output()?;
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stderr.is_empty());
    let report: Value = serde_json::from_slice(&result.stdout)?;
    assert!(report.get("summary").is_none());
    assert!(
        report["errors"][0]["message"]
            .as_str()
            .is_some_and(|s| s.contains("missing.txt: cannot read the list of paths"))
    );
    Ok(())
}

#[test]
fn empty_list_lints_nothing_but_does_not_fail() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("codemeta.json"), RECORD)?;
    let result = lint(root.path())
        .args(["--files-from", "-", "--json"])
        .stdin(Stdio::null())
        .output()?;
    assert_eq!(result.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(report["summary"]["files"], 0);
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "citesync: warning: no supported metadata file found to lint\n"
    );
    Ok(())
}

#[test]
fn jsonl_flushes_stdin_entries_before_eof() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("first.json"), RECORD)?;
    let mut child = lint(root.path())
        .args(["--format", "jsonl", "--files-from", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut child_in = child.stdin.take().ok_or("missing child stdin")?;
    let child_out = child.stdout.take().ok_or("missing child stdout")?;
    let (send, receive) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(child_out).read_line(&mut line).map(|_| line);
        let _ = send.send(result);
    });
    let observed = (|| -> Result<String, Box<dyn std::error::Error>> {
        child_in.write_all(b"first.json\n")?;
        child_in.flush()?;
        Ok(receive.recv_timeout(Duration::from_secs(8))??)
    })();
    drop(child_in);
    if observed.is_err() {
        let _ = child.kill();
    }
    assert!(child.wait()?.success(), "{observed:?}");
    reader
        .join()
        .map_err(|_| io::Error::other("stdout reader panicked"))?;
    assert_eq!(
        serde_json::from_str::<Value>(&observed?)?,
        serde_json::json!({"file": "first.json", "findings": []}),
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn list_keeps_unix_filename_bytes() -> Result<(), Box<dyn std::error::Error>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join(OsStr::from_bytes(b"opaque\xff.json")),
        RECORD,
    )?;
    fs::write(root.path().join("paths.txt"), b"opaque\xff.json\r\n")?;
    let result = lint(root.path())
        .args(["--format", "jsonl", "--files-from", "paths.txt"])
        .output()?;
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        jsonl(&result)?,
        [serde_json::json!({"file": "opaque\\xff.json", "findings": []})]
    );
    Ok(())
}
