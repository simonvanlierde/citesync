mod init_cli;
mod lookup_cli;
mod sync_cli;

use citesync_rust::{MAX_BYTES, Report, json_report, lint, supported_filename, unreadable};
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "Usage: citesync-rust lint --format jsonl|json [--files-from FILE|-] [FILE...]
       citesync-rust {check|write|init|export|cite|config|rules|explain|lookup} --help
Lint explicit CodeMeta JSON files offline. --files-from reads one path per line; - reads stdin.
Exit 0 for no errors, 1 for error findings, 2 for incorrect usage, 3 for list or output failure.";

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
    let mut files_from = None;
    while let Some(arg) = args.next() {
        if arg == "--" {
            paths.extend(args.map(PathBuf::from));
            break;
        }
        let text = arg.to_str().unwrap_or("");
        if text == "--format" {
            format = args.next().and_then(|value| value.to_str());
        } else if let Some(value) = text.strip_prefix("--format=") {
            format = Some(value);
        } else if text == "--json" {
            format = Some("json");
        } else if text == "--files-from" {
            let Some(value) = args.next().filter(|value| {
                !value.is_empty() && (value == &"-" || !value.as_encoded_bytes().starts_with(b"-"))
            }) else {
                return Ok(usage());
            };
            files_from = Some(Path::new(value));
        } else if let Some(value) = text
            .strip_prefix("--files-from=")
            .filter(|value| !value.is_empty())
        {
            files_from = Some(Path::new(value));
        } else if text.starts_with('-') {
            return Ok(usage());
        } else {
            paths.push(PathBuf::from(arg));
        }
    }
    let Some(format @ ("jsonl" | "json")) = format else {
        return Ok(usage());
    };
    if paths.is_empty() && files_from.is_none() {
        return Ok(usage());
    }

    let listed = match files_from.map(PathList::open).transpose() {
        Ok(listed) => listed,
        Err(error) => return list_failure(&mut stdout, format, files_from, &error, true),
    };
    let cwd = std::env::current_dir()?;
    let mut failed = 0;
    let mut seen = HashSet::new();
    let paths = paths
        .into_iter()
        .map(Ok)
        .chain(listed.into_iter().flatten())
        .filter(|entry| match entry {
            Ok(path) => seen.insert(lint_key(&cwd, path)),
            Err(_) => true,
        });
    if format == "jsonl" {
        let mut files = 0;
        for path in paths {
            let path = match path {
                Ok(path) => path,
                Err(error) => return list_failure(&mut stdout, format, files_from, &error, false),
            };
            let name = shown(&path);
            let report = lint_file(&path, &name);
            failed |= report.exit_code();
            serde_json::to_writer(&mut stdout, &report)?;
            writeln!(stdout)?;
            stdout.flush()?;
            files += 1;
        }
        if files == 0 {
            no_lint_paths();
        }
    } else {
        let paths = match paths.collect::<io::Result<Vec<_>>>() {
            Ok(paths) => paths,
            Err(error) => return list_failure(&mut stdout, format, files_from, &error, false),
        };
        if paths.is_empty() {
            no_lint_paths();
        }
        let names: Vec<_> = paths.iter().map(|path| shown(path)).collect();
        let reports = paths
            .iter()
            .zip(&names)
            .map(|(path, name)| {
                let report = lint_file(path, name);
                failed |= report.exit_code();
                report
            })
            .collect();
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

struct PathList {
    reader: Box<dyn BufRead>,
    line: Vec<u8>,
}

impl PathList {
    fn open(source: &Path) -> io::Result<Self> {
        let reader: Box<dyn BufRead> = if source == Path::new("-") {
            Box::new(io::stdin().lock())
        } else {
            let file = open_nonblocking(source)?;
            let metadata = file.metadata()?;
            if metadata.is_dir() {
                #[cfg(unix)]
                return Err(io::Error::from_raw_os_error(libc::EISDIR));
                #[cfg(not(unix))]
                return Err(io::ErrorKind::IsADirectory.into());
            }
            if !metadata.is_file() {
                return Err(io::Error::other("not a regular file"));
            }
            Box::new(BufReader::new(file))
        };
        Ok(Self {
            reader,
            line: Vec::new(),
        })
    }
}

impl Iterator for PathList {
    type Item = io::Result<PathBuf>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            self.line.clear();
            match self.reader.read_until(b'\n', &mut self.line) {
                Ok(0) => return None,
                Ok(_) => {}
                Err(error) => return Some(Err(error)),
            }
            if self.line.last() == Some(&b'\n') {
                self.line.pop();
            }
            if self.line.iter().all(|byte| *byte == b'\r') {
                continue;
            }
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let line = std::mem::take(&mut self.line);
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStringExt;
                return Some(Ok(std::ffi::OsString::from_vec(line).into()));
            }
            #[cfg(not(unix))]
            return Some(
                String::from_utf8(line)
                    .map(PathBuf::from)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            );
        }
    }
}

