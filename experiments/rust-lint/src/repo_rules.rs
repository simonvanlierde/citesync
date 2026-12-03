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

/// Only check files with a native reader. A caller reports skipped formats in its scope.
pub fn discover(root: &Path, config: &config::Config) -> Result<Vec<String>, String> {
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
            .filter(|name| is_released(root, name))
            .cloned()
            .collect()
    };
    paths.extend(manifests);
    if let Some(dataset) = dataset_path(root, config)? {
        paths.push(dataset);
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|name| name != &config.source && seen.insert(name.clone()));
    Ok(paths)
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
                | "composer"
                | "pkg-info"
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

pub struct ExportInputs<'a>(Result<Vec<ExportDocument<'a>>, &'a str>);

const EXPORT_INPUTS: &str =
    "native export requires supported software CodeMeta or CFF records with printable metadata";

impl<'a> ExportInputs<'a> {
    pub fn new(path: &'a str, text: &str) -> Self {
        Self(export_input(path, text).map(|doc| vec![doc]).ok_or(path))
    }

    pub fn observe(&mut self, path: &'a str, text: Option<&str>, dataset: bool) {
        if dataset || matches!(config::format_of(path), Some("ro-crate" | "croissant")) {
            return;
        }
        if let Ok(inputs) = &mut self.0 {
            if let Some(doc) = text.and_then(|text| export_input(path, text)) {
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

fn export_input<'a>(path: &'a str, text: &str) -> Option<(&'a str, &'static str, Value)> {
    let format = config::format_of(path)?;
    if !matches!(format, "codemeta" | "cff-1.2.0") || text.len() > crate::MAX_BYTES {
        return None;
    }
    let data = parse_required(format, text).ok()?;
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
        match parse_required(fmt, text) {
            Ok(data) => {
                if check_codemeta
                    && let Err(message) = crate::sync::validate_repo_source("codemeta.json", text)
                {
                    return unreadable(file, message);
                }
                Some(data)
            }
            Err(message) => return unreadable(file, message),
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
            let held = if check_codemeta && term == "version" {
                crosswalk::populated_scalar_slot(data, path).map(|slot| {
                    slot.and_then(|slot| crosswalk::scalar_at(data, slot))
                        .is_some_and(|value| {
                            matches!(value, Value::String(_) | Value::Number(_))
                                && present(term, value)
                        })
                })
            } else {
                crosswalk::resolve(data, path)
                    .map(|values| values.iter().any(|value| present(term, value)))
            };
            match held {
                Ok(true) => continue,
                Ok(false) => {}
                Err(message) => return unreadable(file, message),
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
    let data = parse_required(fmt, text).ok()?;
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
    Some(place_cff(
        report(
            file,
            "version-behind-tag",
            Some("version".into()),
            &format!("{version}, the newest tag is {newest_tag}"),
            ignore,
        ),
        text,
    ))
}

/// Place repository findings at the first key held by a mapped CFF path.
pub fn place_cff<'a>(mut report: Report<'a>, text: &str) -> Report<'a> {
    let fmt = "cff-1.2.0";
    if config::format_of(report.file) != Some(fmt)
        || !report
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
    if !dataset && config::format_of(report.file) != Some("codemeta") {
        return place_cff(report, text);
    }
    place_codemeta_check(report, text, false)
}

fn place_codemeta_check<'a>(mut report: Report<'a>, text: &str, lint_terms: bool) -> Report<'a> {
    let candidate = |finding: &crate::Finding<'_>| {
        finding.line.is_none()
            && finding.file == report.file
            && finding.term.as_deref().is_some_and(|term| {
                !term.is_empty()
                    && (lint_terms
                        || crate::sync::supports_term(term)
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
        let path = if crate::CATALOG.mismatch.contains_key(term) {
            let Ok(path) = crosswalk::path("codemeta", term) else {
                continue;
            };
            path
        } else {
            // Lint terms name the JSON key or a dotted path into a person record.
            term
        };
        let paths: Vec<_> = path.split(" | ").map(codemeta_key_path).collect();
        let offset = paths
            .iter()
            .find_map(|path| offsets.get_path(path))
            .or_else(|| {
                paths.iter().find_map(|path| {
                    (1..path.len())
                        .rev()
                        .find_map(|depth| offsets.get_path(&path[..depth]))
                })
            });
        let Some(prefix) = offset.and_then(|offset| text.get(..*offset)) else {
            continue;
        };
        finding.line = Some(prefix.bytes().filter(|byte| *byte == b'\n').count() + 1);
        finding.column = Some(prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1);
    }
    report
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
        place_codemeta_check(report, text, true)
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

fn is_released(root: &Path, name: &str) -> bool {
    let Some(fmt) = config::format_of(name) else {
        return true;
    };
    if !matches!(fmt, "pep621" | "npm") {
        return true;
    }
    if !config::inside(root, name) {
        return true;
    }
    let Some(data) = read_small(&root.join(name)).and_then(|text| parse_required(fmt, &text).ok())
    else {
        // Keep malformed manifests so they can be reported.
        return true;
    };
    match fmt {
        "pep621" => data.get("build-system").is_some(),
        "npm" => data.get("private").and_then(Value::as_bool) != Some(true),
        _ => true,
    }
}

fn parse_required(fmt: &str, text: &str) -> Result<Value, String> {
    match fmt {
        "pkg-info" => crate::core_metadata::parse(text),
        "cff-1.2.0" => {
            let doc = crate::writer::parse_cff(text.strip_prefix('\u{feff}').unwrap_or(text))
                .map_err(|e| e.to_string())?;
            if doc.get_string("cff-version").as_deref() != Some("1.2.0") {
                return Err("expected CFF 1.2.0".into());
            }
            let map = doc.as_mapping().ok_or("expected a CFF mapping")?;
            Ok(Value::Object(yaml_map(map)))
        }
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

fn yaml_map(map: yaml_edit::Mapping) -> Map<String, Value> {
    map.iter()
        .filter_map(|(key, value)| Some((key.as_scalar()?.as_string(), yaml_value(value))))
        .collect()
}

fn yaml_value(node: YamlNode) -> Value {
    if let Some(value) = node.as_scalar() {
        if value.is_null() {
            return Value::Null;
        }
        if !value.is_quoted() && !value.is_block() {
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
        return Value::Array(sequence.values().map(yaml_value).collect());
    }
    node.as_mapping()
        .cloned()
        .map(yaml_map)
        .map_or(Value::Null, Value::Object)
}

fn present(term: &str, value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|value| present(term, value)),
        Value::Object(values) if term == "identifier" => ["value", "@id", "id"]
            .iter()
            .any(|key| values.get(*key).is_some_and(|value| present(term, value))),
        Value::Object(values) if term == "license" => {
            values.get("text").is_some_and(|value| present(term, value))
        }
        Value::Object(values) => !values.is_empty(),
        Value::String(value) if term == "identifier" => {
            let lower = value.trim().to_ascii_lowercase();
            let doi = [
                "https://doi.org/",
                "http://doi.org/",
                "https://dx.doi.org/",
                "http://dx.doi.org/",
                "doi:",
            ]
            .iter()
            .find_map(|prefix| lower.strip_prefix(prefix))
            .unwrap_or(&lower)
            .trim();
            doi.strip_prefix("10.")
                .and_then(|rest| rest.split_once('/'))
                .is_some_and(|(prefix, suffix)| {
                    !prefix.is_empty()
                        && prefix.bytes().all(|ch| ch.is_ascii_digit())
                        && !suffix.is_empty()
                        && !suffix.chars().any(char::is_whitespace)
                })
        }
        Value::String(value) => {
            !value.trim().is_empty() && (term != "license" || !value.trim_start().starts_with('#'))
        }
        Value::Number(_) => term == "version",
        _ => false,
    }
}
