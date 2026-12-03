//! Native configuration discovery, validation and reporting.

use crate::rule_commands::closest;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Catalog {
    citations: Vec<String>,
    formats: IndexMap<String, String>,
    #[cfg(feature = "writer")]
    format_order: Vec<String>,
    comparable: Vec<String>,
    #[cfg(feature = "writer")]
    manifest_files: Vec<String>,
    #[cfg(feature = "writer")]
    default_comparable: Vec<String>,
    manifest_tables: Vec<(String, String, String)>,
    known_keys: Vec<String>,
    terms: Vec<String>,
    write_manifest_terms: Vec<String>,
    zenodo_contributor_types: Vec<String>,
    codemeta_versions: Vec<String>,
    export_suffixes: IndexMap<String, String>,
    rule_ids: Vec<String>,
    rule_aliases: IndexMap<String, String>,
    slots: IndexMap<String, Vec<String>>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    serde_json::from_str(include_str!(concat!(
        env!("OUT_DIR"),
        "/config_catalog.json"
    )))
    .expect("generated config catalog")
});

/// Validated config values, with paths relative to their repository root.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Config {
    pub source: String,
    pub codemeta_version: Option<String>,
    pub files: Option<Vec<String>>,
    pub manifests: Option<Vec<String>>,
    pub write_manifests: Vec<String>,
    pub exports: Vec<String>,
    pub zenodo_contributor_type: Option<String>,
    pub keywords_case_sensitive: bool,
    pub keywords_ignore_separators: bool,
    pub ignore: Vec<String>,
    #[serde(skip)]
    pub origin: String,
    pub required_fields: IndexMap<String, Vec<String>>,
    pub dataset_codemeta: Option<String>,
    pub dataset_license: Option<String>,
    pub fill_missing: IndexMap<String, Vec<String>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            source: "CITATION.cff".into(),
            codemeta_version: None,
            files: None,
            manifests: None,
            write_manifests: vec![],
            exports: vec![],
            zenodo_contributor_type: None,
            keywords_case_sensitive: false,
            keywords_ignore_separators: false,
            ignore: vec![],
            origin: "defaults".into(),
            required_fields: IndexMap::new(),
            dataset_codemeta: None,
            dataset_license: None,
            fill_missing: IndexMap::new(),
        }
    }
}

/// Values supplied on the command line take priority over file settings.
#[derive(Debug, Default)]
pub struct Overrides {
    pub source: Option<String>,
    pub dataset_codemeta: Option<String>,
    pub dataset_license: Option<String>,
}

const CONFIG_FILES: [&str; 2] = ["citesync.toml", ".citesync.toml"];

pub fn format_of(path: &str) -> Option<&'static str> {
    CATALOG.formats.get(basename(path)).map(String::as_str)
}

/// Use the reference format order, then the path, when choosing which disagreement to show.
#[cfg(feature = "writer")]
pub fn metadata_order(path: &str) -> (usize, &str) {
    let order = format_of(path)
        .and_then(|format| {
            CATALOG
                .format_order
                .iter()
                .position(|candidate| candidate == format)
        })
        .unwrap_or(usize::MAX);
    (order, path)
}

#[cfg(feature = "writer")]
pub(super) fn comparable_files() -> &'static [String] {
    &CATALOG.comparable
}

#[cfg(feature = "writer")]
pub(super) fn default_comparable_files() -> &'static [String] {
    &CATALOG.default_comparable
}

#[cfg(feature = "writer")]
pub(super) fn manifest_files() -> &'static [String] {
    &CATALOG.manifest_files
}

fn basename(path: &str) -> &str {
    path.rsplit('/')
        .find(|part| !matches!(*part, "" | "."))
        .unwrap_or("")
}

fn relative(value: &str, origin: &str, key: &str) -> Result<String, String> {
    if value.starts_with('/') || value.split('/').any(|part| part == "..") {
        return Err(format!(
            "{origin}: {key} {} must be relative to the repo root, inside it",
            quote(value)
        ));
    }
    let path = value
        .split('/')
        .filter(|part| !matches!(*part, "" | "."))
        .collect::<Vec<_>>()
        .join("/");
    Ok(if path.is_empty() { ".".into() } else { path })
}