fn lint_key(cwd: &Path, path: &Path) -> PathBuf {
    let absolute = cwd.join(path);
    if !absolute.as_os_str().as_encoded_bytes().contains(&0)
        && absolute
            .components()
            .any(|part| part == Component::ParentDir)
    {
        // Resolve parent traversal without treating a final symlink as its target.
        let resolved = if let Some(name) = absolute.file_name() {
            absolute
                .parent()
                .and_then(|parent| parent.canonicalize().ok())
                .map(|parent| parent.join(name))
        } else {
            absolute.canonicalize().ok()
        };
        if let Some(resolved) = resolved {
            return resolved;
        }
    }
    absolute
}

fn error_reason(message: &str) -> &str {
    message.split(" (os error ").next().unwrap_or(message)
}

fn list_failure(
    output: &mut impl Write,
    format: &str,
    source: Option<&Path>,
    error: &io::Error,
    opening: bool,
) -> io::Result<u8> {
    let source = shown(source.unwrap_or_else(|| Path::new("-")));
    let reason = error.to_string();
    let detail = match error.raw_os_error() {
        Some(code) if opening && source != "-" => {
            let filename = source.replace('\\', "\\\\").replace('\'', "\\'");
            format!("[Errno {code}] {}: '{filename}'", error_reason(&reason))
        }
        Some(code) => format!("[Errno {code}] {}", error_reason(&reason)),
        None => reason,
    };
    let message = format!("{source}: cannot read the list of paths ({detail})");
    if format == "json" {
        let report = serde_json::json!({
            "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
            "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
            "errors": [{ "message": message, "help": null }]
        });
        serde_json::to_writer_pretty(&mut *output, &report)?;
        writeln!(output)?;
        output.flush()?;
    } else {
        use std::fmt::Write as _;
        let mut safe = String::with_capacity(message.len());
        for ch in message.chars() {
            if ch.is_control() || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                let code = u32::from(ch);
                if code <= 0xff {
                    let _ = write!(safe, "\\x{code:02x}");
                } else {
                    let _ = write!(safe, "\\u{code:04x}");
                }
            } else {
                safe.push(ch);
            }
        }
        let _ = writeln!(io::stderr(), "citesync: {safe}");
    }
    Ok(3)
}

fn no_lint_paths() {
    let _ = writeln!(
        io::stderr(),
        "citesync: warning: no supported metadata file found to lint"
    );
}

fn open_nonblocking(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    // Neither a metadata operand nor a named list should block on a FIFO.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    options.open(path)
}

fn lint_file<'a>(path: &Path, name: &'a str) -> Report<'a> {
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return unreadable(name, "cannot read: open: embedded null character in path");
    }
    if !supported_filename(name) || path.is_dir() {
        return unreadable(name, "only CodeMeta JSON files are supported");
    }
    let read = || -> io::Result<_> {
        let file = open_nonblocking(path)?;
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
            let reason = error_reason(&message);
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
