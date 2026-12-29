use crate::{MAX_BYTES, Rule, metadata};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub const CONFIG_PATH: &str = "citesync.toml";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Input {
    #[default]
    Missing,
    Unreadable(String),
    Present(Vec<u8>),
}

pub type Snapshot = BTreeMap<String, Input>;

#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    pub source: Option<&'a str>,
    pub write: bool,
    pub migrate_codemeta: bool,
    pub cargo_workspace: Option<&'a str>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub path: String,
    pub rule: Rule,
    pub term: Option<String>,
    pub message: String,
}

impl Finding {
    pub(crate) fn new(path: &str, rule: Rule, term: Option<&str>, message: String) -> Self {
        Self {
            path: path.into(),
            rule,
            term: term.map(str::to_owned),
            message,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EditKind {
    Create,
    Replace,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Edit {
    pub path: String,
    pub kind: EditKind,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub schema_version: u32,
    pub source: String,
    pub authored: Vec<Finding>,
    pub managed: Vec<Finding>,
    pub edits: Vec<Edit>,
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    source: Option<String>,
    managed: Option<BTreeMap<String, String>>,
}

fn config(input: &Input) -> Result<Config, String> {
    match input {
        Input::Missing => Ok(Config::default()),
        Input::Unreadable(reason) => Err(format!("{CONFIG_PATH}: {reason}")),
        Input::Present(bytes) => {
            let text = text(bytes)?;
            let raw: toml::Table =
                toml::from_str(text).map_err(|e| format!("{CONFIG_PATH}: {}", toml_error(&e)))?;
            if ["files", "exports", "write-manifests", "write_manifests"]
                .iter()
                .any(|key| raw.contains_key(*key))
            {
                return Err("legacy config does not grant ownership. Replace it with source and an explicit [managed] table, then run write --dry-run".into());
            }
            raw.try_into()
                .map_err(|e| format!("{CONFIG_PATH}: {}", toml_error(&e)))
        }
    }
}

/// Accept portable, exact paths, with no normalization or glob expansion.
pub fn project_path(path: &str) -> Result<(), String> {
    if path.split('/').any(|part| {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        part.is_empty()
            || part.ends_with(['.', ' '])
            || part.starts_with(' ')
            || part
                .chars()
                .any(|ch| ch.is_control() || r#"\:*?"<>|[]"#.contains(ch))
            || matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
            || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
            || is_git_dir_alias(part)
    }) {
        return Err(format!("invalid project-relative path {path:?}"));
    }
    Ok(())
}

/// A name that resolves to `.git` on some filesystem, as Git's own `is_ntfs_dotgit` and
/// `is_hfs_dotgit` judge it. Trailing dots, spaces and `:` streams are refused by the caller.
fn is_git_dir_alias(part: &str) -> bool {
    // HFS+ ignores these code points when it compares names.
    let name: String = part
        .chars()
        .filter(|ch| {
            !matches!(ch, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
        })
        .collect::<String>()
        .to_ascii_lowercase();
    // NTFS 8.3 short names: `.git` is usually `GIT~1`, but any `GIT~<n>` can be it.
    name == ".git"
        || name
            .strip_prefix("git~")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn discover_paths(
    config_input: &Input,
    options: Options<'_>,
) -> Result<BTreeSet<String>, String> {
    let cfg = config(config_input)?;
    let mut paths: BTreeSet<String> = crate::format::readable().map(str::to_owned).collect();
    paths.extend(cfg.managed.unwrap_or_default().into_keys());
    paths.extend(options.source.or(cfg.source.as_deref()).map(str::to_owned));
    paths.extend(options.cargo_workspace.map(str::to_owned));
    for path in &paths {
        project_path(path)?;
    }
    Ok(paths)
}

/// A TOML error on one line, as `line 1, column 10: <message>` or `<message> in `key``. The
/// crate's own Display spans several lines, which a single-line error report escapes.
pub fn toml_error(error: &toml::de::Error) -> String {
    let shown = error.to_string();
    match shown
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("TOML parse error at "))
    {
        Some(position) => format!("{position}: {}", error.message().trim_end()),
        None => shown.lines().collect::<Vec<_>>().join(" "),
    }
}

pub(crate) fn text(bytes: &[u8]) -> Result<&str, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("input exceeds {MAX_BYTES} bytes"));
    }
    without_bom(std::str::from_utf8(bytes).map_err(|_| "input is not UTF-8")?)
}

/// Skip one byte order mark. The TOML and YAML parsers skip one themselves, so a second one
/// has to be refused here.
pub(crate) fn without_bom(text: &str) -> Result<&str, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.starts_with('\u{feff}') {
        return Err(
            "starts with more than one byte order mark: save it as UTF-8 without one".into(),
        );
    }
    Ok(text)
}

/// Whether every line feed in `bytes` follows a carriage return, and there is one.
fn crlf_throughout(bytes: &[u8]) -> bool {
    let lines = bytes.iter().filter(|&&byte| byte == b'\n').count();
    lines > 0 && bytes.windows(2).filter(|pair| pair == b"\r\n").count() == lines
}

fn with_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        if byte == b'\n' {
            result.push(b'\r');
        }
        result.push(byte);
    }
    result
}