/// Resolve existing symlinks, including dangling links, without reading a target file.
fn resolve(path: &Path, budget: usize) -> io::Result<PathBuf> {
    if budget == 0 {
        return Err(io::Error::other("too many symlinks"));
    }
    match fs::canonicalize(path) {
        Ok(path) => return Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Ok(link) = fs::read_link(path) {
        let target = path.parent().unwrap_or(Path::new(".")).join(link);
        return resolve(&target, budget - 1);
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "cannot resolve path",
        ));
    };
    Ok(resolve(parent, budget)?.join(name))
}

/// Whether a relative path resolves within the root, allowing not-yet-created files.
pub fn inside(root: &Path, path: &str) -> bool {
    resolve_within(root, path).is_some()
}

/// Return the actual destination of a relative path, including a new file.
pub fn resolve_within(root: &Path, path: &str) -> Option<PathBuf> {
    if path.contains('\0')
        || Path::new(path).is_absolute()
        || path.split('/').any(|part| part == "..")
    {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let resolved = resolve(&root.join(path), 40).ok()?;
    resolved.starts_with(root).then_some(resolved)
}

fn read_value(root: &Path, name: &str) -> Result<Value, String> {
    let path = root.join(name);
    let bytes = fs::read(&path).map_err(|error| {
        let message = error.to_string();
        let reason = message.split(" (os error ").next().unwrap_or(&message);
        format!("{name}: cannot read: {reason}")
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| format!("{name}: not UTF-8 at byte {}", error.valid_up_to()))?;
    if text.starts_with('\u{feff}') {
        return Err(format!(
            "{name}: starts with a byte order mark: save it as UTF-8 without one"
        ));
    }
    if name.ends_with(".json") {
        serde_json::from_str(text)
            .map_err(|error| format!("{name}:{}:{}: {}", error.line(), error.column(), error))
    } else {
        let table: toml::Table = toml::from_str(text).map_err(|error| {
            let at = error.span().map_or(text.len(), |span| span.start);
            let earlier = text.get(..at).unwrap_or(text);
            let line = earlier.bytes().filter(|byte| *byte == b'\n').count() + 1;
            let col = earlier.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            let message = error.message();
            format!("{name}:{line}:{col}: {message}")
        })?;
        serde_json::to_value(table).map_err(|error| format!("{name}: {error}"))
    }
}

fn manifest_config(root: &Path) -> Option<(Value, String)> {
    for (name, path, origin) in &CATALOG.manifest_tables {
        if !root.join(name).is_file() {
            continue;
        }
        let Ok(value) = read_value(root, name) else {
            continue;
        };
        let table = path
            .split('.')
            .try_fold(&value, |value, key| value.get(key));
        if let Some(table) = table.filter(|table| !table.is_null()) {
            return Some((table.clone(), origin.clone()));
        }
    }
    None
}

fn raw_config(root: &Path) -> Result<(Value, String), String> {
    for name in CONFIG_FILES {
        if root.join(name).is_file() {
            return Ok((read_value(root, name)?, name.into()));
        }
    }
    Ok(manifest_config(root).unwrap_or_else(|| (json!({}), "defaults".into())))
}

/// Locate the nearest repository metadata or config without crossing a Git boundary.
pub fn discover_root(start: &Path) -> PathBuf {
    for root in start.ancestors() {
        let known_files = CATALOG
            .citations
            .iter()
            .map(String::as_str)
            .chain(CONFIG_FILES);
        if known_files
            .into_iter()
            .any(|name| root.join(name).is_file())
            || manifest_config(root).is_some()
            || root.join(".git").is_file()
            || root.join(".git/HEAD").is_file()
        {
            return root.to_owned();
        }
    }
    start.to_owned()
}

fn repr(value: &Value) -> String {
    match value {
        Value::String(value) => quote(value),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        Value::Array(values) => format!(
            "[{}]",
            values.iter().map(repr).collect::<Vec<_>>().join(", ")
        ),
        _ => value.to_string(),
    }
}

pub(super) fn quote(value: &str) -> String {
    use std::fmt::Write as _;
    let delimiter = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut quoted = String::new();
    quoted.push(delimiter);
    for ch in value.chars() {
        match ch {
            '\t' => quoted.push_str("\\t"),
            '\r' => quoted.push_str("\\r"),
            '\n' => quoted.push_str("\\n"),
            ch if ch == delimiter || ch == '\\' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            ch if !printable(ch) => {
                let code = u32::from(ch);
                if code <= 0xff {
                    let _ = write!(quoted, "\\x{code:02x}");
                } else {
                    let _ = write!(quoted, "\\u{code:04x}");
                }
            }
            _ => quoted.push(ch),
        }
    }
    quoted.push(delimiter);
    quoted
}

fn printable(ch: char) -> bool {
    !ch.is_control()
        && !(ch.is_whitespace() && ch != ' ')
        && !matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn named_path(value: &Value, names: &[String], origin: &str, key: &str) -> Result<String, String> {
    let Some(path) = value
        .as_str()
        .filter(|path| names.iter().any(|name| name == basename(path)))
    else {
        return Err(format!(
            "{origin}: {key} must name one of {}, got {}",
            names.join(", "),
            repr(value)
        ));
    };
    relative(path, origin, key)
}

fn paths(value: &Value, names: &[String], origin: &str, key: &str) -> Result<Vec<String>, String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("{origin}: {key} must be a list of paths"))?;
    list.iter()
        .map(|value| named_path(value, names, origin, key))
        .collect()
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn one_of(value: &Value, choices: &[String], origin: &str, key: &str) -> Result<String, String> {
    value
        .as_str()
        .filter(|value| choices.iter().any(|choice| choice == *value))
        .map(str::to_owned)
        .ok_or_else(|| format!("{origin}: {key} must be one of {}", choices.join(", ")))
}

fn override_value(key: &str, value: &Value, origin: &str) -> Result<String, String> {
    match key {
        "source" => {
            let names: Vec<_> = CATALOG.formats.keys().cloned().collect();
            named_path(value, &names, origin, key)
        }
        "dataset-codemeta" => {
            let Some(path) = value.as_str().filter(|path| path.ends_with(".json") && path.chars().all(printable)) else {
                return Err(format!("{origin}: dataset-codemeta must be a printable relative .json path, got {}", repr(value)));
            };
            let relative = relative(path, origin, key)?;
            if format_of(&relative).is_some() {
                return Err(format!("{origin}: dataset-codemeta {} cannot name {relative}", quote(&relative)));
            }
            Ok(relative)
        }
        "dataset-license" => {
            value.as_str().filter(|value| value.chars().all(printable)).map(str::trim).filter(|value| !value.is_empty())
                .map(str::to_owned).ok_or_else(|| format!("{origin}: dataset-license must be a non-empty, printable SPDX id, expression, or URL"))
        }
        _ => Err(format!("{origin}: unsupported config override {key}")),
    }
}

/// Validate a CLI override without reading the repository.
pub fn validate_override(key: &str, value: &str) -> Result<String, String> {
    override_value(key, &Value::String(value.into()), &format!("--{key}"))
}

fn hint(word: &str, candidates: &[String]) -> String {
    closest(word, candidates.iter().map(String::as_str))
        .map_or_else(String::new, |term| format!("; did you mean '{}'?", term))
}

fn write_manifests(value: &Value, origin: &str) -> Result<Vec<String>, String> {
    let terms = &CATALOG.write_manifest_terms;
    let items = value
        .as_str()
        .map(|word| vec![word.to_owned()])
        .or_else(|| strings(value))
        .ok_or_else(|| {
            format!(
                "{origin}: write-manifests must be 'all' or a list of {}, got {}",
                terms.join(", "),
                repr(value)
            )
        })?;
    for item in &items {
        if item == "all" || terms.contains(item) {
            continue;
        }
        let term = CATALOG.rule_aliases.get(item).unwrap_or(item);
        let (why, hint) = if terms.contains(term) {
            (format!("{} is {term} here", quote(item)), String::new())
        } else if CATALOG.terms.contains(term) {
            (
                format!("{} is never written to a manifest", quote(item)),
                String::new(),
            )
        } else {
            (format!("{} is not a term", quote(item)), hint(item, terms))
        };
        return Err(format!(
            "{origin}: write-manifests: {why}; it takes 'all' or {}{hint}",
            terms.join(", ")
        ));
    }
    Ok(if items.iter().any(|name| name == "all") {
        terms.clone()
    } else {
        items
    })
}

fn export_format(path: &str) -> Option<&'static str> {
    let name = basename(path);
    CATALOG.export_suffixes.iter().find_map(|(suffix, format)| {
        (name != suffix && name.ends_with(suffix)).then_some(format.as_str())
    })
}

#[cfg(feature = "writer")]
pub(super) fn configured_export_format(path: &str) -> Option<&'static str> {
    export_format(path)
}

