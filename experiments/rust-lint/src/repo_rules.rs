use crate::{Report, config, crosswalk, finding, lint, unreadable};
use serde_json::{Map, Value};
use std::path::Path;
use yaml_edit::YamlNode;

const CITATIONS: &[&str] = &["CITATION.cff", "codemeta.json", ".zenodo.json"];

/// No other input should affect terms present in the default CFF/CodeMeta check.
pub fn is_default_citation_pair(root: &Path, config: &config::Config, targets: &[String]) -> bool {
    config.origin == "defaults"
        && config.source == "CITATION.cff"
        && targets == ["codemeta.json"]
        // Native discovery may already have skipped an unreleased manifest.
        && !config::default_comparable_files()
            .iter()
            .any(|name| root.join(name).is_file())
}

pub fn discover(root: &Path, config: &config::Config) -> Result<Vec<String>, String> {
    discover_with_skips(root, config).map(|(paths, _)| paths)
}

/// Discover configured inputs and record root manifests that aren't released.
pub fn discover_with_skips(
    root: &Path,
    config: &config::Config,
) -> Result<(Vec<String>, Vec<Report<'static>>), String> {
    let mut skipped = Vec::new();
    let mut paths = config.files.clone().unwrap_or_else(|| {
        CITATIONS
            .iter()
            .filter(|name| root.join(name).is_file())
            .map(|name| (*name).into())
            .collect()
    });
    let manifests = if let Some(paths) = &config.manifests {
        for name in paths {
            if !root.join(name).is_file() {
                return Err(format!("{name}: listed under manifests but missing"));
            }
        }
        paths.clone()
    } else {
        config::default_comparable_files()
            .iter()
            .filter(|name| root.join(name).is_file())
            .filter(|name| {
                if name.as_str() != config.source
                    && let Some(message) = unreleased_reason(root, name)
                {
                    skipped.push(report(
                        name,
                        "manifest-skipped",
                        None,
                        message,
                        &config.ignore,
                    ));
                    false
                } else {
                    true
                }
            })
            .cloned()
            .collect()
    };
    paths.extend(manifests);
    if let Some(dataset) = dataset_path(root, config)? {
        paths.push(dataset);
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|name| name != &config.source && seen.insert(name.clone()));
    Ok((paths, skipped))
}

pub fn dataset_path(root: &Path, config: &config::Config) -> Result<Option<String>, String> {
    let path = config.dataset_codemeta.clone().or_else(|| {
        root.join("dataset.codemeta.json")
            .is_file()
            .then(|| "dataset.codemeta.json".into())
    });
    if let Some(path) = &path {
        if !config::inside(root, path) {
            return Err(format!(
                "dataset-codemeta {path:?} resolves outside the repository"
            ));
        }
        let target = root.join(path).canonicalize().ok();
        for other in std::iter::once(config.source.as_str())
            .chain(CITATIONS.iter().copied())
            .chain(config::comparable_files().iter().map(String::as_str))
            .chain(config.files.iter().flatten().map(String::as_str))
            .chain(config.manifests.iter().flatten().map(String::as_str))
            .chain(config.exports.iter().map(String::as_str))
        {
            if path == other || target.is_some() && root.join(other).canonicalize().ok() == target {
                return Err(format!(
                    "dataset-codemeta {path:?} and {other:?} resolve to the same file"
                ));
            }
        }
    }
    Ok(path)
}

pub fn native_readable(path: &str) -> bool {
    matches!(
        config::format_of(path),
        Some(
            "cff-1.2.0"
                | "codemeta"
                | "zenodo"
                | "pep621"
                | "cargo"
                | "npm"
                | "typst"
                | "quarto"
                | "composer"
                | "pkg-info"
                | "julia"
                | "r-description"
                | "maven"
        )
    )
}

pub fn missing_configured<'a>(path: &'a str, dataset: bool, ignore: &[String]) -> Report<'a> {
    report(
        path,
        "file-missing",
        None,
        if dataset {
            "set by dataset-codemeta"
        } else {
            "listed under files"
        },
        ignore,
    )
}

pub fn skipped<'a>(path: &'a str, message: &str, ignore: &[String]) -> Report<'a> {
    report(path, "not-checked", None, message, ignore)
}

/// A differing export, possibly with an edit that the caller can preview or persist.
pub struct ExportPlan<'a> {
    pub finding: Report<'a>,
    pub replacement: Option<(Option<String>, String)>,
}

/// Snapshot the software records being checked or written. An unknown record might
/// hold the value for a gap, so do not regenerate an export from a partial set.
type ExportDocument<'a> = (&'a str, &'static str, Value);

pub struct ExportInputs<'a>(Result<Vec<ExportDocument<'a>>, &'a str>, &'a Path);

const EXPORT_INPUTS: &str =
    "native export requires supported software records with printable metadata";

impl<'a> ExportInputs<'a> {
    pub fn new(root: &'a Path, path: &'a str, text: &str) -> Self {
        Self(
            export_input(root, path, text)
                .map(|doc| vec![doc])
                .ok_or(path),
            root,
        )
    }

