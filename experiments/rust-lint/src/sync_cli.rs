use citesync_rust::sync::{
    GAP_TERMS, GapCheck, SyncRules, plan_repo_sync, supports_term, validate_repo_source,
};
use citesync_rust::{config, json_report, repo_rules, unreadable};
use similar::TextDiff;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "Usage: citesync-rust {check|write} [--term TERM ...] [--root DIR] [--source FILE] [--target FILE ...] [--diff] [--format json]
Compare or update configured fields across a repository. Use --term to select fields explicitly.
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
        let default_source = options.source.is_none();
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
        if automatic && !repo_rules::native_readable(source_name) {
            return Err(format!(
                "{source_name}: no native metadata reader for this format"
            ));
        }
        let (source_text, source_problem, source_cargo_problem) = match read(&source) {
            Ok(text) => {
                if write && config::format_of(source_name) == Some("cargo") {
                    repo_rules::guard_cargo_write(&root, source_name, &text)?;
                }
                let cargo_problem = automatic
                    .then(|| repo_rules::cargo_problem(&root, source_name, &text))
                    .flatten();
                let problem = (automatic && cargo_problem.is_none())
                    .then(|| metadata_problem(source_name, &text, false))
                    .flatten();
                (text, problem, cargo_problem)
            }
            Err(error) if write && config::format_of(source_name) == Some("cargo") => {
                return Err(format!("{source_name}: {error}; use the Python writer"));
            }
            Err(error) if automatic => (String::new(), Some(unreadable(source_name, error)), None),
            Err(error) => return Err(error),
        };
        let source_readable = source_problem.is_none() && source_cargo_problem.is_none();
        let mut cargo_problems: Vec<_> = source_cargo_problem
            .into_iter()
            .map(|problem| (source_name, problem))
            .collect();
        let dataset = repo_rules::dataset_path(&root, &config)?;
        let all_targets = options.targets.is_empty();
        let (mut targets, skipped_manifests) = if all_targets {
            repo_rules::discover_with_skips(&root, &config)?
        } else {
            (options.targets, Vec::new())
        };
        let add_absence_notes = !write
            && automatic
            && all_targets
            && default_source
            && source_readable
            && dataset.is_none()
            && repo_rules::is_default_citation_pair(&root, &config, &targets);
        let mut absence_target = None;
        let mut gaps = if automatic && all_targets && !options.diff {
            targets.sort_by(|left, right| {
                let order = |path: &str| {
                    if dataset.as_deref() == Some(path) {
                        config::metadata_order("codemeta.json").0
                    } else {
                        config::metadata_order(path).0
                    }
                };
                order(left).cmp(&order(right)).then(left.cmp(right))
            });
            GapCheck::new(&root, source_name, &source_text, &config)
        } else {
            None
        };
        let mut seen = std::collections::HashSet::new();
        let mut reports: Vec<_> = source_problem.into_iter().collect();
        if automatic
            && !write
            && !source_readable
            && config::format_of(source_name) == Some("quarto")
        {
            reports.push(repo_rules::quarto_source_notes(source_name));
        }
        if automatic && !write {
            reports.extend(skipped_manifests);
        }
        let mut changes = Vec::new();
        let mut export_inputs =
            (automatic && source_readable && all_targets && !config.exports.is_empty())
                .then(|| repo_rules::ExportInputs::new(&root, source_name, &source_text));
        let mut fixed = 0;
        let mut checked_files = 1;
        if automatic && source_readable && config::format_of(source_name) == Some("codemeta") {
            reports.push(repo_rules::codemeta_findings(
                source_name,
                &source_text,
                &config.ignore,
                !write,
            ));
        }
        if automatic && source_readable && config::format_of(source_name) == Some("r-description") {
            reports.push(repo_rules::description_notices(
                source_name,
                &source_text,
                &config.ignore,
            ));
        }
        if automatic
            && source_readable
            && !options.diff
            && let Some(report) =
                repo_rules::release_finding(&root, source_name, &source_text, &config.ignore)
        {
            reports.push(report);
        }
        for name in &targets {
            let is_dataset = dataset.as_deref() == Some(name);
            let place_target = |report, text| {
                if write {
                    repo_rules::place_cff(report, text)
                } else {
                    repo_rules::place_check_target(report, text, is_dataset)
                }
            };
            if automatic && !is_dataset && !repo_rules::native_readable(name) {
                if let Some(inputs) = &mut export_inputs
                    && root.join(name).exists()
                {
                    inputs.observe(name, None, is_dataset);
                }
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
            let target_format = config::format_of(name);
            let guarded_write = write
                && (target_format == Some("cargo")
                    || (target_format == Some("quarto")
                        && config
                            .write_manifests
                            .iter()
                            .any(|term| matches!(term.as_str(), "author" | "version"))));
            let path = match local_file(&root, name) {
                Ok(path) => path,
                Err(error) if guarded_write && root.join(name).exists() => {
                    return Err(format!("{name}: {error}; use the Python writer"));
                }
                Err(_) if automatic && !root.join(name).exists() => {
                    let allowed = !config.ignore.iter().any(|rule| rule == "file-missing");
                    if is_dataset
                        && write
                        && source_readable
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
                        let destination = config::resolve_within(&root, name).ok_or_else(|| {
                            format!("{name}: expected a destination inside the repository")
                        })?;
                        changes.push(Change {
                            name: name.clone(),
                            output_name: output_name(&root, &destination)?,
                            path: destination,
                            original: None,
                            replacement: generated.text,
                            export: false,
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
            if (write || !automatic || !all_targets)
                && (source == path || !seen.insert(path.clone()))
            {
                return Err(format!(
                    "{name}: each target must be separate from the source and other targets"
                ));
            }
            checked_files += 1;
            let original = match read(&path) {
                Ok(text) => text,
                Err(error) if guarded_write => {
                    return Err(format!("{name}: {error}; use the Python writer"));
                }
                Err(error) if automatic => {
                    if let Some(inputs) = &mut export_inputs {
                        inputs.observe(name, None, is_dataset);
                    }
                    reports.push(unreadable(name, error));
                    continue;
                }
                Err(error) => return Err(error),
            };
            if write && target_format == Some("cargo") {
                repo_rules::guard_cargo_write(&root, name, &original)?;
            }
            if automatic && let Some(problem) = repo_rules::cargo_problem(&root, name, &original) {
                cargo_problems.push((name.as_str(), problem));
                if let Some(inputs) = &mut export_inputs {
                    inputs.observe(name, None, is_dataset);
                }
                continue;
            }
            if !source_readable {
                if let Some(report) = metadata_problem(name, &original, is_dataset) {
                    reports.push(report);
                } else if let Some(gaps) = &mut gaps {
                    reports.push(place_target(
                        gaps.observe(&root, name, &original, is_dataset),
                        &original,
                    ));
                }
                continue;
            }
            let rules = SyncRules {
                root: Some(&root),
                dataset: is_dataset,
                dataset_license: config.dataset_license.as_deref(),
                codemeta_version: config.codemeta_version.as_deref(),
                fill: config.fill_missing.get(name).map_or(&[], Vec::as_slice),
                ignore: &config.ignore,
                manifest_write_terms: Some(&config.write_manifests),
                keywords_case_sensitive: config.keywords_case_sensitive,
                keywords_ignore_separators: config.keywords_ignore_separators,
            };
            let plan = match plan_repo_sync(
                source_name,
                &source_text,
                name,
                &original,
                &options.terms,
                write,
                &rules,
            ) {
                Ok(plan) => plan,
                Err(error) => {
                    if guarded_write {
                        return Err(if error.contains("Python writer") {
                            error
                        } else {
                            format!("{name}: {error}; use the Python writer")
                        });
                    }
                    if automatic && let Some(report) = metadata_problem(name, &original, is_dataset)
                    {
                        if let Some(inputs) = &mut export_inputs {
                            inputs.observe(name, None, is_dataset);
                        }
                        reports.push(report);
                        continue;
                    }
                    return Err(error);
                }
            };
            let comparison_text = if write && !options.diff {
                plan.replacement.as_deref().unwrap_or(&original)
            } else {
                &original
            };
            if let Some(inputs) = &mut export_inputs {
                inputs.observe(
                    name,
                    Some(plan.replacement.as_deref().unwrap_or(&original)),
                    is_dataset,
                );
            }
            if let Some(gaps) = &mut gaps {
                reports.push(place_target(
                    gaps.observe(&root, name, comparison_text, is_dataset),
                    comparison_text,
                ));
            }
            if automatic && (is_dataset || config::format_of(name) == Some("codemeta")) {
                reports.push(repo_rules::codemeta_findings(
                    name,
                    comparison_text,
                    &config.ignore,
                    !write,
                ));
            }
            if automatic && config::format_of(name) == Some("r-description") {
                reports.push(repo_rules::description_notices(
                    name,
                    comparison_text,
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
                    repo_rules::place_cff(plan.report, &original)
                } else {
                    repo_rules::place_cff(verified.report, &replacement)
                });
                changes.push(Change {
                    name: name.clone(),
                    output_name: output_name(&root, &path)?,
                    path,
                    original: Some(original),
                    replacement,
                    export: false,
                });
            } else {
                reports.push(place_target(plan.report, &original));
                if add_absence_notes {
                    absence_target = Some(original);
                }
            }
        }
        for (name, terms) in &config.required_fields {
            if cargo_problems.iter().any(|(path, _)| path == name) {
                continue;
            }
            let is_dataset = dataset.as_deref() == Some(name);
            // Python only places findings on files it discovered for the check.
            let place = !write && (name == source_name || targets.contains(name));
            let selection = |text| {
                let report = repo_rules::select_required(
                    &root,
                    name,
                    text,
                    is_dataset,
                    terms,
                    &config.ignore,
                    !write,
                );
                if place && let Some(text) = text {
                    repo_rules::place_check_target(report, text, is_dataset)
                } else {
                    report
                }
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
        if automatic && source_readable && !config.exports.is_empty() {
            if let Some(inputs) = &mut export_inputs {
                inputs.sort_peers();
            }
            for name in &config.exports {
                let Some(plan) =
                    repo_rules::plan_export(&root, name, export_inputs.as_ref(), &config)
                else {
                    continue;
                };
                if write && let Some((original, replacement)) = plan.replacement {
                    changes.push(Change {
                        name: name.clone(),
                        output_name: name.clone(),
                        path: root.join(name),
                        original,
                        replacement,
                        export: true,
                    });
                    fixed += 1;
                    continue;
                }
                if !options.diff {
                    reports.push(plan.finding);
                }
            }
        }
        if automatic {
            changes.sort_by(|left, right| left.name.cmp(&right.name));
        }
        reports.extend(cargo_problems.iter().map(|(_, problem)| problem.report()));
        for report in &mut reports {
            repo_rules::apply_ignore(report, &config.ignore);
            if automatic && write && !options.diff {
                repo_rules::write_advice(report, &config);
            }
        }
        let failed = reports.iter().any(|report| report.exit_code() != 0);
        let mut report = json_report(reports);
        report["summary"]["files"] = checked_files.into();
        if let Some(target) = absence_target {
            let _ = citesync_rust::named_repo::add_check_absence_notes(
                &mut report,
                &source_text,
                &target,
            );
        }
        if automatic {
            report["native_scope"] = serde_json::json!({
                "comparison_terms": citesync_rust::sync::supported_terms(),
                "export_freshness": "supported citation formats from software citation files and supported manifests with printable metadata",
                "fallback_comparison_terms": GAP_TERMS,
                "not_covered": [
                    "other metadata readers", "export freshness from unsupported metadata inputs",
                    "Quarto author writes and versions outside the safe scalar layout",
                    "custom Maven licence writes", "writes through cross-file Cargo inheritance",
                    "DESCRIPTION repository URLs and R author changes without matching ORCIDs and positions",
                    "other manifest author writes", "other author and dataset fields"
                ]
            });
        }
        if write && !options.diff {
            replace_all(&root, &changes).map_err(|e| format!("cannot save citation files: {e}"))?;
            report["written_files"] = serde_json::json!(
                changes
                    .iter()
                    .map(|change| &change.output_name)
                    .collect::<Vec<_>>()
            );
            report["fixed"] = fixed.into();
        }
        let status = u8::from(if options.diff {
            !changes.is_empty()
                || report["findings"].as_array().is_some_and(|findings| {
                    findings
                        .iter()
                        .any(|finding| finding["rule"] == "unreadable")
                })
        } else {
            failed
        });
        Ok((status, report, changes))
    };
    let (status, report, changes) = match operation() {
        Ok(value) => value,
        Err(message) if options.json && !options.diff => {
            return super::surface_cli::error(stdout, &message, None, 3);
        }
        Err(message) => {
            let _ = writeln!(io::stderr(), "citesync-rust: {message}");
            return Ok(3);
        }
    };
    if options.diff {
        if let Some(findings) = report["findings"].as_array() {
            for finding in findings
                .iter()
                .filter(|finding| finding["rule"] == "unreadable")
            {
                if let (Some(file), Some(message)) =
                    (finding["file"].as_str(), finding["message"].as_str())
                {
                    let location = match (finding["line"].as_u64(), finding["column"].as_u64()) {
                        (Some(line), Some(column)) => format!("{file}:{line}:{column}"),
                        _ => file.into(),
                    };
                    let _ = writeln!(io::stderr(), "{location}: error[unreadable] {message}");
                }
            }
        }
        for change in changes {
            let left = change.original.as_ref().map_or_else(
                || "/dev/null".into(),
                |_| patch_name("a", &change.output_name),
            );
            let right = patch_name("b", &change.output_name);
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
    output_name: String,
    path: PathBuf,
    original: Option<String>,
    replacement: String,
    export: bool,
}

fn metadata_problem<'a>(
    file: &'a str,
    text: &str,
    dataset: bool,
) -> Option<citesync_rust::Report<'a>> {
    let name = if dataset {
        "dataset.codemeta.json"
    } else {
        file
    };
    let error = validate_repo_source(name, text).err()?;
    if citesync_rust::config::format_of(file) == Some("cff-1.2.0") {
        let report = citesync_rust::lint(file, text.as_bytes());
        if report.exit_code() != 0 {
            return Some(report);
        }
    }
    Some(
        repo_rules::malformed_json_target(file, text, dataset)
            .or_else(|| repo_rules::julia_problem(file, text))
            .or_else(|| repo_rules::maven_problem(file, text))
            .or_else(|| repo_rules::quarto_problem(file, text))
            .unwrap_or_else(|| unreadable(file, error)),
    )
}

fn output_name(root: &Path, path: &Path) -> Result<String, String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "target must stay in the repository")?;
    let name = relative.to_str().ok_or("expected a UTF-8 target path")?;
    Ok(if cfg!(windows) {
        name.replace('\\', "/")
    } else {
        name.to_owned()
    })
}

fn patch_name(prefix: &str, path: &str) -> String {
    use std::fmt::Write as _;
    let name = format!("{prefix}/{path}");
    if citesync_rust::lint_output::printable(&name, false) == name
        && !name.chars().any(|ch| ch != ' ' && ch.is_whitespace())
        && !name.contains(['"', '\\'])
    {
        return name;
    }
    let mut quoted = String::from("\"");
    for byte in name.bytes() {
        match byte {
            b'"' | b'\\' => {
                quoted.push('\\');
                quoted.push(char::from(byte));
            }
            32..=126 => quoted.push(char::from(byte)),
            _ => {
                let _ = write!(quoted, "\\{byte:03o}");
            }
        }
    }
    quoted.push('"');
    quoted
}

struct Options<'a> {
    root: Option<PathBuf>,
    source: Option<String>,
    targets: Vec<String>,
    terms: Vec<&'a str>,
    diff: bool,
    json: bool,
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
        let (mut diff, mut json) = (false, false);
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
                "--format" if args.next()? == "json" => json = true,
                "--json" => json = true,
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
            json,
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

pub(super) fn replace_candidate_target(
    root: &Path,
    name: &str,
    original: &str,
    replacement: &str,
) -> io::Result<()> {
    let path = root.join(name);
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(io::Error::other("candidate target must be a regular file"));
    }
    replace_all(
        &root.canonicalize()?,
        &[Change {
            path,
            name: name.into(),
            output_name: name.into(),
            original: Some(original.into()),
            replacement: replacement.into(),
            export: false,
        }],
    )
}

fn replace_all(root: &Path, changes: &[Change]) -> io::Result<()> {
    let mut staged = Vec::new();
    for change in changes {
        let path = &change.path;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("target has no parent directory"))?;
        if change.export && !repo_rules::writable_export(root, &change.name) {
            return Err(io::Error::other("export destination is no longer writable"));
        }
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
        if change.export && !repo_rules::writable_export(root, &change.name) {
            return Err(io::Error::other("export destination is no longer writable"));
        }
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
