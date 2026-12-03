use citesync_rust::sync::{SyncRules, plan_repo_sync, supports_term};
use citesync_rust::{config, json_report, repo_rules, unreadable};
use similar::TextDiff;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: citesync-rust {check|write} [--term TERM ...] [--root DIR] [--source FILE] [--target FILE ...] [--diff] [--format json]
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
        let automatic = options.terms.is_empty();
        let config = config::load(
            &root,
            &config::Overrides {
                source: options.source,
                dataset_codemeta: options.dataset,
                dataset_license: options.dataset_license,
            },
        )?;
        let source_name = config.source.as_str();
        let source = local_file(&root, source_name)?;
        let source_text = read(&source)?;
        let dataset = repo_rules::dataset_path(&root, &config)?;
        let targets = if options.targets.is_empty() {
            repo_rules::discover(&root, &config)?
        } else {
            options.targets
        };
        let mut seen = std::collections::HashSet::new();
        let mut reports = Vec::new();
        let mut changes = Vec::new();
        let mut fixed = 0;
        let mut checked_files = 1;
        if automatic && config::format_of(source_name) == Some("codemeta") {
            reports.push(repo_rules::codemeta_findings(
                source_name,
                &source_text,
                &config.ignore,
            ));
        }
        for name in &targets {
            let is_dataset = dataset.as_deref() == Some(name);
            if automatic && !is_dataset && !repo_rules::native_readable(name) {
                reports.push(repo_rules::skipped(
                    name,
                    "no native metadata reader for this format",
                    &config.ignore,
                ));
                continue;
            }
            if !config::inside(&root, name) {
                return Err(format!(
                    "{name}: expected a relative target inside the repository"
                ));
            }
            let path = match local_file(&root, name) {
                Ok(path) => path,
                Err(_) if automatic && !root.join(name).exists() => {
                    let allowed = !config.ignore.iter().any(|rule| rule == "file-missing");
                    if is_dataset
                        && write
                        && allowed
                        && config::format_of(source_name) == Some("codemeta")
                    {
                        let generated = citesync_rust::new_dataset::create_dataset(
                            &source_text,
                            config.codemeta_version.as_deref(),
                            config.dataset_license.as_deref(),
                        )?;
                        for (term, reason) in generated.skipped {
                            reports.push(repo_rules::skipped_term(
                                name,
                                term,
                                &reason,
                                &config.ignore,
                            ));
                        }
                        changes.push(Change {
                            name: name.clone(),
                            path: root.join(name),
                            original: None,
                            replacement: generated.text,
                        });
                        fixed += 1;
                        checked_files += usize::from(!options.diff);
                        if !options.diff {
                            continue;
                        }
                    }
                    reports.push(repo_rules::missing_configured(
                        name,
                        is_dataset,
                        &config.ignore,
                    ));
                    continue;
                }
                Err(message) => return Err(message),
            };
            if source == path || !seen.insert(path.clone()) {
                return Err(format!(
                    "{name}: each target must be separate from the source and other targets"
                ));
            }
            let original = read(&path)?;
            checked_files += 1;
            let rules = SyncRules {
                dataset: is_dataset,
                dataset_license: config.dataset_license.as_deref(),
                codemeta_version: config.codemeta_version.as_deref(),
                fill: config.fill_missing.get(name).map_or(&[], Vec::as_slice),
                ignore: &config.ignore,
                manifest_write_terms: Some(&config.write_manifests),
            };
            let plan = plan_repo_sync(
                source_name,
                &source_text,
                name,
                &original,
                &options.terms,
                write,
                &rules,
            )?;
            if automatic && (is_dataset || config::format_of(name) == Some("codemeta")) {
                let lint_text = if write && !options.diff {
                    plan.replacement.as_deref().unwrap_or(&original)
                } else {
                    &original
                };
                reports.push(repo_rules::codemeta_findings(
                    name,
                    lint_text,
                    &config.ignore,
                ));
            }
            fixed += plan.fixed;
            if let Some(replacement) = plan.replacement {
                let verified = plan_repo_sync(
                    source_name,
                    &source_text,
                    name,
                    &replacement,
                    &options.terms,
                    false,
                    &rules,
                )?;
                if verified.report.error_count()
                    != plan.report.error_count().saturating_sub(plan.fixed)
                {
                    return Err(format!(
                        "{name}: the planned edit does not fix the selected mismatches"
                    ));
                }
                reports.push(if options.diff {
                    plan.report
                } else {
                    verified.report
                });
                changes.push(Change {
                    name: name.clone(),
                    path,
                    original: Some(original),
                    replacement,
                });
            } else {
                reports.push(plan.report);
            }
        }
        for (name, terms) in &config.required_fields {
            let selection = |text| {
                repo_rules::select_required(
                    name,
                    text,
                    dataset.as_deref() == Some(name),
                    terms,
                    &config.ignore,
                )
            };
            if write
                && !options.diff
                && let Some(change) = changes.iter().find(|change| &change.name == name)
            {
                reports.push(selection(Some(&change.replacement)));
                continue;
            }
            if name == source_name {
                reports.push(selection(Some(&source_text)));
            } else if root.join(name).exists() {
                let result = local_file(&root, name).and_then(|path| read(&path));
                reports.push(match result {
                    Ok(text) => selection(Some(&text)),
                    Err(error) => unreadable(name, error),
                });
                if !targets.contains(name) {
                    checked_files += 1;
                }
            } else {
                reports.push(selection(None));
            }
        }
        let failed = reports.iter().any(|report| report.exit_code() != 0);
        let mut report = json_report(reports);
        report["summary"]["files"] = checked_files.into();
        if automatic {
            report["native_scope"] = serde_json::json!({
                "comparison_terms": citesync_rust::sync::supported_terms(),
                "not_covered": ["release tags", "other metadata readers", "export freshness", "cross-file comparison without the source value"]
            });
        }
        if write && !options.diff {
            replace_all(&root, &changes).map_err(|e| format!("cannot save citation files: {e}"))?;
            report["written_files"] = serde_json::json!(
                changes
                    .iter()
                    .map(|change| &change.name)
                    .collect::<Vec<_>>()
            );
            report["fixed"] = fixed.into();
        }
        let status = u8::from(failed || options.diff && !changes.is_empty());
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
            let left = change
                .original
                .as_ref()
                .map_or_else(|| "/dev/null".into(), |_| format!("a/{}", change.name));
            let right = format!("b/{}", change.name);
            write!(
                stdout,
                "{}",
                TextDiff::from_lines(
                    change.original.as_deref().unwrap_or(""),
                    &change.replacement
                )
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
    original: Option<String>,
    replacement: String,
}