    pub fn observe(&mut self, path: &'a str, text: Option<&str>, dataset: bool) {
        if dataset || matches!(config::format_of(path), Some("ro-crate" | "croissant")) {
            return;
        }
        if let Ok(inputs) = &mut self.0 {
            if let Some(doc) = text.and_then(|text| export_input(self.1, path, text)) {
                inputs.push(doc);
            } else {
                self.0 = Err(path);
            }
        }
    }

    pub fn sort_peers(&mut self) {
        if let Ok(inputs) = &mut self.0
            && let Some((_, peers)) = inputs.split_first_mut()
        {
            peers.sort_by_key(|(path, _, _)| config::metadata_order(path));
        }
    }

    pub fn render(&self, format: &str) -> Result<crate::citation_export::CitationExport, String> {
        let docs = self
            .0
            .as_ref()
            .map_err(|path| format!("{path}: {EXPORT_INPUTS}"))?;
        crate::citation_export::render_merged(
            docs.iter().map(|(_, format, data)| (*format, data)),
            format,
        )
    }
}

fn export_input<'a>(
    root: &Path,
    path: &'a str,
    text: &str,
) -> Option<(&'a str, &'static str, Value)> {
    let format = config::format_of(path)?;
    if text.len() > crate::MAX_BYTES
        || !(matches!(format, "codemeta" | "cff-1.2.0" | "zenodo")
            || crate::citation_export::supports_manifest(format))
    {
        return None;
    }
    let mut data = parse_required(format, text).ok()?;
    if format == "cargo" {
        cargo_data(&mut data, root, path).ok()?;
    }
    crate::citation_export::adapt_manifest(&mut data, format).ok()?;
    if format == "codemeta" {
        let object = data.as_object()?;
        if !matches!(
            crate::dataset::version(object),
            Some("2.0" | "3.0" | "3.1" | "4.0")
        ) || crate::dataset::is_dataset(object)
        {
            return None;
        }
    }
    crate::citation_export::printable_export_metadata(&data).then_some((path, format, data))
}

/// Check lexical components without following links in the destination or its parents.
pub fn writable_export(root: &Path, path: &str) -> bool {
    let mut parts = Path::new(path).components().peekable();
    let mut parent = root.to_path_buf();
    while let Some(part) = parts.next() {
        let std::path::Component::Normal(name) = part else {
            return false;
        };
        parent.push(name);
        match std::fs::symlink_metadata(&parent) {
            Ok(meta) if parts.peek().is_some() && meta.is_dir() => {}
            Ok(meta) if parts.peek().is_none() && meta.is_file() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return false,
        }
    }
    true
}

pub fn plan_export<'a>(
    root: &Path,
    name: &'a str,
    source: Option<&ExportInputs<'_>>,
    config: &config::Config,
) -> Option<ExportPlan<'a>> {
    if config.ignore.iter().any(|rule| rule == "export-stale") {
        return None;
    }
    let finding = |rule, message: &str, replacement| ExportPlan {
        finding: report(name, rule, None, message, &config.ignore),
        replacement,
    };
    let Some(source) = source.filter(|input| input.0.is_ok()) else {
        return Some(finding("not-checked", EXPORT_INPUTS, None));
    };
    let format = config::configured_export_format(name)?;
    if !crate::citation_export::supports_format(format) {
        return Some(finding(
            "not-checked",
            "no native citation renderer for this export format",
            None,
        ));
    }
    if !writable_export(root, name)
        || config.exports.iter().any(|other| {
            other != name
                && (Path::new(name).starts_with(other) || Path::new(other).starts_with(name))
        })
    {
        return Some(finding(
            "export-stale",
            "can't be written: a link, a folder, or under a file",
            None,
        ));
    }
    let expected = match source.render(format) {
        Ok(rendered) => rendered.text,
        Err(error) => {
            let error = error
                .strip_suffix(", which a citation needs")
                .unwrap_or(&error);
            return Some(finding(
                "export-stale",
                &format!("can't be made: {error}"),
                None,
            ));
        }
    };
    let path = root.join(name);
    let original = match std::fs::symlink_metadata(&path) {
        Ok(_) => match read_small(&path) {
            Some(original) => Some(original),
            None => {
                return Some(finding(
                    "export-stale",
                    "can't be written: existing export is not readable UTF-8 below 1 MB",
                    None,
                ));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => {
            return Some(finding(
                "export-stale",
                "can't be written: existing export is not readable",
                None,
            ));
        }
    };
    let message = match &original {
        Some(text) if text.replace("\r\n", "\n") == expected => return None,
        Some(_) => "differs from what the source gives",
        None => "missing",
    };
    Some(finding("export-stale", message, Some((original, expected))))
}

pub fn skipped_term<'a>(
    path: &'a str,
    term: String,
    message: &str,
    ignore: &[String],
) -> Report<'a> {
    report(path, "not-checked", Some(term), message, ignore)
}

