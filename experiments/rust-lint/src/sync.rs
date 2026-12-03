use crate::people::{self, Author, AuthorEdit, AuthorSlots, YamlAuthorEdit};
use crate::writer::{CffStep, parse_cff, splice_cff_scalar};
use crate::{Report, crosswalk, dataset, finding, versions};
use serde::Serialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use yaml_edit::Document as YamlDocument;

const TERMS: &[&str] = &[
    "name",
    "version",
    "author",
    "license",
    "description",
    "datePublished",
];

pub fn supported_terms() -> &'static [&'static str] {
    TERMS
}

pub fn supports_term(term: &str) -> bool {
    TERMS.contains(&term)
}

fn mismatch_rule(term: &str) -> Result<&'static str, String> {
    crate::CATALOG
        .mismatch
        .get(term)
        .map(String::as_str)
        .ok_or_else(|| format!("no comparison rule for {term}"))
}

/// A pure edit plan. The caller decides whether to persist a replacement.
#[derive(Serialize)]
pub struct SyncPlan<'a> {
    pub report: Report<'a>,
    pub replacement: Option<String>,
    #[serde(skip)]
    pub fixed: usize,
}

/// Additional policy for a repository-managed pair. The browser's explicit writer
/// does not discover files or read config.
#[derive(Default)]
pub struct SyncRules<'a> {
    pub ignore: &'a [String],
    pub fill: &'a [String],
    pub dataset: bool,
    pub dataset_license: Option<&'a str>,
    pub codemeta_version: Option<&'a str>,
    pub manifest_write_terms: Option<&'a [String]>,
}

impl SyncRules<'_> {
    fn ignores(&self, rule: &str) -> bool {
        self.ignore.iter().any(|held| held == rule)
    }
}

enum Document {
    Json(Value),
    Cff(YamlDocument, Vec<CffEdit>),
    #[cfg(not(target_arch = "wasm32"))]
    Manifest(crate::manifest_edit::Manifest),
}

enum CffEdit {
    Scalar(&'static str, String),
    Authors(YamlAuthorEdit),
}

impl Document {
    fn parse(name: &str, text: &str) -> Result<Self, String> {
        if text.len() > crate::MAX_BYTES {
            return Err(format!("{name}: use a metadata file smaller than 1 MB"));
        }
        match name {
            "codemeta.json" | "dataset.codemeta.json" => {
                let report = crate::lint(name, text.as_bytes());
                if let Some(problem) = report.findings.iter().find(|f| f.rule == "unreadable") {
                    return Err(format!("{name}: {}", problem.message));
                }
                let data: Value = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
                if data.as_object().and_then(dataset::version).is_none() {
                    return Err(format!("{name}: expected a CodeMeta context"));
                }
                Ok(Self::Json(data))
            }
            ".zenodo.json" => {
                let data: Value = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
                if !data.is_object() {
                    return Err(format!("{name}: expected an object"));
                }
                Ok(Self::Json(data))
            }
            #[cfg(not(target_arch = "wasm32"))]
            "pyproject.toml" | "Cargo.toml" => {
                crate::manifest_edit::Manifest::parse(format(name), text)
                    .map(Self::Manifest)
                    .map_err(|e| format!("{name}: {e}"))
            }
            #[cfg(not(target_arch = "wasm32"))]
            "package.json" => {
                let data: Value = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
                if !data.is_object() {
                    return Err(format!("{name}: expected an object"));
                }
                Ok(Self::Json(data))
            }
            "CITATION.cff" => {
                let text = text.strip_prefix('\u{feff}').unwrap_or(text);
                let doc = parse_cff(text).map_err(|e| format!("{name}: {e}"))?;
                if doc.as_mapping().is_none()
                    || doc.get_string("cff-version").as_deref() != Some("1.2.0")
                {
                    return Err(format!("{name}: expected one CFF 1.2.0 mapping"));
                }
                Ok(Self::Cff(doc, Vec::new()))
            }
            _ => Err(format!(
                "{name}: expected a CodeMeta, Zenodo or CFF citation file"
            )),
        }
    }