fn exports(value: &Value, origin: &str) -> Result<Vec<String>, String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("{origin}: exports must be a list of paths"))?;
    let mut paths = Vec::new();
    for value in list {
        let Some(path) = value.as_str().filter(|path| export_format(path).is_some()) else {
            return Err(format!(
                "{origin}: exports entry {} must end in one of {}",
                repr(value),
                CATALOG
                    .export_suffixes
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        };
        let path = relative(path, origin, "exports")?;
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn ignore(value: &Value, origin: &str) -> Result<Vec<String>, String> {
    let rules = strings(value).ok_or_else(|| {
        format!(
            "{origin}: ignore must be a list of rule ids, got {}",
            repr(value)
        )
    })?;
    for rule in &rules {
        if rule == "unreadable" {
            return Err(format!(
                "{origin}: ignore entry 'unreadable' can't be ignored: a file citesync can't read always fails"
            ));
        }
        if !CATALOG.rule_ids.contains(rule) {
            return Err(format!(
                "{origin}: ignore entry {} is not a rule id; `citesync rules` lists them{}",
                quote(rule),
                hint(rule, &CATALOG.rule_ids)
            ));
        }
    }
    Ok(rules)
}

fn selections(
    root: &Path,
    config: &Config,
    value: &Value,
    key: &str,
) -> Result<IndexMap<String, Vec<String>>, String> {
    let origin = &config.origin;
    let entries = value.as_object().ok_or_else(|| {
        format!("{origin}: {key} must be a table of paths to lists of CodeMeta terms")
    })?;
    let fill = key == "fill-missing";
    let names = if fill {
        &CATALOG.citations
    } else {
        &CATALOG.formats.keys().cloned().collect()
    };
    let mut result: IndexMap<String, Vec<String>> = IndexMap::new();
    for (path, terms) in entries {
        let rel = relative(path, origin, key)?;
        let fmt = if config.dataset_codemeta.as_deref() == Some(rel.as_str())
            || (!fill && rel == "dataset.codemeta.json")
        {
            "codemeta"
        } else {
            named_path(&Value::String(path.clone()), names, origin, key)?;
            format_of(&rel).ok_or_else(|| format!("{origin}: unsupported format for {path}"))?
        };
        if path.contains(['\\', ':']) || !path.chars().all(printable) {
            return Err(format!(
                "{origin}: {key} path {} must be a printable relative POSIX path",
                quote(path)
            ));
        }
        let items = strings(terms)
            .filter(|terms| !terms.is_empty())
            .ok_or_else(|| {
                format!(
                    "{origin}: {key} {} must be a non-empty list of CodeMeta terms",
                    quote(path)
                )
            })?;
        let stored = result.entry(rel).or_default();
        for term in items {
            if !CATALOG.terms.contains(&term) {
                return Err(format!(
                    "{origin}: {key}: {} is not a supported term; choose from {}",
                    quote(&term),
                    CATALOG.terms.join(", ")
                ));
            }
            if !CATALOG
                .slots
                .get(fmt)
                .is_some_and(|slots| slots.contains(&term))
            {
                return Err(format!(
                    "{origin}: {key}: {} cannot represent {} in the pinned mapping",
                    quote(path),
                    quote(&term)
                ));
            }
            if !stored.contains(&term) {
                stored.push(term);
            }
        }
    }
    for path in result.keys() {
        if !inside(root, path) {
            return Err(format!(
                "{origin}: {key} path {} resolves outside the repo root",
                quote(path)
            ));
        }
        let allowed = config.files.as_ref().unwrap_or(&CATALOG.citations);
        if fill && !allowed.contains(path) && config.dataset_codemeta.as_ref() != Some(path) {
            return Err(format!(
                "{origin}: fill-missing {} must be selected under files",
                quote(path)
            ));
        }
    }
    Ok(result)
}

/// Load the first available config under `root`, then apply CLI overrides.
pub fn load(root: &Path, overrides: &Overrides) -> Result<Config, String> {
    let (raw, origin) = raw_config(root)?;
    let table = raw
        .as_object()
        .ok_or_else(|| format!("{origin}: the citesync config is not a table"))?;
    let mut unknown: Vec<_> = table
        .keys()
        .filter(|key| !CATALOG.known_keys.contains(key))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        unknown.sort();
        return Err(format!(
            "{origin}: unknown key {}; known keys: {}",
            unknown.join(", "),
            CATALOG.known_keys.join(", ")
        ));
    }
    let mut config = Config {
        origin,
        ..Config::default()
    };
    let origin = &config.origin;
    for (key, value) in table {
        let bool_value = || {
            value
                .as_bool()
                .ok_or_else(|| format!("{origin}: {key} must be true or false"))
        };
        match key.as_str() {
            "source" => config.source = override_value(key, value, origin)?,
            "dataset-codemeta" => {
                config.dataset_codemeta = Some(override_value(key, value, origin)?)
            }
            "dataset-license" => config.dataset_license = Some(override_value(key, value, origin)?),
            "codemeta-version" => {
                if value.is_f64() {
                    return Err(format!(
                        "{origin}: codemeta-version must be a string, such as \"{value}\""
                    ));
                }
                config.codemeta_version =
                    Some(one_of(value, &CATALOG.codemeta_versions, origin, key)?);
            }
            "files" => config.files = Some(paths(value, &CATALOG.citations, origin, key)?),
            "manifests" => config.manifests = Some(paths(value, &CATALOG.comparable, origin, key)?),
            "write-manifests" => config.write_manifests = write_manifests(value, origin)?,
            "exports" => config.exports = exports(value, origin)?,
            "zenodo-contributor-type" => {
                config.zenodo_contributor_type = Some(one_of(
                    value,
                    &CATALOG.zenodo_contributor_types,
                    origin,
                    key,
                )?);
            }
            "keywords-case-sensitive" => config.keywords_case_sensitive = bool_value()?,
            "keywords-ignore-separators" => config.keywords_ignore_separators = bool_value()?,
            "ignore" => config.ignore = ignore(value, origin)?,
            "required-fields" | "fill-missing" => {}
            _ => return Err(format!("{origin}: unsupported config key {key}")),
        }
    }
    if let Some(value) = overrides.source.as_deref() {
        config.source = validate_override("source", value)?;
    }
    if let Some(value) = overrides.dataset_codemeta.as_deref() {
        config.dataset_codemeta = Some(validate_override("dataset-codemeta", value)?);
    }
    if let Some(value) = overrides.dataset_license.as_deref() {
        config.dataset_license = Some(validate_override("dataset-license", value)?);
    }
    if config.dataset_license.is_some() && config.dataset_codemeta.is_none() {
        config.dataset_codemeta = Some("dataset.codemeta.json".into());
    }
    if let Some(value) = table.get("required-fields") {
        config.required_fields = selections(root, &config, value, "required-fields")?;
    }
    if let Some(value) = table.get("fill-missing") {
        config.fill_missing = selections(root, &config, value, "fill-missing")?;
    }
    Ok(config)
}

const USAGE: &str = "usage: citesync config [-h] [--root ROOT] [--source SOURCE]\n                      [--dataset-codemeta DATASET_CODEMETA]\n                      [--dataset-license DATASET_LICENSE] [--json]";

fn write_report(output: &mut impl Write, fields: Value, errors: Value) -> io::Result<()> {
    let mut report = json!({
        "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
        "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
    });
    if let Some(fields) = fields.as_object() {
        for (key, value) in fields {
            report[key] = value.clone();
        }
    }
    report["errors"] = errors;
    serde_json::to_writer_pretty(&mut *output, &report)?;
    writeln!(output)?;
    output.flush()
}

fn args(values: &[String]) -> Result<(Option<PathBuf>, Overrides), String> {
    let mut args = values.iter().map(String::as_str);
    let mut root = None;
    let mut overrides = Overrides::default();
    while let Some(arg) = args.next() {
        if arg == "--json" {
            continue;
        }
        let (flag, value) = arg
            .split_once('=')
            .map_or((arg, None), |(flag, value)| (flag, Some(value)));
        if !matches!(
            flag,
            "--root" | "--source" | "--dataset-codemeta" | "--dataset-license"
        ) {
            return Err(format!("unrecognized arguments: {arg}"));
        }
        let value = value
            .or_else(|| args.next().filter(|value| !value.starts_with("--")))
            .ok_or_else(|| format!("argument {flag}: expected one argument"))?;
        if flag == "--root" {
            let path = PathBuf::from(if value.is_empty() { "." } else { value });
            if !path.is_dir() {
                return Err(format!("argument --root: not a directory: {value}"));
            }
            root = Some(path);
            continue;
        }
        let key = flag.strip_prefix("--").unwrap_or(flag);
        let normalized =
            validate_override(key, value).map_err(|error| format!("argument {error}"))?;
        match key {
            "source" => overrides.source = Some(normalized),
            "dataset-codemeta" => overrides.dataset_codemeta = Some(normalized),
            "dataset-license" => overrides.dataset_license = Some(normalized),
            _ => return Err(format!("unrecognized arguments: {arg}")),
        }
    }
    Ok((root, overrides))
}

/// Run the staged native `config --json` command.
pub fn run(operands: &[OsString], output: &mut impl Write) -> io::Result<u8> {
    let values: Vec<_> = operands
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let options: Vec<_> = values
        .iter()
        .take_while(|arg| arg.as_str() != "--")
        .collect();
    if options
        .iter()
        .any(|arg| matches!(arg.as_str(), "-h" | "--help"))
    {
        writeln!(output, "{USAGE}")?;
        return Ok(0);
    }
    if !options.iter().any(|arg| arg.as_str() == "--json") {
        writeln!(
            io::stderr().lock(),
            "{USAGE}\ncitesync config: error: this native preview requires --json"
        )?;
        return Ok(2);
    }
    let (root, overrides) = match args(&values) {
        Ok(args) => args,
        Err(message) => {
            write_report(
                output,
                Value::Null,
                json!([{ "message": message, "help": "see `citesync config --help`" }]),
            )?;
            return Ok(2);
        }
    };
    let root = match root {
        Some(root) => root,
        None => discover_root(&std::env::current_dir()?),
    };
    match load(&root, &overrides) {
        Ok(config) => {
            let mut shown = root.to_string_lossy().into_owned();
            if cfg!(windows) {
                shown = shown.replace('\\', "/");
            }
            write_report(
                output,
                json!({ "root": shown, "origin": config.origin, "config": config }),
                json!([]),
            )?;
            Ok(0)
        }
        Err(message) => {
            write_report(
                output,
                Value::Null,
                json!([{ "message": message, "help": null }]),
            )?;
            Ok(3)
        }
    }
}