fn report<'a>(
    file: &'a str,
    rule: &'static str,
    term: Option<String>,
    message: &str,
    ignore: &[String],
) -> Report<'a> {
    let findings = if ignore.iter().any(|value| value == rule) {
        vec![]
    } else {
        vec![finding(file, term, rule, message.into())]
    };
    Report { file, findings }
}

pub fn select_required<'a>(
    root: &Path,
    file: &'a str,
    text: Option<&str>,
    codemeta: bool,
    terms: &[String],
    ignore: &[String],
    checking: bool,
) -> Report<'a> {
    let mut report = Report {
        file,
        findings: vec![],
    };
    if ignore.iter().any(|name| name == "required-field-missing") {
        return report;
    }
    let fmt = if codemeta {
        Some("codemeta")
    } else {
        config::format_of(file)
    };
    let check_codemeta = checking && fmt == Some("codemeta");
    let data = if let Some(text) = text {
        let Some(fmt) = fmt else {
            return unreadable(file, "no native metadata reader for the required fields");
        };
        let parsed = if fmt == "cff-1.2.0" {
            parse_cff_data(text, true)
        } else {
            parse_required(fmt, text)
        };
        match parsed {
            Ok(data) => {
                if check_codemeta
                    && let Err(message) = crate::sync::validate_repo_source("codemeta.json", text)
                {
                    return unreadable(file, message);
                }
                match required_data(data, fmt, root, file) {
                    Ok(data) => Some(data),
                    Err(message) => return unreadable(file, message),
                }
            }
            Err(message) => {
                return julia_problem(file, text)
                    .or_else(|| maven_problem(file, text))
                    .or_else(|| quarto_problem(file, text))
                    .unwrap_or_else(|| unreadable(file, message));
            }
        }
    } else {
        None
    };
    for term in terms {
        let message = if let Some(data) = &data {
            let Some(fmt) = fmt else { continue };
            let Ok(path) = crosswalk::path(fmt, term) else {
                continue;
            };
            if required_present(data, fmt, term, path) {
                continue;
            }
            "required value is missing or empty"
        } else {
            "required file is missing"
        };
        report.findings.push(finding(
            file,
            Some(term.clone()),
            "required-field-missing",
            message.into(),
        ));
    }
    report
}

pub fn julia_problem<'a>(file: &'a str, text: &str) -> Option<Report<'a>> {
    (config::format_of(file) == Some("julia"))
        .then(|| {
            crate::julia::parse(text)
                .err()
                .map(|error| error.report(file, text))
        })
        .flatten()
}

pub fn description_notices<'a>(file: &'a str, text: &str, ignore: &[String]) -> Report<'a> {
    let mut report = crate::r_description::lint(file, text);
    report.findings.retain(|finding| {
        finding.rule == "metadata-omitted" && !ignore.iter().any(|rule| rule == finding.rule)
    });
    report
}
#[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
pub fn maven_problem<'a>(file: &'a str, text: &str) -> Option<Report<'a>> {
    (config::format_of(file) == Some("maven"))
        .then(|| {
            crate::maven::parse(text)
                .err()
                .map(|error| error.report(file))
        })
        .flatten()
}

pub fn quarto_source_notes(file: &str) -> Report<'_> {
    Report {
        file,
        findings: ["version", "author"]
            .into_iter()
            .filter(|term| crosswalk::path("quarto", term).is_ok())
            .map(|term| {
                finding(
                    file,
                    Some(term.into()),
                    "not-checked",
                    "not compared with the source: it can't be read".into(),
                )
            })
            .collect(),
    }
}

pub fn quarto_problem<'a>(file: &'a str, text: &str) -> Option<Report<'a>> {
    (config::format_of(file) == Some("quarto"))
        .then(|| crate::quarto::parse(file, text).err())
        .flatten()
}

pub fn cargo_problem(
    root: &Path,
    file: &str,
    text: &str,
) -> Option<crate::manifest_edit::CargoProblem> {
    (config::format_of(file) == Some("cargo"))
        .then(|| crate::manifest_edit::cargo_problem(root, file, text))
        .flatten()
}

pub fn guard_cargo_write(root: &Path, file: &str, text: &str) -> Result<(), String> {
    let manifest = crate::manifest_edit::Manifest::parse_at("cargo", text, Some((root, file)))
        .map_err(|error| format!("{file}: {error}; use the Python writer"))?;
    if manifest.depends_on_workspace() {
        return Err("cross-file Cargo workspace inheritance needs the Python writer".into());
    }
    Ok(())
}

/// Keep a malformed target in the report while other files remain eligible for sync.
pub fn malformed_json_target<'a>(file: &'a str, text: &str, dataset: bool) -> Option<Report<'a>> {
    if !dataset
        && !matches!(
            config::format_of(file),
            Some("codemeta" | "zenodo" | "npm" | "composer")
        )
    {
        return None;
    }
    if text.starts_with('\u{feff}') {
        return Some(unreadable(
            file,
            "starts with a byte order mark: save it as UTF-8 without one",
        ));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(value) if value.is_object() => None,
        Ok(_) => Some(unreadable(file, "the top level is not a mapping")),
        Err(error) => Some(crate::syntax::report(file, text, &error)),
    }
}

