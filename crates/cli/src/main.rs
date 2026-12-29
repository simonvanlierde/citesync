mod capture;
mod cite;
mod fs;
mod hosted;

use citesync_core::{CONFIG_PATH, Options, ReportFormat, discover_paths, plan, rules, validate};
use clap::error::{ContextKind, ContextValue};
use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use serde_json::json;
use similar::TextDiff;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    version,
    about = "Check software metadata and regenerate explicitly managed files.",
    after_help = "Exit codes:\n  0  no findings\n  1  at least one finding\n  2  invalid command-line arguments\n  3  citesync couldn't run"
)]
struct Cli {
    /// Print one JSON document on standard output, errors included.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lint standalone documents without reading project config.
    Lint {
        /// Metadata files. The filename picks the format, and other JSON reads as CodeMeta.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Report format: the v1 JSON envelope, one JSON line per file, or SARIF 2.1.0.
        #[arg(long, value_parser = ["json", "jsonl", "sarif"])]
        format: Option<String>,
    },
    /// Ask the public CiteSync API to fetch and lint an HTTPS URL.
    #[command(after_help = "Example: citesync lint-url https://example.org/codemeta.json")]
    LintUrl {
        /// Public HTTPS URL of a metadata file.
        #[arg(value_parser = hosted::public_url)]
        url: String,
        /// Override the metadata filename inferred from the URL.
        #[arg(long)]
        filename: Option<String>,
    },
    /// Render a public citation or replay a saved capture offline.
    Cite(cite::Citation),
    /// List v1 rules and their reference URLs.
    Rules,
    /// Generate a JSON bundle of citation files from one metadata document.
    Generate {
        /// Metadata document, or - for CodeMeta on standard input.
        file: PathBuf,
        /// Include a base64 ZIP of the generated citation files.
        #[arg(long)]
        archive: bool,
    },
    /// Render one citation format from one metadata document.
    Export {
        /// Metadata document, or - for CodeMeta on standard input.
        file: PathBuf,
        /// Citation format to print.
        #[arg(long, value_parser = ["apa", "bibtex", "cff", "codemeta", "codemeta-3.0", "codemeta-4.0", "csl-json", "datacite", "endnote", "jsonld", "ris", "zenodo"])]
        format: String,
    },
    /// Compare project metadata with the configured authority.
    Check(Project),
    /// Regenerate only paths listed in [managed].
    Write {
        #[command(flatten)]
        project: Project,
        /// Preview the exact replacements without writing.
        #[arg(long)]
        dry_run: bool,
    },
    // Older executables must reject the hook command before writing anything.
    #[command(hide = true)]
    HookWrite,
}

#[derive(Args, Default)]
struct Project {
    /// Project directory. Defaults to the nearest config or Git root.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Project-relative authority path, overriding citesync.toml.
    #[arg(long, value_parser = path_argument)]
    source: Option<String>,
    /// Project-relative Cargo workspace manifest for inherited metadata.
    #[arg(long, value_parser = path_argument)]
    cargo_workspace: Option<String>,
    /// Permit managed CodeMeta 4.0 to be replaced with 3.0.
    #[arg(long)]
    migrate_codemeta: bool,
}

fn path_argument(value: &str) -> Result<String, String> {
    citesync_core::project_path(value)?;
    Ok(value.into())
}

/// Characters that can drive a terminal or reorder what it shows.
fn unsafe_in_terminal(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Escapes text from a file, path or the network, except line feeds and tabs.
fn terminal_text(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        if unsafe_in_terminal(ch) && !matches!(ch, '\n' | '\t') {
            escaped.extend(ch.escape_unicode());
        } else {
            escaped.push(ch);
        }
    }
    escaped
}

/// Escapes serialized JSON. The value stays the same: these characters occur only in strings.
fn terminal_json(json: &str) -> String {
    let mut escaped = String::with_capacity(json.len());
    for ch in json.chars() {
        if unsafe_in_terminal(ch) && ch != '\n' {
            escaped.push_str(&format!("\\u{:04x}", u32::from(ch)));
        } else {
            escaped.push(ch);
        }
    }
    escaped
}

