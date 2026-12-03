mod init_cli;
mod lookup_cli;
mod sync_cli;

use citesync_rust::{MAX_BYTES, Report, json_report, lint, supported_filename, unreadable};
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "Usage: citesync-rust lint --format jsonl|json FILE...
       citesync-rust {check|write|init|export|cite|config|rules|explain|lookup} --help
Lint explicit CodeMeta JSON files offline.
Exit 0 for no errors, 1 for error findings, 2 for incorrect usage, 3 for output failure.";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code.into(),
        Err(error) => {
            if error.kind() != io::ErrorKind::BrokenPipe {
                let _ = writeln!(io::stderr(), "citesync-rust: cannot write report: {error}");
            }
            3.into()
        }
    }
}

fn run() -> io::Result<u8> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut stdout = io::stdout().lock();
    if args == ["--version"] || args == ["-V"] {
        writeln!(
            stdout,
            "citesync-rust {}",
            env!("CITESYNC_REFERENCE_VERSION")
        )?;
        return Ok(0);
    }
    if args == ["--help"] || args == ["lint", "--help"] {
        writeln!(stdout, "{HELP}")?;
        return Ok(0);
    }
    let [cmd, operands @ ..] = args.as_slice() else {
        return Ok(usage());
    };
    if let Some(command @ ("rules" | "explain")) = cmd.to_str() {
        return citesync_rust::rule_commands::run(command, operands, &mut stdout);
    }
    if cmd == "init" || cmd == "export" {
        return init_cli::run(operands, cmd == "export", &mut stdout);
    }
    if cmd == "cite" {
        return citesync_rust::cite_replay::run(operands, &mut stdout);
    }
    if cmd == "lookup" {
        return lookup_cli::run(operands, &mut stdout);
    }
    if cmd == "config" {
        return citesync_rust::config::run(operands, &mut stdout);
    }
    if cmd == "check" || cmd == "write" {
        return sync_cli::run(operands, cmd == "write", &mut stdout);
    }
    if cmd != "lint" {
        return Ok(usage());
    }
    let mut paths = Vec::new();
    let mut args = operands.iter();
    let mut format = None;
    while let Some(arg) = args.next() {
        if arg == "--" {
            paths.extend(args.map(Path::new));
            break;
        }
        let text = arg.to_str().unwrap_or("");
        if text == "--format" {
            format = args.next().and_then(|value| value.to_str());
        } else if let Some(value) = text.strip_prefix("--format=") {
            format = Some(value);
        } else if text.starts_with('-') {
            return Ok(usage());
        } else {
            paths.push(Path::new(arg));
        }
    }
    if !matches!(format, Some("jsonl" | "json")) || paths.is_empty() {
        return Ok(usage());
    }
    let mut reports = Vec::new();

    let mut failed = 0;
    let mut seen = HashSet::new();
    let names: Vec<_> = paths.iter().map(|path| shown(path)).collect();
    for (path, name) in paths.into_iter().zip(&names) {
        if !seen.insert(path) {
            continue;
        }
        let report = lint_file(path, name);
        failed |= report.exit_code();
        if format == Some("jsonl") {
            serde_json::to_writer(&mut stdout, &report)?;
            writeln!(stdout)?;
            stdout.flush()?;
        } else {
            reports.push(report);
        }
    }
    if format == Some("json") {
        serde_json::to_writer_pretty(&mut stdout, &json_report(reports))?;
        writeln!(stdout)?;
        stdout.flush()?;
    }
    Ok(failed)
}

fn usage() -> u8 {
    let _ = writeln!(io::stderr(), "{HELP}");
    2
}

fn lint_file<'a>(path: &Path, name: &'a str) -> Report<'a> {
    if !supported_filename(name) || path.is_dir() {
        return unreadable(name, "only CodeMeta JSON files are supported");
    }
    let mut options = OpenOptions::new();
    options.read(true);
    // Opening a FIFO must not block while we check the file type.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let read = || -> io::Result<_> {
        let file = options.open(path)?;
        if !file.metadata()?.is_file() {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    };
    match read() {
        Ok(Some(bytes)) => lint(name, &bytes),
        Ok(None) => unreadable(name, "not a regular file"),
        Err(error) => {
            let message = error.to_string();
            let reason = message.split(" (os error ").next().unwrap_or(&message);
            unreadable(name, format!("cannot read: {reason}"))
        }
    }
}

fn shown(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::fmt::Write as _;
        use std::os::unix::ffi::OsStrExt;
        let mut name = String::new();
        for chunk in path.as_os_str().as_bytes().utf8_chunks() {
            name.push_str(chunk.valid());
            for byte in chunk.invalid() {
                let _ = write!(name, "\\x{byte:02x}");
            }
        }
        name
    }
    #[cfg(not(unix))]
    path.to_string_lossy().replace('\\', "/")
}