/// Report a release tag newer than the source version. This is a check, never an edit.
pub fn release_finding<'a>(
    root: &Path,
    file: &'a str,
    text: &str,
    ignore: &[String],
) -> Option<Report<'a>> {
    use pep440_rs::Version;

    if ignore.iter().any(|rule| rule == "version-behind-tag") {
        return None;
    }
    let git = git_metadata_dir(root)?;
    let fmt = config::format_of(file)?;
    let mut data = parse_required(fmt, text).ok()?;
    if fmt == "cargo" {
        cargo_data(&mut data, root, file).ok()?;
    }
    let path = crosswalk::path(fmt, "version").ok()?;
    let values = crosswalk::resolve(&data, path).ok()?;
    let version = values.first()?.as_str()?.trim();
    let mut newest = version.parse::<Version>().ok()?;
    let mut newest_tag = None;
    let mut consider = |tag: &str| {
        if let Ok(parsed) = tag.parse::<Version>()
            && parsed > newest
        {
            newest = parsed;
            newest_tag = Some(tag.to_owned());
        }
    };
    let refs = git.join("refs/tags");
    let mut directories = vec![refs.clone()];
    while let Some(directory) = directories.pop() {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|typ| typ.is_dir()) {
                directories.push(entry.path());
            } else if entry.path().is_file()
                && let Ok(relative) = entry.path().strip_prefix(&refs)
                && let Some(tag) = relative.to_str()
            {
                consider(tag);
            }
        }
    }
    use std::io::BufRead as _;
    if let Ok(file) = std::fs::File::open(git.join("packed-refs")) {
        for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
            if let Some((_, name)) = line.split_once(' ')
                && let Some(tag) = name.strip_prefix("refs/tags/")
            {
                consider(tag);
            }
        }
    }
    let newest_tag = newest_tag?;
    let report = report(
        file,
        "version-behind-tag",
        Some("version".into()),
        &format!("{version}, the newest tag is {newest_tag}"),
        ignore,
    );
    Some(if fmt == "quarto" {
        place_check_target(report, text, false)
    } else {
        place_cff(report, text)
    })
}

/// Place repository findings at the first key held by a mapped CFF path.
pub fn place_cff<'a>(report: Report<'a>, text: &str) -> Report<'a> {
    let fmt = "cff-1.2.0";
    if config::format_of(report.file) != Some(fmt) {
        return report;
    }
    place_yaml_keys(report, text, fmt)
}

fn place_yaml_keys<'a>(mut report: Report<'a>, text: &str, fmt: &str) -> Report<'a> {
    if !report
        .findings
        .iter()
        .any(|finding| finding.term.is_some() && finding.line.is_none())
    {
        return report;
    }
    let Ok(document) = crate::writer::parse_cff(text) else {
        return report;
    };
    let Some(mapping) = document.as_mapping() else {
        return report;
    };
    for finding in &mut report.findings {
        let Some(term) = &finding.term else { continue };
        if finding.line.is_some() {
            continue;
        }
        let steps = crosswalk::path(fmt, term)
            .unwrap_or(term)
            .split(" | ")
            .filter_map(|path| path.split(['.', '[']).next());
        let Some(offset) = steps
            .filter_map(|step| mapping.entries().find(|entry| entry.key_matches(step)))
            .filter_map(|entry| Some(entry.key_node()?.as_scalar()?.byte_range().start as usize))
            .next()
        else {
            continue;
        };
        let Some(prefix) = text.get(..offset) else {
            continue;
        };
        finding.line = Some(prefix.bytes().filter(|byte| *byte == b'\n').count() + 1);
        finding.column = Some(prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1);
    }
    report
}

/// Place native check findings on mapped target keys without changing write previews.
pub fn place_check_target<'a>(report: Report<'a>, text: &str, dataset: bool) -> Report<'a> {
    let Some(format) = (if dataset {
        Some("codemeta")
    } else {
        config::format_of(report.file)
    }) else {
        return report;
    };
    match format {
        "cff-1.2.0" => place_cff(report, text),
        "r-description" => place_yaml_keys(report, text, format),
        "quarto" => place_quarto_check(report, text),
        "codemeta" | "zenodo" | "npm" | "composer" => place_json_check(report, text, format, false),
        "pep621" | "cargo" | "typst" | "julia" => place_toml_check(report, text, format),
        "maven" => place_maven_check(report, text),
        _ => report,
    }
}

fn place_quarto_check<'a>(mut report: Report<'a>, text: &str) -> Report<'a> {
    if !report
        .findings
        .iter()
        .any(|finding| finding.term.is_some() && finding.line.is_none())
    {
        return report;
    }
    let Ok((_, positions)) = crate::quarto::read(report.file, text) else {
        return report;
    };
    for finding in report
        .findings
        .iter_mut()
        .filter(|finding| finding.line.is_none())
    {
        if let Some((line, column)) = finding.term.as_deref().and_then(|term| positions.get(term)) {
            finding.line = Some(*line);
            finding.column = Some(*column);
        }
    }
    report
}