    fn scalar(&self, path: &'static str) -> Result<Option<(&'static str, String)>, String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(doc) => doc.scalar(path),
            Self::Json(data) => {
                let Some(slot) = crosswalk::scalar_slot(data, path)? else {
                    return Ok(None);
                };
                Ok(crosswalk::scalar_at(data, slot)
                    .and_then(Value::as_str)
                    .map(|text| (slot, text.to_owned())))
            }
            Self::Cff(doc, _) => {
                let root = doc.as_mapping().ok_or("expected a CFF mapping")?;
                for slot in path.split(" | ") {
                    if slot.contains(['.', '[', ']', '+']) {
                        return Err(format!("the path {slot:?} is not a top-level CFF scalar"));
                    }
                    if let Some(node) = root.get(slot) {
                        return Ok(node
                            .as_scalar()
                            .filter(|value| !value.is_null())
                            .map(|value| (slot, value.as_string())));
                    }
                }
                Ok(None)
            }
        }
    }

    fn replace(&mut self, slot: &'static str, value: &str) -> Result<(), String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(doc) => doc.replace(slot, value)?,
            Self::Json(data) => {
                let target =
                    crosswalk::scalar_at_mut(data, slot).ok_or("the JSON slot disappeared")?;
                *target = Value::String(value.to_owned());
            }
            Self::Cff(_, edits) => edits.push(CffEdit::Scalar(slot, value.to_owned())),
        }
        Ok(())
    }

    fn authors(&self, format: &str) -> Result<(AuthorSlots, Vec<Author>), String> {
        let slots = AuthorSlots::load(format)?;
        let authors = match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(_) => {
                return Err("native TOML manifest sync does not read authors".into());
            }
            Self::Json(data) => slots.read_json(data)?,
            Self::Cff(doc, _) => slots.read_cff(doc)?,
        };
        Ok((slots, authors))
    }

    fn sync_authors(
        &mut self,
        slots: AuthorSlots,
        previous: &[Author],
        edits: Vec<AuthorEdit>,
    ) -> Result<(), String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(_) => Err("native TOML manifest sync does not edit authors".into()),
            Self::Json(data) => people::apply_json(data, slots, edits),
            Self::Cff(_, queue) => {
                queue.push(CffEdit::Authors(YamlAuthorEdit::new(
                    slots, previous, edits,
                )?));
                Ok(())
            }
        }
    }

    fn has_authors(&self, fmt: &str) -> bool {
        let Some(key) = crosswalk::path(fmt, "author")
            .ok()
            .and_then(|path| path.strip_suffix("[]"))
        else {
            return false;
        };
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(_) => false,
            Self::Json(data) => data.get(key).is_some_and(|value| {
                !value.is_null() && !value.as_array().is_some_and(Vec::is_empty)
            }),
            Self::Cff(data, _) => data.get(key).is_some(),
        }
    }

    fn fill_scalar(&mut self, key: &str, text: String) -> Result<(), String> {
        if key.contains(['.', ' ', '[', ']']) || text.is_empty() {
            return Err("cannot add an empty or nested field".into());
        }
        if let Self::Json(Value::Object(data)) = self {
            data.insert(key.into(), Value::String(text));
            Ok(())
        } else {
            Err("filling a missing scalar is only supported in JSON citation files".into())
        }
    }

    fn render(self, original: &str) -> Result<String, String> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(doc) => doc.render(),
            Self::Json(data) => {
                crate::writer::splice_json(original, &data).map_err(|e| e.to_string())
            }
            Self::Cff(_, edits) => {
                let mut text = original.to_owned();
                for edit in edits {
                    text = match edit {
                        CffEdit::Scalar(slot, value) => {
                            splice_cff_scalar(&text, &[CffStep::Key(slot)], &value)
                                .map_err(|error| error.to_string())?
                        }
                        CffEdit::Authors(authors) => authors.render(text)?,
                    };
                }
                Ok(text)
            }
        }
    }
}