struct Options<'a> {
    root: Option<PathBuf>,
    source: Option<String>,
    targets: Vec<String>,
    terms: Vec<&'a str>,
    diff: bool,
    dataset: Option<String>,
    dataset_license: Option<String>,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [OsString], write: bool) -> Option<Self> {
        let mut args = args.iter();
        let mut root = None;
        let mut source = None;
        let mut targets = Vec::new();
        let mut terms = Vec::new();
        let mut diff = false;
        let (mut dataset, mut dataset_license) = (None, None);
        while let Some(flag) = args.next() {
            match flag.to_str()? {
                "--root" => root = Some(PathBuf::from(args.next()?)),
                "--source" => source = Some(args.next()?.to_str()?.to_owned()),
                "--dataset-codemeta" => dataset = Some(args.next()?.to_str()?.to_owned()),
                "--dataset-license" => dataset_license = Some(args.next()?.to_str()?.to_owned()),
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
        Some(Self {
            root,
            source,
            targets,
            terms,
            diff,
            dataset,
            dataset_license,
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

fn replace_all(root: &Path, changes: &[Change]) -> io::Result<()> {
    let mut staged = Vec::new();
    for change in changes {
        let path = &change.path;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("target has no parent directory"))?;
        if change.original.is_none() {
            if !config::inside(root, &change.name) {
                return Err(io::Error::other(
                    "target no longer resolves inside the repository",
                ));
            }
            fs::create_dir_all(parent)?;
        }
        if !parent.canonicalize()?.starts_with(root) {
            return Err(io::Error::other(
                "target no longer resolves inside the repository",
            ));
        }
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        if change.original.is_none() {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o666));
        }
        let mut temporary = builder.tempfile_in(parent)?;
        temporary.write_all(change.replacement.as_bytes())?;
        if change.original.is_some() {
            temporary
                .as_file()
                .set_permissions(fs::metadata(path)?.permissions())?;
        }
        temporary.as_file().sync_all()?;
        staged.push((temporary, change));
    }
    for change in changes {
        let unchanged = if let Some(original) = &change.original {
            read(&change.path).map_err(io::Error::other)? == *original
        } else {
            fs::symlink_metadata(&change.path)
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        };
        if !unchanged {
            return Err(io::Error::other(format!(
                "{} changed while planning the edit",
                change.name
            )));
        }
    }
    for (temporary, change) in staged {
        if change.original.is_some() {
            temporary
                .persist(&change.path)
                .map_err(|error| error.error)?;
        } else {
            temporary
                .persist_noclobber(&change.path)
                .map_err(|error| error.error)?;
        }
    }
    Ok(())
}