fn place_maven_check<'a>(mut report: Report<'a>, text: &str) -> Report<'a> {
    if !report
        .findings
        .iter()
        .any(|finding| finding.term.is_some() && finding.line.is_none())
    {
        return report;
    }
    let normalized = text
        .contains('\r')
        .then(|| text.replace("\r\n", "\n").replace('\r', "\n"));
    let text = normalized.as_deref().unwrap_or(text);
    let Ok((_, offsets)) = crate::maven::project(text) else {
        return report;
    };
    for finding in report
        .findings
        .iter_mut()
        .filter(|finding| finding.line.is_none())
    {
        let Some(term) = finding.term.as_deref() else {
            continue;
        };
        let paths = key_paths("maven", term);
        let offset = find_key(&paths, |path| offsets.get(path).copied());
        place_offset(finding, text, offset);
    }
    report
}

fn place_json_check<'a>(
    mut report: Report<'a>,
    text: &str,
    format: &str,
    lint_terms: bool,
) -> Report<'a> {
    let candidate = |finding: &crate::Finding<'_>| {
        finding.line.is_none()
            && finding.file == report.file
            && finding.term.as_deref().is_some_and(|term| {
                !term.is_empty()
                    && (lint_terms
                        || crate::CATALOG.mismatch.contains_key(term)
                        || finding.rule == "required-field-missing")
            })
    };
    if !report.findings.iter().any(candidate) {
        return report;
    }
    // Python reads repository files with universal newlines before locating keys.
    let normalized = text
        .contains('\r')
        .then(|| text.replace("\r\n", "\n").replace('\r', "\n"));
    let text = normalized.as_deref().unwrap_or(text);
    let Some(offsets) = crate::writer::json_key_offsets(text) else {
        return report;
    };
    for finding in report
        .findings
        .iter_mut()
        .filter(|finding| candidate(finding))
    {
        let Some(term) = finding.term.as_deref() else {
            continue;
        };
        let paths = key_paths(format, term);
        let offset = find_key(&paths, |path| offsets.get_path(path).copied());
        place_offset(finding, text, offset);
    }
    report
}

fn place_toml_check<'a>(mut report: Report<'a>, text: &str, format: &str) -> Report<'a> {
    if !report
        .findings
        .iter()
        .any(|f| f.term.is_some() && f.line.is_none())
    {
        return report;
    }
    let Ok(document) = toml_edit::Document::parse(text) else {
        return report;
    };
    for finding in report.findings.iter_mut().filter(|f| f.line.is_none()) {
        let Some(term) = finding.term.as_deref() else {
            continue;
        };
        let paths = key_paths(format, term);
        let offset = find_key(&paths, |path| {
            let (key, parent) = path.split_last()?;
            let parent = parent
                .iter()
                .try_fold(document.as_table(), |table, key| table.get(key)?.as_table())?;
            let entry = parent.get(key).map(|item| (*key, item)).or_else(|| {
                parent
                    .iter()
                    .find(|(label, _)| url_label(label) == Some(*key))
            })?;
            parent.key(entry.0)?.span().map(|range| range.start)
        });
        place_offset(finding, text, offset);
    }
    report
}

fn key_paths<'a>(format: &str, term: &'a str) -> Vec<Vec<&'a str>> {
    let path = if crate::CATALOG.mismatch.contains_key(term) {
        let Ok(path) = crosswalk::path(format, term) else {
            return Vec::new();
        };
        path
    } else {
        // Lint terms name the JSON key or a dotted path into a person record.
        term
    };
    let mut paths: Vec<_> = path.split(" | ").map(codemeta_key_path).collect();
    if format == "cargo" {
        paths.extend(paths.clone().into_iter().map(|mut path| {
            path.insert(0, "workspace");
            path
        }));
    }
    paths
}

fn find_key(paths: &[Vec<&str>], offset: impl Fn(&[&str]) -> Option<usize>) -> Option<usize> {
    paths.iter().find_map(|path| offset(path)).or_else(|| {
        paths.iter().find_map(|path| {
            (1..path.len())
                .rev()
                .find_map(|depth| offset(&path[..depth]))
        })
    })
}

fn place_offset(finding: &mut crate::Finding<'_>, text: &str, offset: Option<usize>) {
    if let Some(prefix) = offset.and_then(|offset| text.get(..offset)) {
        finding.line = Some(prefix.bytes().filter(|byte| *byte == b'\n').count() + 1);
        finding.column = Some(prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1);
    }
}