fn filename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn format(name: &str) -> &str {
    match name {
        "CITATION.cff" => "cff-1.2.0",
        ".zenodo.json" => "zenodo",
        "pyproject.toml" => "pep621",
        "Cargo.toml" => "cargo",
        "package.json" => "npm",
        _ => "codemeta",
    }
}

fn manifest(name: &str) -> bool {
    matches!(name, "pyproject.toml" | "Cargo.toml" | "package.json")
}

fn value(term: &str, text: &str) -> String {
    if term == "version" {
        text.trim().into()
    } else {
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        collapsed.nfc().collect()
    }
}

fn normalize(term: &str, text: &str) -> Result<String, String> {
    match term {
        "license" => licence_id(text.trim())
            .map(str::to_owned)
            .ok_or_else(|| "native sync needs a single SPDX licence identifier".into()),
        "datePublished" => release_date(text.trim())
            .map(str::to_owned)
            .ok_or_else(|| "native sync needs an ISO release date".into()),
        _ => Ok(value(term, text)),
    }
}

fn licence_id(raw: &str) -> Option<&str> {
    let lower = raw.to_ascii_lowercase();
    let mut id = raw;
    for prefix in ["https://spdx.org/licenses/", "http://spdx.org/licenses/"] {
        if lower.starts_with(prefix) {
            id = raw.get(prefix.len()..)?.trim_end_matches('/');
            let lower = id.to_ascii_lowercase();
            if lower.ends_with(".html") || lower.ends_with(".json") {
                id = id.get(..id.len() - 5)?;
            }
            break;
        }
    }
    (!id.is_empty()
        && id
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'.' | b'+')))
    .then_some(id)
}

fn release_date(raw: &str) -> Option<&str> {
    let date = raw.get(..10)?;
    let [year, month, day] = date.split('-').collect::<Vec<_>>().try_into().ok()?;
    if year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || ![year, month, day]
            .into_iter()
            .all(|part: &str| part.bytes().all(|ch| ch.is_ascii_digit()))
        || (raw.len() != 10 && !raw.get(10..)?.starts_with('T'))
    {
        return None;
    }
    let year: u32 = year.parse().ok()?;
    let month: u32 = month.parse().ok()?;
    let day: u32 = day.parse().ok()?;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => return None,
    };
    (year > 0 && day > 0 && day <= days).then_some(date)
}

fn preview_repr(value: &str) -> String {
    let mut repr: String = value.chars().take(81).collect();
    if repr.chars().count() > 80 {
        repr = repr.chars().take(77).collect::<String>() + "...";
    }
    if repr.contains('\'') && !repr.contains('"') {
        return serde_json::Value::String(repr).to_string();
    }
    format!("'{}'", repr.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Check selected fields between two existing citation files and optionally prepare a lossless edit.
/// The native CLI and Wasm can use the same plan without either one owning the filesystem.
pub fn plan_sync<'a>(
    source_path: &str,
    source_text: &str,
    target_path: &'a str,
    target_text: &str,
    terms: &[&str],
    write: bool,
) -> Result<SyncPlan<'a>, String> {
    if terms.is_empty() || terms.iter().any(|term| !TERMS.contains(term)) {
        return Err(
            "select one or more supported terms: name, version, author, license, description, datePublished".into(),
        );
    }
    plan_repo_sync(
        source_path,
        source_text,
        target_path,
        target_text,
        terms,
        write,
        &SyncRules::default(),
    )
}

