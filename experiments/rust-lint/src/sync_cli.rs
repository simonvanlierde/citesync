use citesync_rust::json_report;
use citesync_rust::sync::{plan_sync, supports_term};
use similar::TextDiff;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: citesync-rust {check|write} --term TERM [--term TERM ...] [--root DIR] [--source FILE] [--target FILE ...] [--diff] [--format json]
Compare or update selected citation fields in two existing files.
Exit 0 when clean, 1 for check differences or proposed edits, 2 for invalid usage, 3 if the operation could not run.";

pub(super) fn run(args: &[OsString], write: bool, stdout: &mut impl Write) -> io::Result<u8> {
    if args == ["--help"] {
        writeln!(stdout, "{HELP}")?;
        return Ok(0);
    }
    let Some(options) = Options::parse(args, write) else {
        let _ = writeln!(io::stderr(), "{HELP}");
        return Ok(2);
    };
    let operation = || -> Result<_, String> {
        let start = std::env::current_dir().map_err(|e| e.to_string())?;
        let root = options
            .root
            .clone()
            .unwrap_or_else(|| citesync_rust::config::discover_root(&start))
            .canonicalize()
            .map_err(|e| format!("cannot open root: {e}"))?;
        let config = (options.source.is_none() || options.targets.is_empty())
            .then(|| {
                citesync_rust::config::load(&root, &citesync_rust::config::Overrides::default())
            })
            .transpose()?;
        let source_name = options
            .source
            .as_deref()
            .or_else(|| config.as_ref().map(|cfg| cfg.source.as_str()))
            .ok_or("no citation source")?;
        let source = local_file(&root, source_name)?;
        let source_text = read(&source)?;
        let targets = if options.targets.is_empty() {
            config
                .as_ref()
                .and_then(|cfg| cfg.files.clone())
                .unwrap_or_else(|| {
                    ["CITATION.cff", "codemeta.json", ".zenodo.json"]
                        .into_iter()
                        .filter(|name| root.join(name).is_file())
                        .map(str::to_owned)
                        .collect()
                })
                .into_iter()
                .filter(|name| name != source_name)
                .collect()
        } else {
            options.targets
        };
        if targets.is_empty() {
            return Err("no citation target; name a target with --target".into());
        }
        let mut seen = std::collections::HashSet::new();
        let mut reports = Vec::new();
        let mut changes = Vec::new();
        for name in &targets {
            let path = local_file(&root, name)?;
            if source == path || !seen.insert(path.clone()) {
                return Err(format!(
                    "{name}: each target must be separate from the source and other targets"
                ));
            }
            let original = read(&path)?;
            let plan = plan_sync(
                source_name,
                &source_text,
                name,
                &original,
                &options.terms,
                write,
            )?;
            if let Some(replacement) = plan.replacement {
                let verified = plan_sync(
                    source_name,
                    &source_text,
                    name,
                    &replacement,
                    &options.terms,
                    false,
                )?;
                if verified.report.exit_code() != 0 {
                    return Err(format!(
                        "{name}: the planned edit does not fix every selected mismatch"
                    ));
                }
                changes.push(Change {
                    name: name.clone(),
                    path,
                    original,
                    replacement,
                });
            }
            reports.push(plan.report);
        }
        let failed = reports.iter().any(|report| report.exit_code() != 0);
        let mut report = json_report(reports);
        report["summary"]["files"] = (targets.len() + 1).into();
        if write && !options.diff {
            replace_all(&changes).map_err(|e| format!("cannot save citation files: {e}"))?;
            report["written_files"] = serde_json::json!(
                changes
                    .iter()
                    .map(|change| &change.name)
                    .collect::<Vec<_>>()
            );
            report["fixed"] = report["summary"]["errors"].clone();
            report["summary"]["errors"] = 0.into();
            report["findings"] = serde_json::json!([]);
        }
        let status = u8::from(failed && (!write || options.diff));
        Ok((status, report, changes))
    };
    let (status, report, changes) = match operation() {
        Ok(value) => value,
        Err(message) => {
            let _ = writeln!(io::stderr(), "citesync-rust: {message}");
            return Ok(3);
        }
    };
    if options.diff {
        for change in changes {
            let left = format!("a/{}", change.name);
            let right = format!("b/{}", change.name);
            write!(
                stdout,
                "{}",
                TextDiff::from_lines(&change.original, &change.replacement)
                    .unified_diff()
                    .context_radius(3)
                    .header(&left, &right)
            )?;
        }
    } else {
        serde_json::to_writer_pretty(&mut *stdout, &report)?;
        writeln!(stdout)?;
    }
    stdout.flush()?;
    Ok(status)
}

struct Change {
    name: String,
    path: PathBuf,
    original: String,
    replacement: String,
}

struct Options<'a> {
    root: Option<PathBuf>,
    source: Option<String>,
    targets: Vec<String>,
    terms: Vec<&'a str>,
    diff: bool,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [OsString], write: bool) -> Option<Self> {
        let mut args = args.iter();
        let mut root = None;
        let mut source = None;
        let mut targets = Vec::new();
        let mut terms = Vec::new();
        let mut diff = false;
        while let Some(flag) = args.next() {
            match flag.to_str()? {
                "--root" => root = Some(PathBuf::from(args.next()?)),
                "--source" => source = Some(args.next()?.to_str()?.to_owned()),
                "--target" => targets.push(args.next()?.to_str()?.to_owned()),
                "--term" => {
                    let term = args.next()?.to_str()?;
                    if !supports_term(term) {
                        return None;
                    }
                    terms.push(term);
                }
                "--format" if args.next()? == "json" => {}
                "--json" => {}
                "--diff" if write => diff = true,
                _ => return None,
            }
        }
        if terms.is_empty() {
            return None;
        }
        Some(Self {
            root,
            source,
            targets,
            terms,
            diff,
        })
    }
}

pub(super) fn local_file(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = root
        .join(name)
        .canonicalize()
        .map_err(|e| format!("{name}: {e}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!("{name}: expected a regular file inside the root"));
    }
    Ok(path)
}

pub(super) fn read(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(citesync_rust::MAX_BYTES as u64 + 1)
                .read_to_string(&mut text)
        })
        .map_err(|e| e.to_string())?;
    if text.len() > citesync_rust::MAX_BYTES {
        return Err("use a metadata file smaller than 1 MB".into());
    }
    Ok(text)
}

fn replace_all(changes: &[Change]) -> io::Result<()> {
    let mut staged = Vec::new();
    for change in changes {
        let path = &change.path;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("target has no parent directory"))?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(change.replacement.as_bytes())?;
        temporary
            .as_file()
            .set_permissions(fs::metadata(path)?.permissions())?;
        temporary.as_file().sync_all()?;
        staged.push((temporary, path));
    }
    for change in changes {
        if read(&change.path).map_err(io::Error::other)? != change.original {
            return Err(io::Error::other(format!(
                "{} changed while planning the edit",
                change.name
            )));
        }
    }
    for (temporary, path) in staged {
        temporary.persist(path).map_err(|error| error.error)?;
    }
    Ok(())
}