fn without_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(bytes.len());
    for (i, &byte) in bytes.iter().enumerate() {
        if !(byte == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
            result.push(byte);
        }
    }
    result
}

pub fn managed_paths(input: &Input) -> Result<Vec<String>, String> {
    Ok(config(input)?
        .managed
        .unwrap_or_default()
        .into_keys()
        .collect())
}

/// Plan a check or write. `workspaces` holds native Cargo workspace manifests by member path;
/// they are read-only.
pub fn plan(
    snapshot: &Snapshot,
    options: Options<'_>,
    workspaces: &BTreeMap<String, Vec<u8>>,
) -> Result<Plan, String> {
    let proposal = evaluate(snapshot, options, workspaces)?;
    if !proposal.edits.is_empty() {
        let mut overlay = snapshot.clone();
        for edit in &proposal.edits {
            overlay.insert(edit.path.clone(), Input::Present(edit.bytes.clone()));
        }
        let after = evaluate(&overlay, options, workspaces)?;
        if !after.edits.is_empty()
            || !after.managed.is_empty()
            || after.authored != proposal.authored
        {
            return Err("managed output does not produce a stable plan".into());
        }
    }
    Ok(proposal)
}

fn evaluate(
    snapshot: &Snapshot,
    options: Options<'_>,
    workspaces: &BTreeMap<String, Vec<u8>>,
) -> Result<Plan, String> {
    for path in snapshot.keys() {
        project_path(path)?;
    }
    let input = |path: &str| snapshot.get(path).unwrap_or(&Input::Missing);
    let cfg = config(input(CONFIG_PATH))?;
    let managed = cfg.managed.as_ref();
    if options.write && managed.is_none() {
        return Err("write requires an explicit [managed] table in citesync.toml".into());
    }
    let mut reserved: BTreeSet<_> = [CONFIG_PATH.to_lowercase()].into();
    for path in snapshot
        .keys()
        .filter(|path| !managed.is_some_and(|m| m.contains_key(*path)))
    {
        reserved.insert(path.to_lowercase());
    }
    if let Some(paths) = managed {
        for (path, renderer) in paths {
            project_path(path)?;
            if !reserved.insert(path.to_lowercase())
                || crate::format::read_only(path)
                || options
                    .source
                    .or(cfg.source.as_deref())
                    .is_some_and(|s| s.eq_ignore_ascii_case(path))
                || options
                    .cargo_workspace
                    .is_some_and(|s| s.eq_ignore_ascii_case(path))
            {
                return Err(format!(
                    "managed output {path:?} overlaps an authored input, config, or another output"
                ));
            }
            metadata::Renderer::parse(renderer)?;
        }
    }
    let unreleased = |path: &str, entry: &Input| matches!(entry, Input::Present(bytes) if metadata::is_unreleased_manifest(path, bytes));
    let source = if let Some(source) = options.source.or(cfg.source.as_deref()) {
        project_path(source)?;
        source
    } else {
        let candidates: Vec<_> = snapshot
            .iter()
            .filter(|(path, value)| {
                crate::format::id(path).is_some()
                    && !managed.is_some_and(|m| m.contains_key(*path))
                    && options.cargo_workspace != Some(path.as_str())
                    && !unreleased(path, value)
                    && !matches!(value, Input::Missing)
            })
            .map(|(path, _)| path.as_str())
            .collect();
        match candidates.as_slice() {
            [source] => *source,
            [] => return Err("no eligible authority found, select one with --source or `source` in citesync.toml".into()),
            // ADR 0001: CITATION.cff is the default source.
            _ if candidates.contains(&"CITATION.cff") => "CITATION.cff",
            _ => {
                return Err(format!(
                    "multiple eligible authorities ({}), select one with --source or `source` in citesync.toml",
                    candidates.join(", ")
                ));
            }
        }
    };
    if managed.is_some_and(|paths| {
        paths
            .keys()
            .any(|path| path.to_lowercase() == source.to_lowercase())
    }) {
        return Err(format!("managed output aliases authority {source:?}"));
    }
    let explicit_workspace = match options.cargo_workspace {
        Some(path) => {
            project_path(path)?;
            match input(path) {
                Input::Present(bytes) => Some(bytes.as_slice()),
                _ => return Err(format!("workspace manifest {path:?} is unavailable")),
            }
        }
        None => None,
    };
    let workspace = |path: &str| {
        workspaces.get(path).map(Vec::as_slice).or_else(|| {
            (path == source || path == "Cargo.toml")
                .then_some(explicit_workspace)
                .flatten()
        })
    };
    let authority = match input(source) {
        Input::Present(bytes) => metadata::read(source, bytes, None, workspace(source))
            .map_err(|reason| format!("authority {source:?}: {reason}"))?,
        Input::Missing => return Err(format!("authority {source:?} is missing")),
        Input::Unreadable(reason) => return Err(format!("authority {source:?}: {reason}")),
    };
    let mut result = Plan {
        schema_version: 1,
        source: source.into(),
        authored: Vec::new(),
        managed: Vec::new(),
        edits: Vec::new(),
    };
    for (path, entry) in snapshot {
        if path == source
            || options.cargo_workspace == Some(path.as_str())
            || unreleased(path, entry)
            || crate::format::id(path).is_none()
            || managed.is_some_and(|m| m.contains_key(path))
        {
            continue;
        }
        match entry {
            Input::Present(bytes) => match metadata::read(path, bytes, None, workspace(path)) {
                Ok(peer) => result
                    .authored
                    .extend(authority.compare(source, path, &peer)),
                Err(message) => {
                    result
                        .authored
                        .push(Finding::new(path, Rule::Unreadable, None, message))
                }
            },
            Input::Unreadable(reason) => {
                result
                    .authored
                    .push(Finding::new(path, Rule::Unreadable, None, reason.clone()))
            }
            Input::Missing => (),
        }
    }
    if let Some(paths) = managed {
        for (path, kind) in paths {
            let renderer = metadata::Renderer::parse(kind)?;
            let current = input(path);
            if let Input::Unreadable(reason) = current {
                return Err(format!("managed output {path:?}: {reason}"));
            }
            if let Input::Present(bytes) = current
                && !renderer.permits_replacing_existing(bytes, options.migrate_codemeta)
            {
                return Err(format!(
                    "managed output {path:?} is CodeMeta 4.0, use codemeta-4.0 or explicitly migrate to codemeta-3.0"
                ));
            }
            let bytes = renderer
                .render(&authority)
                .map_err(|e| format!("render {path:?}: {e}"))?;
            if bytes.len() > MAX_BYTES {
                return Err(format!("managed output {path:?} exceeds {MAX_BYTES} bytes"));
            }
            // Git's autocrlf checks files out with CRLF line ends; that is not a stale output.
            if let Input::Present(on_disk) = current
                && without_crlf(on_disk) == bytes
            {
                continue;
            }
            // Keep a file that is CRLF throughout in CRLF, so the diff and the write change only content.
            let bytes = match current {
                Input::Present(on_disk) if crlf_throughout(on_disk) => with_crlf(&bytes),
                _ => bytes,
            };
            let (message, kind) = match current {
                Input::Missing => ("managed output is missing", EditKind::Create),
                _ => (
                    "managed output differs from the authority",
                    EditKind::Replace,
                ),
            };
            result
                .managed
                .push(Finding::new(path, Rule::ExportStale, None, message.into()));
            result.edits.push(Edit {
                path: path.clone(),
                kind,
                bytes,
            });
        }
    }
    Ok(result)
}