/// Quotes a path or message on one line.
fn quoted(text: &str) -> String {
    terminal_json(&json!(text).to_string())
}

fn emit(out: &mut impl Write, value: &impl Serialize) -> Result<(), String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    writeln!(out, "{}", terminal_json(&json)).map_err(|e| e.to_string())
}

fn show(out: &mut impl Write, findings: &[citesync_core::Finding]) -> Result<(), String> {
    for finding in findings {
        writeln!(
            out,
            "{}: {}: {}",
            quoted(&finding.path),
            finding.rule,
            quoted(&finding.message)
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn project_root(project: &Project) -> io::Result<PathBuf> {
    if let Some(root) = &project.root {
        // Resolve symlinks in --root like `cd` does; fs::root still refuses them inside the project.
        let root = std::fs::canonicalize(root)
            .map_err(|e| io::Error::new(e.kind(), format!("--root {}: {e}", root.display())))?;
        return fs::root(&root);
    }
    let cwd = std::env::current_dir()?;
    for path in cwd.ancestors() {
        if std::fs::symlink_metadata(path.join(CONFIG_PATH)).is_ok() || path.join(".git").exists() {
            return fs::root(path);
        }
    }
    fs::root(&cwd)
}

fn old_config(root: &Path, pyproject: &citesync_core::Input) -> Option<&'static str> {
    if std::fs::symlink_metadata(root.join(".citesync.toml")).is_ok() {
        return Some(".citesync.toml");
    }
    let citesync_core::Input::Present(bytes) = pyproject else {
        return None;
    };
    let doc: toml::Table = std::str::from_utf8(bytes).ok()?.parse().ok()?;
    doc.get("tool")?
        .get("citesync")
        .map(|_| "[tool.citesync] in pyproject.toml")
}

fn run_project(
    out: &mut impl Write,
    project: Project,
    json: bool,
    write: bool,
    dry_run: bool,
) -> Result<u8, String> {
    let options = Options {
        source: project.source.as_deref(),
        write,
        migrate_codemeta: project.migrate_codemeta,
        cargo_workspace: project.cargo_workspace.as_deref(),
    };
    let root = project_root(&project).map_err(|e| e.to_string())?;
    let mut observed = fs::ReadSet::new(root.clone());
    let config = observed.add(CONFIG_PATH);
    for path in discover_paths(&config, options)? {
        observed.add(&path);
    }
    // Settings left in the old places would otherwise be ignored without a word.
    if let Some(old) = old_config(&root, &observed.add("pyproject.toml")) {
        return Err(format!(
            "{old} is no longer read; move its settings to {CONFIG_PATH}"
        ));
    }
    let workspaces = if options.cargo_workspace.is_some() {
        Default::default()
    } else {
        observed
            .cargo_workspaces()
            .map_err(|error| error.to_string())?
    };
    let snapshot = observed.snapshot();
    let plan = plan(&snapshot, options, &workspaces)?;
    observed
        .verify_targets(
            citesync_core::managed_paths(&config)?
                .iter()
                .map(String::as_str),
            write,
        )
        .map_err(|e| e.to_string())?;
    let mut status =
        u8::from(!plan.authored.is_empty() || !plan.managed.is_empty() && (!write || dry_run));
    let apply = (write && !dry_run).then(|| observed.apply(&plan.edits));
    if let Some(report) = &apply
        && report.error.is_some()
    {
        status = 3;
    }
    if json {
        let mut value = serde_json::to_value(&plan).map_err(|e| e.to_string())?;
        if let Some(report) = &apply {
            value["apply"] = serde_json::to_value(report).map_err(|e| e.to_string())?;
        }
        emit(out, &value)?;
    } else {
        show(out, &plan.authored)?;
        if !write || dry_run {
            show(out, &plan.managed)?;
        }
        if write && dry_run {
            for edit in &plan.edits {
                let old = match &snapshot[&edit.path] {
                    citesync_core::Input::Present(bytes) => String::from_utf8_lossy(bytes),
                    _ => "".into(),
                };
                let new = String::from_utf8_lossy(&edit.bytes);
                let safe_path = quoted(&edit.path);
                let old_path = if edit.kind == citesync_core::EditKind::Create {
                    "/dev/null"
                } else {
                    &safe_path
                };
                write!(
                    out,
                    "{}",
                    TextDiff::from_lines(terminal_text(&old), terminal_text(&new))
                        .unified_diff()
                        .header(old_path, &safe_path)
                )
                .map_err(|e| e.to_string())?;
            }
        }
        if let Some(report) = apply {
            for path in report.applied {
                writeln!(out, "wrote {}", quoted(&path)).map_err(|e| e.to_string())?;
            }
            if let Some(error) = report.error {
                return Err(format!("{error}; not written: {:?}", report.pending));
            }
        }
    }
    Ok(status)
}

fn run_lint(
    out: &mut impl Write,
    paths: Vec<PathBuf>,
    format: Option<&str>,
    json: bool,
) -> Result<u8, String> {
    let inputs = paths
        .into_iter()
        .map(|path| {
            let bytes =
                read_document(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            Ok((path.to_string_lossy().into_owned(), bytes))
        })
        .collect::<Result<Vec<_>, String>>()?;
    // Naming any --format asks for that report, as --json does for the JSON one.
    let json = json || format.is_some();
    let format: ReportFormat = format.unwrap_or("json").parse()?;
    let report = validate(
        inputs
            .iter()
            .map(|(path, bytes)| (path.as_str(), Some(path.as_str()), bytes.as_slice())),
        format,
        env!("CARGO_PKG_VERSION"),
    );
    if format == ReportFormat::Jsonl {
        let lines = report["jsonl"].as_str().ok_or("invalid lint report")?;
        out.write_all(terminal_json(lines).as_bytes())
            .map_err(|e| e.to_string())?;
        let found = lines.lines().any(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .is_ok_and(|row| row["findings"].as_array().is_some_and(|f| !f.is_empty()))
        });
        return Ok(u8::from(found));
    }
    if format == ReportFormat::Sarif {
        emit(out, &report)?;
        let results = report["runs"][0]["results"].as_array();
        return Ok(u8::from(results.is_some_and(|r| !r.is_empty())));
    }
    let findings = report["findings"].as_array().ok_or("invalid lint report")?;
    if json {
        emit(out, &report)?;
    } else {
        for found in findings {
            let term = match &found["term"] {
                serde_json::Value::Null => String::new(),
                term => format!("{term}: "),
            };
            let line = format!(
                "{}: {}: {term}{}",
                found["file"],
                found["rule"].as_str().unwrap_or_default(),
                found["message"]
            );
            // The values are JSON strings.
            writeln!(out, "{}", terminal_json(&line)).map_err(|e| e.to_string())?;
        }
    }
    Ok(u8::from(!findings.is_empty()))
}

fn run_rules(out: &mut impl Write, json: bool) -> Result<u8, String> {
    let report = rules(env!("CARGO_PKG_VERSION"));
    if json {
        emit(out, &report)?;
    } else {
        for rule in report["rules"].as_array().ok_or("invalid rule registry")? {
            writeln!(
                out,
                "{}: {}",
                rule["rule"].as_str().unwrap_or_default(),
                rule["summary"].as_str().unwrap_or_default()
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(0)
}

fn read_document(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((citesync_core::MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The workspace manifest a Cargo member inherits from, found as `check` finds it.
fn cargo_workspace(file: &Path) -> io::Result<Option<Vec<u8>>> {
    if file.file_name() != Some("Cargo.toml".as_ref()) {
        return Ok(None);
    }
    let manifest = std::fs::canonicalize(file)?;
    let directory = manifest
        .parent()
        .ok_or_else(|| io::Error::other("no directory"))?;
    let mut observed = fs::ReadSet::new(fs::root(directory)?);
    observed.add("Cargo.toml");
    Ok(observed.cargo_workspaces()?.remove("Cargo.toml"))
}

fn run_generation(
    out: &mut impl Write,
    file: &Path,
    archive: bool,
    format: Option<&str>,
    json: bool,
) -> Result<u8, String> {
    let (label, bytes) = if file == Path::new("-") {
        let mut bytes = Vec::new();
        io::stdin()
            .lock()
            .take((citesync_core::MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        ("codemeta.json".into(), bytes)
    } else {
        let bytes = read_document(file).map_err(|error| format!("{}: {error}", file.display()))?;
        (file.to_string_lossy(), bytes)
    };
    let workspace =
        cargo_workspace(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let workspace = workspace.as_deref();
    if let Some(format) = format {
        let text = citesync_core::export(&label, &bytes, format, workspace)?;
        if json {
            emit(
                out,
                &serde_json::json!({"schema_version": 1, "format": format, "text": text}),
            )?;
        } else {
            out.write_all(text.as_bytes())
                .map_err(|error| error.to_string())?;
        }
    } else {
        let mut output = citesync_core::generate(&label, &bytes, archive, &[], workspace)?;
        output["schema_version"] = 1.into();
        emit(out, &output)?;
    }
    Ok(0)
}

/// Escapes an error message, which can quote upstream text, onto one line.
fn printable(message: &str) -> String {
    terminal_text(message)
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

/// `--json` before any `--`, read from the raw arguments for when clap's result isn't available.
fn wants_json() -> bool {
    std::env::args_os()
        .skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--json")
}

fn report_error(
    out: &mut impl Write,
    message: &str,
    help: Option<&str>,
    json: bool,
    code: u8,
) -> ExitCode {
    let reported = json && {
        let report = json!({
            "schema_version": 1,
            "tool": {"name": "citesync", "version": env!("CARGO_PKG_VERSION")},
            "error": message,
            "errors": [{"message": message, "help": help}],
        });
        let written = writeln!(out, "{}", terminal_json(&report.to_string()));
        // A closed pipe is the reader's choice. Any other failure falls back to stderr.
        written
            .and_then(|()| out.flush())
            .map_or_else(|error| error.kind() == io::ErrorKind::BrokenPipe, |()| true)
    };
    if !reported {
        let mut stderr = io::stderr().lock();
        let _ = writeln!(stderr, "error: {}", printable(message));
        if let Some(help) = help {
            let _ = writeln!(stderr, "help: {}", printable(help));
        }
    }
    ExitCode::from(code)
}

/// A clap error as one message and its hint: the valid values or a suggestion.
fn usage_error(error: &clap::Error) -> (String, Option<String>) {
    let text = error.to_string();
    let (help, message): (Vec<_>, Vec<_>) = text
        .lines()
        .take_while(|line| !line.starts_with("Usage:") && !line.starts_with("For more information"))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .partition(|line| {
            ["[possible values:", "[subcommands:", "tip:"]
                .iter()
                .any(|start| line.starts_with(start))
        });
    let message = message.join(" ");
    (
        message
            .strip_prefix("error: ")
            .unwrap_or(&message)
            .to_owned(),
        (!help.is_empty()).then(|| help.join(" ")),
    )
}

/// Standard output that remembers a reader that went away, as with `citesync generate | head`.
struct Stdout {
    lock: io::StdoutLock<'static>,
    closed: bool,
}

impl Write for Stdout {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let result = self.lock.write(buf);
        self.closed |= matches!(&result, Err(e) if e.kind() == io::ErrorKind::BrokenPipe);
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        let result = self.lock.flush();
        self.closed |= matches!(&result, Err(e) if e.kind() == io::ErrorKind::BrokenPipe);
        result
    }
}

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|info| {
        let message = format!("internal error: {}", info.to_string().replace(":\n", ": "));
        let help = "please report this at https://github.com/simonvanlierde/citesync/issues";
        // The CLI is single-threaded, so the stdout lock main holds is reentrant here.
        let _ = report_error(&mut io::stdout(), &message, Some(help), wants_json(), 3);
        std::process::exit(3);
    }));
    // Lets tests reach the panic hook; compiled out of release builds.
    if cfg!(debug_assertions) && std::env::var_os("CITESYNC_PANIC_FOR_TEST").is_some() {
        panic!("test panic");
    }
    let mut out = Stdout {
        lock: io::stdout().lock(),
        closed: false,
    };
    let Cli { json, command } = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(mut error) if error.use_stderr() => {
            // clap echoes a value as it is, and a refused URL can hold a password or a token.
            for kind in [
                ContextKind::InvalidValue,
                ContextKind::InvalidArg,
                ContextKind::InvalidSubcommand,
            ] {
                if let Some(ContextValue::String(value)) = error.get(kind) {
                    let shown = if value.contains(['@', '?', '#']) {
                        "<hidden>".into()
                    } else {
                        printable(value)
                    };
                    error.insert(kind, ContextValue::String(shown));
                }
            }
            if wants_json() {
                let (message, help) = usage_error(&error);
                return report_error(&mut out, &message, help.as_deref(), true, 2);
            }
            error.exit();
        }
        Err(error) => {
            drop(out);
            error.exit();
        }
    };
    if let Command::Cite(citation) = &command
        && let Err(error) = citation.validate(json)
    {
        return report_error(&mut out, &error, None, json, 2);
    }
    let result = match command {
        Command::Lint { files, format } => run_lint(&mut out, files, format.as_deref(), json),
        Command::LintUrl { url, filename } => hosted::lint_url(&url, filename.as_deref())
            .and_then(|(report, code)| emit(&mut out, &report).map(|()| code)),
        Command::Cite(citation) => citation.run(&mut out, json),
        Command::Rules => run_rules(&mut out, json),
        Command::Generate { file, archive } => run_generation(&mut out, &file, archive, None, json),
        Command::Export { file, format } => {
            run_generation(&mut out, &file, false, Some(&format), json)
        }
        Command::Check(project) => run_project(&mut out, project, json, false, false),
        Command::Write { project, dry_run } => run_project(&mut out, project, json, true, dry_run),
        Command::HookWrite => run_project(&mut out, Project::default(), json, true, false),
    }
    .and_then(|code| out.flush().map(|()| code).map_err(|e| e.to_string()));
    match result {
        Ok(code) => ExitCode::from(code),
        // A closed pipe is the reader's choice, not an error to report.
        Err(_) if out.closed => ExitCode::from(3),
        Err(error) => report_error(&mut out, &error, None, json, 3),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_argument_has_help() {
        use clap::CommandFactory;
        let mut cli = super::Cli::command();
        cli.build();
        for command in std::iter::once(&cli).chain(cli.get_subcommands()) {
            for argument in command.get_arguments() {
                assert!(
                    argument.get_help().is_some(),
                    "{}: {}",
                    command.get_name(),
                    argument.get_id()
                );
            }
        }
        assert!(cli.render_help().to_string().contains("Exit codes:"));
    }

    #[test]
    fn printable_escapes_only_unsafe_characters() {
        assert_eq!(super::printable("it's \"fine\""), "it's \"fine\"");
        assert_eq!(super::printable("a\u{1b}[2Jb\n"), "a\\u{1b}[2Jb\\n");
        assert_eq!(
            super::printable("\u{7f}\u{9b}\u{2028}\u{202e}\t"),
            r"\u{7f}\u{9b}\u{2028}\u{202e}\t"
        );
        // Persian spelling needs U+200C, which moves nothing on the screen.
        let name = "\u{645}\u{6cc}\u{200c}\u{62e}";
        assert_eq!(super::printable(name), name);
        assert_eq!(super::quoted(name), format!("\"{name}\""));
    }
}