fn codemeta_key_path(path: &str) -> Vec<&str> {
    let mut reversed = Vec::new();
    let mut end = path.len();
    let mut next_bracket = None;
    for (offset, ch) in path.char_indices().rev() {
        match ch {
            '[' | ']' => next_bracket = Some(ch),
            // A dot inside a mapped filter belongs to its value.
            '.' if next_bracket != Some(']') => {
                reversed.push(&path[offset + 1..end]);
                end = offset;
            }
            _ => {}
        }
    }
    reversed.push(&path[..end]);
    let mut keys = Vec::with_capacity(reversed.len());
    for step in reversed.into_iter().rev() {
        let key = step.split_once('[').map_or(step, |(key, _)| key);
        keys.push(key);
        if step.ends_with("[]") || (step.ends_with(']') && key != "@graph") {
            break;
        }
    }
    keys
}

fn git_metadata_dir(root: &Path) -> Option<std::path::PathBuf> {
    let path = root
        .ancestors()
        .map(|directory| directory.join(".git"))
        .find(|git| git.is_file() || git.join("HEAD").is_file())?;
    if !path.is_file() {
        return Some(path);
    }
    let reference = read_small(&path)?;
    let gitdir = path
        .parent()?
        .join(reference.strip_prefix("gitdir:")?.trim());
    if let Some(common) = read_small(&gitdir.join("commondir")) {
        return Some(gitdir.join(common.trim()));
    }
    Some(gitdir)
}

/// Repository ignores cover parse failures reported by readers as well as comparison rules.
pub fn apply_ignore(report: &mut Report<'_>, ignore: &[String]) {
    report
        .findings
        .retain(|finding| !ignore.iter().any(|rule| rule == finding.rule));
}

/// Explain what a repository write left for the caller to fix.
pub fn write_advice(report: &mut Report<'_>, config: &config::Config) {
    for finding in &mut report.findings {
        if finding.severity == "info" {
            continue;
        }
        if finding.rule == "export-stale" && finding.message.starts_with("can't be made") {
            finding
                .message
                .push_str(" (set the missing field in the source)");
            continue;
        }
        if finding.rule == "author-mismatch"
            && config::format_of(&config.source) == Some("r-description")
            && matches!(
                config::format_of(finding.file),
                Some("cff-1.2.0" | "codemeta")
            )
        {
            finding
                .message
                .push_str(" (use the Python writer for this author change)");
            continue;
        }
        finding.message.push_str(" (edit it by hand");
        if let Some(term) = &finding.term
            && config::manifest_files()
                .iter()
                .any(|name| Path::new(finding.file).ends_with(name))
            && !config.write_manifests.contains(term)
        {
            finding
                .message
                .push_str(&format!(", or add {term} to write-manifests"));
        }
        finding.message.push(')');
    }
}

pub fn codemeta_findings<'a>(
    file: &'a str,
    text: &str,
    ignore: &[String],
    checking: bool,
) -> Report<'a> {
    // Configured datasets can use any JSON filename. Use the same lint core and
    // reattach the actual repository path to each finding.
    let mut report = lint("codemeta.json", text.as_bytes());
    report.file = file;
    for finding in &mut report.findings {
        finding.file = file;
    }
    report
        .findings
        .retain(|finding| !ignore.iter().any(|rule| rule == finding.rule));
    if checking {
        place_json_check(report, text, "codemeta", true)
    } else {
        report
    }
}

fn read_small(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(crate::MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= crate::MAX_BYTES).then_some(text)
}

fn unreleased_reason(root: &Path, name: &str) -> Option<&'static str> {
    let format = config::format_of(name)?;
    if !matches!(format, "pep621" | "npm") || !config::inside(root, name) {
        return None;
    }
    let data = parse_required(format, &read_small(&root.join(name))?).ok()?;
    match format {
        "pep621" if data.get("build-system").is_none() => {
            Some("no [build-system], so it isn't a package")
        }
        "npm" if data.get("private").and_then(Value::as_bool) == Some(true) => {
            Some(r#""private": true, so it is never published"#)
        }
        _ => None,
    }
}

fn parse_required(fmt: &str, text: &str) -> Result<Value, String> {
    match fmt {
        "pkg-info" => crate::core_metadata::parse(text),
        "julia" => crate::julia::parse(text).map_err(|error| error.to_string()),
        "r-description" => crate::r_description::parse(text),
        "quarto" => crate::quarto::parse_values(text),
        "maven" => crate::maven::parse(text).map_err(|error| error.to_string()),
        "cff-1.2.0" => parse_cff_data(text, false),
        "pep621" | "cargo" | "typst" => {
            let data: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
            serde_json::to_value(data).map_err(|e| e.to_string())
        }
        "codemeta" | "zenodo" | "npm" | "composer" => {
            let data: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
            if !data.is_object() {
                return Err("the top level is not a mapping".into());
            }
            if fmt == "codemeta" && data.as_object().and_then(crate::dataset::version).is_none() {
                return Err("expected a CodeMeta context".into());
            }
            Ok(data)
        }
        _ => Err("no native metadata reader for the required fields".into()),
    }
}

