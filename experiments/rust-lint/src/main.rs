mod candidate_cli;
mod init_cli;
mod lookup_cli;
mod surface_cli;
mod sync_cli;

use citesync_rust::lint_output::{CodeScan, printable, shown, summary};
use citesync_rust::{
    MAX_BYTES, Report, json_report, lint, supported_filename, unreadable, unreadable_with_help,
};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

const HELP: &str =
    "Usage: citesync-rust lint [--format text|jsonl|json|github|sarif] [--files-from FILE|-] [PATH...]
       citesync-rust {check|write|init|export|cite|config|rules|explain|lookup|generate} --help
Lint CodeMeta, CFF, Python distribution metadata, npm, Zenodo and Composer offline.
Directory scans skip hidden directories, node_modules and virtual environments.
With no paths or path list, search the current directory.
--files-from reads one path per line; - reads stdin.
--quiet shows only errors in text and code-scanning reports. --color accepts auto, always or never.
Example: citesync-rust lint corpus --format jsonl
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
    if cmd == "--candidate" {
        return candidate_cli::run(operands, &mut stdout);
    }
    if let Some(command @ ("rules" | "explain")) = cmd.to_str() {
        return citesync_rust::rule_commands::run(command, operands, &mut stdout);
    }
    if cmd == "init" || cmd == "export" {
        return init_cli::run(operands, cmd == "export", &mut stdout);
    }
    if cmd == "cite" {
        return citesync_rust::cite_replay::run(operands, &mut stdout);
    }
    if cmd == "generate" {
        return surface_cli::generate(operands, &mut stdout);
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
    let mut format = Some("text");
    let mut files_from = None;
    let mut quiet = false;
    let mut color = Some("auto");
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
        } else if matches!(text, "-q" | "--quiet") {
            quiet = true;
        } else if text == "--color" {
            color = args.next().and_then(|value| value.to_str());
        } else if let Some(value) = text.strip_prefix("--color=") {
            color = Some(value);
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
    let Some(format @ ("text" | "jsonl" | "json" | "github" | "sarif")) = format else {
        return Ok(usage());
    };
    let Some(color @ ("auto" | "always" | "never")) = color else {
        return Ok(usage());
    };
    if paths.is_empty() && files_from.is_none() {
        paths.push(PathBuf::from("."));
    }

    let listed = match files_from.map(PathList::open).transpose() {
        Ok(listed) => listed,
        Err(error) => return list_failure(&mut stdout, format, files_from, &error, true),
    };
    let cwd = std::env::current_dir()?;
    let explicit: HashSet<_> = paths.iter().map(|path| lint_key(&cwd, path)).collect();
    let mut failed = 0;
    let mut seen = HashSet::new();
    let paths = paths
        .into_iter()
        .map(Ok)
        .chain(listed.into_iter().flatten())
        .flat_map(|entry| match entry {
            Ok(path) => LintPaths::new(path),
            Err(error) => LintPaths::one_error(error),
        })
        .filter(|entry| match entry {
            Ok((path, problem)) => {
                let key = lint_key(&cwd, path);
                !(matches!(problem, Some(WalkProblem::Symlink)) && explicit.contains(&key))
                    && seen.insert(key)
            }
            Err(_) => true,
        });
    if format == "jsonl" {
        let mut files = 0;
        for path in paths {
            let (path, problem) = match path {
                Ok(path) => path,
                Err(error) => return list_failure(&mut stdout, format, files_from, &error, false),
            };
            let name = shown(&path);
            let report = lint_entry(&path, &name, problem.as_ref());
            failed |= report.exit_code();
            serde_json::to_writer(&mut stdout, &report)?;
            writeln!(stdout)?;
            stdout.flush()?;
            files += 1;
        }
        if files == 0 && !quiet {
            no_lint_paths();
        }
    } else {
        let paths = match paths.collect::<io::Result<Vec<_>>>() {
            Ok(paths) => paths,
            Err(error) => return list_failure(&mut stdout, format, files_from, &error, false),
        };
        if paths.is_empty() && !quiet {
            no_lint_paths();
        }
        let names: Vec<_> = paths.iter().map(|(path, _)| shown(path)).collect();
        let reports = paths
            .iter()
            .zip(&names)
            .map(|((path, problem), name)| {
                let report = lint_entry(path, name, problem.as_ref());
                failed |= report.exit_code();
                report
            })
            .collect();
        let scan = match format {
            "github" => Some(CodeScan::Github),
            "sarif" => Some(CodeScan::Sarif),
            _ => None,
        };
        if let Some(scan) = scan {
            let top = cwd
                .ancestors()
                .find(|path| path.join(".git/HEAD").is_file() || path.join(".git").is_file())
                .unwrap_or(&cwd);
            let paths = paths
                .iter()
                .map(|(path, _)| {
                    let absolute = lint_key(&cwd, path);
                    if let Ok(local) = absolute.strip_prefix(top) {
                        if local.as_os_str().is_empty() {
                            PathBuf::from(".")
                        } else {
                            local.into()
                        }
                    } else if scan == CodeScan::Sarif {
                        absolute
                    } else {
                        path.clone()
                    }
                })
                .collect::<Vec<_>>();
            scan.render(&mut stdout, &paths, reports, quiet)?;
        } else {
            let report = json_report(reports);
            if format == "json" {
                serde_json::to_writer_pretty(&mut stdout, &report)?;
                writeln!(stdout)?;
            } else {
                text_report(&mut stdout, &report, quiet, use_color(color))?;
            }
        }
        stdout.flush()?;
    }
    Ok(failed)
}