/// Plan a project comparison. An empty selection uses all mapped terms this
/// engine can compare, without requiring every file to hold every field.
pub fn plan_repo_sync<'a>(
    source_path: &str,
    source_text: &str,
    target_path: &'a str,
    target_text: &str,
    terms: &[&str],
    write: bool,
    rules: &SyncRules<'_>,
) -> Result<SyncPlan<'a>, String> {
    let automatic = terms.is_empty();
    let terms = if automatic { TERMS } else { terms };
    let source_name = filename(source_path);
    let target_name = if rules.dataset {
        "dataset.codemeta.json"
    } else {
        filename(target_path)
    };
    if !automatic
        && (manifest(source_name) || manifest(target_name))
        && terms
            .iter()
            .any(|term| !matches!(*term, "version" | "license"))
    {
        return Err("native sync compares only version and licence from package manifests".into());
    }
    let source = Document::parse(source_name, source_text)?;
    let mut target = Document::parse(target_name, target_text)?;
    let mut findings = Vec::new();
    let mut fixed = 0;
    if matches!(target_name, "codemeta.json" | "dataset.codemeta.json")
        && let Document::Json(Value::Object(data)) = &mut target
    {
        if let Some(expected) = rules.codemeta_version
            && let Some(actual) = dataset::version(data)
            && actual != expected
            && !rules.ignores("context-mismatch")
        {
            findings.push(finding(
                target_path,
                Some("@context".into()),
                "context-mismatch",
                format!("{actual}, configured {expected}"),
            ));
            if write {
                dataset::update_context(data, expected);
                fixed += 1;
            }
        }
        if rules.dataset && !dataset::is_dataset(data) && !rules.ignores("dataset-type-mismatch") {
            findings.push(finding(
                target_path,
                Some("@type".into()),
                "dataset-type-mismatch",
                "expected Dataset".into(),
            ));
            if write {
                dataset::mark_dataset(data);
                fixed += 1;
            }
        }
    }
    for term in TERMS.iter().filter(|term| {
        terms.contains(term) || (write && rules.fill.iter().any(|fill| fill == **term))
    }) {
        if (manifest(source_name) || manifest(target_name))
            && !matches!(*term, "version" | "license")
        {
            continue;
        }
        let rule = mismatch_rule(term)?;
        if rules.ignores(rule) {
            continue;
        }
        let edit = write
            && target_name != "package.json"
            && (!manifest(target_name)
                || rules
                    .manifest_write_terms
                    .is_none_or(|names| names.iter().any(|name| name == *term)));
        if *term == "author" {
            let left = source.authors(format(source_name));
            let right = target.authors(format(target_name));
            if automatic
                && (!source.has_authors(format(source_name))
                    || !target.has_authors(format(target_name)))
            {
                continue;
            }
            let (_, a) = left?;
            let (slot, b) = right?;
            if people::agree(&a, &b) {
                continue;
            }
            let shown = |people: &[Author]| {
                people
                    .iter()
                    .map(Author::shown)
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            let message = format!(
                "{}, {source_path} has {}",
                preview_repr(&shown(&b)),
                preview_repr(&shown(&a))
            );
            if edit {
                target.sync_authors(slot, &b, people::plan(a, &b)?)?;
                fixed += 1;
            }
            findings.push(finding(target_path, Some("author".into()), rule, message));
            continue;
        }
        let source_key = crosswalk::path(format(source_name), term);
        let target_key = crosswalk::path(format(target_name), term);
        let fill = write && rules.fill.iter().any(|held| held == *term);
        let target_key = match target_key {
            Ok(path) => path,
            Err(_) if automatic && !fill => continue,
            Err(error) => return Err(error),
        };
        let override_value = if rules.dataset && *term == "license" {
            rules.dataset_license
        } else {
            None
        };
        let a = if let Some(text) = override_value {
            Some(text.to_owned())
        } else {
            match source_key {
                Ok(path) => source.scalar(path)?.map(|(_, text)| text),
                Err(_) if automatic => None,
                Err(error) => return Err(error),
            }
        };
        let Some(a) = a else {
            if automatic && !fill {
                continue;
            }
            return Err(format!("{source_path}: no text for {term}"));
        };
        let old = target.scalar(target_key)?;
        let existing_slot = old.as_ref().map(|(slot, _)| *slot);
        let Some((target_slot, b)) = old.filter(|(_, text)| !text.trim().is_empty()) else {
            if fill {
                let key = existing_slot
                    .unwrap_or_else(|| target_key.split(" | ").next().unwrap_or(target_key));
                let text = normalize(term, &a)?;
                let text = if *term == "license" && target_name == ".zenodo.json" {
                    if text.eq_ignore_ascii_case("proprietary") {
                        return Err("Zenodo needs a specific licence identifier".into());
                    }
                    text.to_ascii_lowercase()
                } else {
                    text
                };
                target.fill_scalar(key, text)?;
                findings.push(finding(
                    target_path,
                    Some((*term).into()),
                    "required-field-missing",
                    "selected field was missing".into(),
                ));
                fixed += 1;
            } else if !automatic {
                return Err(format!("{target_path}: no existing text for {term}"));
            }
            continue;
        };
        let original_target = b.trim().to_owned();
        let (a, b) = (normalize(term, &a)?, normalize(term, &b)?);
        if a.is_empty() || b.is_empty() || a.chars().chain(b.chars()).any(char::is_control) {
            return Err(format!("{term}: expected non-empty printable text"));
        }
        if a == b || *term == "license" && a.eq_ignore_ascii_case(&b) {
            continue;
        }
        if *term == "version" && versions::equivalent(&a, &b) {
            continue;
        }
        if edit {
            let replacement = if *term == "license" {
                match format(target_name) {
                    "zenodo" if !a.eq_ignore_ascii_case("proprietary") => a.to_ascii_lowercase(),
                    "zenodo" => return Err("Zenodo needs a specific licence identifier".into()),
                    "cff-1.2.0" if original_target.contains("://") || a.eq_ignore_ascii_case("proprietary") =>
                        return Err("native CFF sync will not rewrite a licence URL or a proprietary licence".into()),
                    "codemeta" if original_target.starts_with("http") && !a.starts_with("LicenseRef-")
                        && !a.eq_ignore_ascii_case("proprietary") => format!("https://spdx.org/licenses/{a}"),
                    _ => a.clone(),
                }
            } else if *term == "version" {
                match format(target_name) {
                    "pep621" => versions::encode_pep440(&a)?,
                    "cargo" | "npm" => versions::encode_semver(&a)?,
                    _ => a.clone(),
                }
            } else {
                a.clone()
            };
            target.replace(target_slot, &replacement)?;
            fixed += 1;
        }
        let message = format!(
            "{}, {source_path} has {}",
            preview_repr(&b),
            preview_repr(&a)
        );
        findings.push(finding(target_path, Some((*term).into()), rule, message));
    }
    let replacement = if fixed > 0 {
        Some(target.render(target_text)?)
    } else {
        None
    };
    Ok(SyncPlan {
        report: Report {
            file: target_path,
            findings,
        },
        replacement,
        fixed,
    })
}

/// Build a write plan in the browser without reading or changing files.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn plan_sync_json(request: &str) -> Result<String, wasm_bindgen::JsError> {
    #[derive(serde::Deserialize)]
    struct Request {
        source_path: String,
        source_text: String,
        target_path: String,
        target_text: String,
        terms: Vec<String>,
        write: bool,
    }

    let request: Request = serde_json::from_str(request)?;
    let terms = request.terms.iter().map(String::as_str).collect::<Vec<_>>();
    let plan = plan_sync(
        &request.source_path,
        &request.source_text,
        &request.target_path,
        &request.target_text,
        &terms,
        request.write,
    )
    .map_err(|message| wasm_bindgen::JsError::new(&message))?;
    serde_json::to_string(&plan).map_err(Into::into)
}