pub(super) fn parse_cff_data(text: &str, lexical: bool) -> Result<Value, String> {
    let doc = crate::writer::parse_cff(text.strip_prefix('\u{feff}').unwrap_or(text))
        .map_err(|e| e.to_string())?;
    if doc.get_string("cff-version").as_deref() != Some("1.2.0") {
        return Err("expected CFF 1.2.0".into());
    }
    let map = doc.as_mapping().ok_or("expected a CFF mapping")?;
    Ok(Value::Object(yaml_map(map, lexical)))
}

fn yaml_map(map: yaml_edit::Mapping, lexical: bool) -> Map<String, Value> {
    map.iter()
        .filter_map(|(key, value)| Some((key.as_scalar()?.as_string(), yaml_value(value, lexical))))
        .collect()
}

fn yaml_value(node: YamlNode, lexical: bool) -> Value {
    if let Some(value) = node.as_scalar() {
        if value.is_null() {
            return Value::Null;
        }
        if !lexical && !value.is_quoted() && !value.is_block() {
            if let Some(flag) = value.as_bool() {
                return Value::Bool(flag);
            }
            if let Some(number) = value.as_i64() {
                return Value::from(number);
            }
            if let Some(number) = value.as_f64() {
                return Value::from(number);
            }
        }
        return Value::String(value.as_string());
    }
    if let Some(sequence) = node.as_sequence() {
        return Value::Array(
            sequence
                .values()
                .map(|value| yaml_value(value, lexical))
                .collect(),
        );
    }
    node.as_mapping()
        .cloned()
        .map(|map| yaml_map(map, lexical))
        .map_or(Value::Null, Value::Object)
}

fn required_data(mut data: Value, format: &str, root: &Path, file: &str) -> Result<Value, String> {
    match format {
        "pep621" => {
            if let Some(project) = data.get_mut("project").and_then(Value::as_object_mut) {
                let dynamic = project.get("dynamic").and_then(Value::as_array).cloned();
                for term in dynamic.iter().flatten().filter_map(Value::as_str) {
                    project.shift_remove(term);
                }
            }
        }
        "cargo" => cargo_data(&mut data, root, file)?,
        "npm" => {
            if let Some(repository) = crosswalk::path(format, "codeRepository")
                .ok()
                .and_then(|path| crosswalk::scalar_at_mut(&mut data, path))
                .filter(|value| value.is_object())
            {
                *repository = repository.get("url").cloned().unwrap_or(Value::Null);
            }
        }
        _ => {}
    }
    Ok(data)
}

fn cargo_data(data: &mut Value, root: &Path, file: &str) -> Result<(), String> {
    let table = crate::manifest_edit::cargo_package_table()?;
    let workspace = if let Some(local) = data.get("workspace") {
        Some(local.clone())
    } else {
        crate::manifest_edit::cargo_workspace(root, file)
            .map_err(|error| error.to_string())?
            .map(|parent| {
                parse_required("cargo", parent.raw()).map(|data| data.get("workspace").cloned())
            })
            .transpose()?
            .flatten()
    };
    let inherited = match &workspace {
        Some(workspace) if !workspace.is_object() => {
            return Err(format!("{file}: expected a Cargo workspace table"));
        }
        Some(workspace) => workspace.get(table),
        None => None,
    };
    if inherited.is_some_and(|package| !package.is_object())
        || data.get(table).is_some_and(|package| !package.is_object())
    {
        return Err(format!("{file}: expected a Cargo package table"));
    }
    if let Some(data) = data.as_object_mut() {
        if let Some(package) = data.get_mut(table).and_then(Value::as_object_mut) {
            package.retain(|name, value| {
                if value.get("workspace").and_then(Value::as_bool) != Some(true) {
                    return true;
                }
                if let Some(shared) = inherited.and_then(|data| data.get(name)) {
                    *value = shared.clone();
                    true
                } else {
                    false
                }
            });
        } else if let Some(inherited) = inherited {
            data.insert(table.into(), inherited.clone());
        }
    }
    Ok(())
}