enum WalkProblem {
    Symlink,
    CannotList(io::Error),
}

enum PendingPath {
    Directory(PathBuf),
    File(PathBuf, Option<WalkProblem>),
    InputError(io::Error),
}

struct LintPaths(Vec<PendingPath>);

impl LintPaths {
    fn new(path: PathBuf) -> Self {
        if path.is_dir() {
            Self(vec![PendingPath::Directory(path)])
        } else {
            Self(vec![PendingPath::File(path, None)])
        }
    }

    fn one_error(error: io::Error) -> Self {
        Self(vec![PendingPath::InputError(error)])
    }

    fn directory(&mut self, path: &Path) -> io::Result<()> {
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        if entries.iter().any(|entry| {
            entry.file_name() == "pyvenv.cfg"
                && entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_file() || kind.is_symlink())
        }) {
            return Ok(());
        }
        entries.sort_by_cached_key(fs::DirEntry::file_name);
        for entry in entries.into_iter().rev() {
            let name = entry.file_name();
            let kind = entry.file_type();
            let path = entry
                .path()
                .components()
                .filter(|part| *part != Component::CurDir)
                .collect();
            if kind.as_ref().is_ok_and(fs::FileType::is_dir) {
                if name != "node_modules" && !name.as_encoded_bytes().starts_with(b".") {
                    self.0.push(PendingPath::Directory(path));
                }
            } else if name == "dataset.codemeta.json"
                || name
                    .to_str()
                    .and_then(citesync_rust::config::format_of)
                    .is_some()
            {
                let problem = kind
                    .is_ok_and(|kind| kind.is_symlink())
                    .then_some(WalkProblem::Symlink);
                self.0.push(PendingPath::File(path, problem));
            }
        }
        Ok(())
    }
}

impl Iterator for LintPaths {
    type Item = io::Result<(PathBuf, Option<WalkProblem>)>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.0.pop()? {
                PendingPath::Directory(path) => {
                    if let Err(error) = self.directory(&path) {
                        return Some(Ok((path, Some(WalkProblem::CannotList(error)))));
                    }
                }
                PendingPath::File(path, problem) => return Some(Ok((path, problem))),
                PendingPath::InputError(error) => return Some(Err(error)),
            }
        }
    }
}

fn lint_entry<'a>(path: &Path, name: &'a str, problem: Option<&WalkProblem>) -> Report<'a> {
    match problem {
        Some(WalkProblem::Symlink) => unreadable_with_help(
            name,
            "a symlink, not followed in a directory",
            "Name the symlink explicitly to lint it.",
        ),
        Some(WalkProblem::CannotList(error)) => unreadable(
            name,
            format!("cannot list: {}", error_reason(&error.to_string())),
        ),
        None => lint_file(path, name),
    }
}

fn use_color(when: &str) -> bool {
    if when != "auto" {
        return when == "always";
    }
    let env = |name| std::env::var(name).unwrap_or_default();
    if !env("NO_COLOR").is_empty() {
        return false;
    }
    let force = env("FORCE_COLOR");
    if !force.is_empty() {
        return !matches!(force.to_ascii_lowercase().as_str(), "0" | "false");
    }
    if !matches!(env("CLICOLOR_FORCE").as_str(), "" | "0") {
        return true;
    }
    env("CLICOLOR") != "0" && env("TERM") != "dumb" && io::stdout().is_terminal()
}

fn text_report(
    output: &mut impl Write,
    report: &serde_json::Value,
    quiet: bool,
    color: bool,
) -> io::Result<()> {
    if let Some(findings) = report["findings"].as_array() {
        for finding in findings {
            let get = |key| finding[key].as_str().unwrap_or_default();
            let severity = get("severity");
            let ansi = match severity {
                "error" => "1;31",
                "warning" if !quiet => "1;33",
                _ => continue,
            };
            let file = printable(get("file"), false);
            if let Some(line) = finding["line"].as_u64() {
                let column = finding["column"].as_u64().unwrap_or(1);
                write!(output, "{file}:{line}:{column}: ")?;
            } else if !file.is_empty() {
                write!(output, "{file}: ")?;
            }
            if color {
                write!(output, "\x1b[{ansi}m{severity}\x1b[0m")?;
            } else {
                write!(output, "{severity}")?;
            }
            write!(output, "[{}] ", get("rule"))?;
            if let Some(term) = finding["term"].as_str() {
                write!(output, "{}: ", printable(term, false))?;
            }
            writeln!(
                output,
                "{}\n  help: {}",
                printable(get("message"), false),
                get("help")
            )?;
        }
    }
    if !quiet {
        let count = |key| report["summary"][key].as_u64().unwrap_or_default() as usize;
        writeln!(
            output,
            "{}",
            summary(count("files"), count("errors"), count("warnings"))
        )?;
    }
    Ok(())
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
        let _ = writeln!(io::stderr(), "citesync: {}", printable(&message, false));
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
        return unreadable(name, "cannot lint this metadata format");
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