fn required_present(data: &Value, format: &str, term: &str, path: &str) -> bool {
    use crate::citation_export::{doi, identifier, swhid};

    if matches!(term, "author" | "contributor") {
        return if format == "julia" && term == "author" {
            !crate::julia::authors(data).is_empty()
        } else {
            person_present(data, format, term, path)
        };
    }
    if format == "maven" && term == "license" {
        return crate::maven::licence(data, path).is_ok_and(|value| value.is_some());
    }
    let decode_value = |value: &Value| match term {
        "identifier" => identifier(Some(value), doi).is_some(),
        "swhid" => identifier(Some(value), swhid).is_some(),
        "codeRepository" => value
            .as_str()
            .is_some_and(|text| !crate::sync::repository_decode(text, format).is_empty()),
        "license" => {
            let text = |raw: &Value| {
                raw.as_str().is_some_and(|s| {
                    let s = s.trim();
                    !s.is_empty() && !s.starts_with('#')
                })
            };
            if let Some(values) = value.as_array() {
                values.iter().any(text)
            } else {
                text(value.get("text").unwrap_or(value))
            }
        }
        "keywords" if format == "codemeta" && value.is_string() => {
            value.as_str().is_some_and(|text| {
                text.split([',', '，', '、'])
                    .any(|word| !word.trim().is_empty())
            })
        }
        "keywords" => crate::items(value)
            .iter()
            .any(|value| value.as_str().is_some_and(|s| !s.trim().is_empty())),
        "datePublished" | "version" if value.is_number() => true,
        _ => value.as_str().is_some_and(|s| !s.trim().is_empty()),
    };
    let decoded = |value: &Value| {
        (format != "maven" || value.as_str().is_none_or(crate::maven::literal))
            && decode_value(value)
    };
    if path.contains(" + ") && !matches!(term, "name" | "description" | "keywords") {
        return crosswalk::resolve(data, path).is_ok_and(|values| values.into_iter().any(decoded));
    }
    let raw = path.split(" | ").find_map(|alternative| {
        let alternative = alternative.strip_suffix("[]").unwrap_or(alternative);
        let (parent, key) = alternative.rsplit_once('.').unwrap_or(("", alternative));
        let nodes = if parent.is_empty() {
            vec![data]
        } else {
            crosswalk::resolve(data, parent).unwrap_or_default()
        };
        nodes.into_iter().find_map(|node| {
            let val = node.get(key).or_else(|| {
                node.as_object()?
                    .iter()
                    .find_map(|(label, value)| (url_label(label) == Some(key)).then_some(value))
            })?;
            (!val.is_null()
                && val.as_str() != Some("")
                && !val.as_array().is_some_and(Vec::is_empty)
                && !(term == "codeRepository"
                    && (identifier(Some(val), doi).is_some()
                        || identifier(Some(val), swhid).is_some())))
            .then_some(val)
        })
    });
    raw.map_or_else(
        || term == "swhid" && format == "zenodo" && zenodo_scheme_free_swhid(data, path),
        decoded,
    )
}

fn zenodo_scheme_free_swhid(data: &Value, path: &str) -> bool {
    let Some((list, tail)) = path.split_once('[') else {
        return false;
    };
    let Some((scheme, leaf)) = tail.split_once("].") else {
        return false;
    };
    let Some((scheme, _)) = scheme.split_once('=') else {
        return false;
    };
    data.get(list)
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|entry| {
                let has_scheme = entry
                    .get(scheme)
                    .is_some_and(|s| !s.is_null() && s.as_str() != Some(""));
                !has_scheme
                    && crate::citation_export::identifier(
                        entry.get(leaf),
                        crate::citation_export::swhid,
                    )
                    .is_some()
            })
        })
}

fn url_label(label: &str) -> Option<&'static str> {
    match label
        .to_lowercase()
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .collect::<String>()
        .as_str()
    {
        "source" | "sourcecode" => Some("Source"),
        "repository" => Some("Repository"),
        "homepage" => Some("Homepage"),
        _ => None,
    }
}

fn person_present(data: &Value, format: &str, term: &str, path: &str) -> bool {
    let entry = |alternative: usize, parent: &str, person: &Value| {
        let field = |suffix: &str| {
            let path = crosswalk::path(format, &format!("{term}.{suffix}")).ok()?;
            let relative = path.split(" | ").nth(alternative)?.strip_prefix(parent)?;
            if relative.is_empty() {
                Some(person)
            } else {
                crosswalk::scalar_at(person, relative.strip_prefix('.')?)
            }
        };
        let text = |value: &Value| {
            value.as_str().is_some_and(|s| {
                !s.trim().is_empty() && (format != "maven" || crate::maven::literal(s))
            })
        };
        let given = field("givenName");
        let has_id = if format == "codemeta" {
            field("@id").and_then(crate::orcid).is_some()
                || person.get("id").and_then(crate::orcid).is_some()
        } else {
            field("@id").and_then(Value::as_str).is_some_and(|s| {
                !s.trim_matches(|c: char| c == '/' || c.is_whitespace())
                    .is_empty()
            })
        };
        has_id
            || given.is_some_and(text)
            || field("familyName").is_some_and(text)
            || field("name").is_some_and(text)
            || (format == "cff-1.2.0"
                && (given.is_none() && person.get("name").is_some_and(text)
                    || ["name-particle", "name-suffix"]
                        .iter()
                        .any(|key| person.get(key).is_some_and(text))))
            || (format == "npm"
                && person
                    .as_str()
                    .is_some_and(|raw| crate::people::manifest_author(raw, format).is_some()))
    };
    for (alternative, parent) in path.split(" | ").enumerate() {
        // CodeMeta's list of people may be a bare JSON-LD node.
        if format == "codemeta"
            && let Some(key) = parent.strip_suffix("[]")
            && let Some(person) = data.get(key).filter(|value| value.is_object())
        {
            return entry(alternative, parent, person);
        }
        if let Ok(people) = crosswalk::resolve(data, parent)
            && !people.is_empty()
        {
            return people
                .into_iter()
                .any(|person| entry(alternative, parent, person));
        }
    }
    false
}
