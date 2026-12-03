use crate::people::{self, Author, AuthorEdit, AuthorSlots, YamlAuthorEdit};
use crate::writer::{CffListItem, CffStep, edit_cff_keywords, parse_cff, splice_cff_scalar};
use crate::{Report, crosswalk, dataset, finding, versions};
use serde::Serialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use yaml_edit::Document as YamlDocument;

#[path = "sync_fields.rs"]
mod fields;
use fields::RepositorySlot;
pub(crate) use fields::repository_decode;
#[cfg(not(target_arch = "wasm32"))]
#[path = "sync_gaps.rs"]
mod gaps;
#[cfg(not(target_arch = "wasm32"))]
pub use gaps::{GAP_TERMS, GapCheck};
#[path = "sync_keywords.rs"]
mod keywords;
use keywords::{Edit as KeywordEdit, Keywords};

const TERMS: &[&str] = &[
    "name",
    "version",
    "author",
    "license",
    "codeRepository",
    "description",
    "keywords",
    "datePublished",
];

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn is_repository(text: &str) -> bool {
    fields::usable_repo(text)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn validate_repo_source(path: &str, text: &str) -> Result<(), String> {
    let name = filename(path);
    Document::parse_at(name, text, None)
        .map(|_| ())
        .map_err(|error| {
            error
                .strip_prefix(&format!("{name}: "))
                .unwrap_or(&error)
                .to_owned()
        })
}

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
    #[cfg(not(target_arch = "wasm32"))]
    pub root: Option<&'a std::path::Path>,
    pub ignore: &'a [String],
    pub fill: &'a [String],
    pub dataset: bool,
    pub dataset_license: Option<&'a str>,
    pub codemeta_version: Option<&'a str>,
    pub manifest_write_terms: Option<&'a [String]>,
    pub keywords_case_sensitive: bool,
    pub keywords_ignore_separators: bool,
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
    Manifest(Box<crate::manifest_edit::Manifest>),
}

enum CffEdit {
    Scalar(&'static str, String),
    Authors(YamlAuthorEdit),
    Keywords(&'static str, usize, Vec<KeywordEdit>),
}

impl Document {
    fn parse_at(
        name: &str,
        text: &str,
        _repository: Option<(&std::path::Path, &str)>,
    ) -> Result<Self, String> {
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
            "Project.toml" | "JuliaProject.toml" => crate::julia::parse(text)
                .map(Self::Json)
                .map_err(|error| format!("{name}: {error}")),
            #[cfg(not(target_arch = "wasm32"))]
            "DESCRIPTION" => crate::r_description::parse(text)
                .map(Self::Json)
                .map_err(|error| format!("{name}: {error}")),
            #[cfg(not(target_arch = "wasm32"))]
            "pom.xml" => crate::maven::parse(text)
                .map(Self::Json)
                .map_err(|error| format!("{name}: {error}")),
            #[cfg(not(target_arch = "wasm32"))]
            "METADATA" | "PKG-INFO" => crate::core_metadata::parse(text)
                .map(Self::Json)
                .map_err(|error| format!("{name}: {error}")),
            #[cfg(not(target_arch = "wasm32"))]
            "pyproject.toml" | "Cargo.toml" | "typst.toml" => {
                let parsed = if _repository.is_some() {
                    crate::manifest_edit::Manifest::parse_at(format(name), text, _repository)
                } else {
                    crate::manifest_edit::Manifest::parse(format(name), text)
                };
                parsed
                    .map(|doc| Self::Manifest(Box::new(doc)))
                    .map_err(|e| format!("{name}: {e}"))
            }
            #[cfg(not(target_arch = "wasm32"))]
            "package.json" | "composer.json" => {
                let data: Value = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
                if !data.is_object() {
                    return Err(format!("{name}: expected an object"));
                }
                if name == "package.json"
                    && let Ok(author) = crosswalk::path("npm", "author")
                    && data.get(author).is_some_and(Value::is_array)
                {
                    return Err(
                        "unexpected shape (author holds a list, but this file takes one author)"
                            .into(),
                    );
                }
                Ok(Self::Json(data))
            }
            #[cfg(not(target_arch = "wasm32"))]
            "_extension.yml" | "_extension.yaml" => {
                crate::quarto::parse_values(text).map(Self::Json)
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
                let Some(slot) = crosswalk::populated_scalar_slot(data, path)? else {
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
                        if let Some(value) = node.as_scalar() {
                            let text = value.as_string();
                            if value.is_null() || text.is_empty() {
                                continue;
                            }
                            return Ok(Some((slot, text)));
                        }
                        if node
                            .as_sequence()
                            .is_some_and(|items| items.values().next().is_none())
                        {
                            continue;
                        }
                        return Ok(None);
                    }
                }
                Ok(None)
            }
        }
    }

    fn scalar_editable(&self, _slot: &str) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Self::Manifest(doc) = self {
            return doc.scalar_editable(_slot);
        }
        true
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

    fn comparable_scalar(
        &self,
        format: &str,
        path: &'static str,
    ) -> Result<Option<(&'static str, String)>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if format == "maven"
            && let Self::Json(data) = self
            && crosswalk::path(format, "license") == Ok(path)
        {
            return crate::maven::licence(data, path)
                .map(|license| license.map(|text| (path, text)));
        }
        self.scalar(path)
            .map(|value| value.filter(|(_, text)| format != "maven" || !text.contains("${")))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn comparison_licence(&self, format: &str) -> Result<Option<String>, String> {
        let Ok(path) = crosswalk::path(format, "license") else {
            return Ok(None);
        };
        let collect = |items: Vec<&str>| {
            let text = items
                .into_iter()
                .filter_map(licence_text)
                .collect::<Vec<_>>()
                .join(" OR ");
            (!text.is_empty()).then_some(text)
        };
        match self {
            Self::Json(data) if format == "maven" => crate::maven::licence(data, path),
            Self::Json(data) => {
                let Some(slot) = crosswalk::populated_scalar_slot(data, path)? else {
                    return Ok(None);
                };
                let Some(value) = crosswalk::scalar_at(data, slot) else {
                    return Ok(None);
                };
                Ok(if let Some(items) = value.as_array() {
                    collect(items.iter().filter_map(Value::as_str).collect())
                } else {
                    value
                        .get("text")
                        .unwrap_or(value)
                        .as_str()
                        .and_then(licence_text)
                        .map(str::to_owned)
                })
            }
            Self::Cff(doc, _) => {
                for key in path.split(" | ") {
                    let Some(node) = doc.get(key) else {
                        continue;
                    };
                    if let Some(items) = node.as_sequence() {
                        let values: Vec<String> = items
                            .values()
                            .filter_map(|value| {
                                value
                                    .as_scalar()
                                    .filter(|value| !value.is_null())
                                    .map(|value| value.as_string())
                            })
                            .collect();
                        if items.values().next().is_none() {
                            continue;
                        }
                        return Ok(collect(values.iter().map(String::as_str).collect()));
                    }
                    if let Some(value) = node.as_scalar() {
                        if value.is_null() || value.as_string().is_empty() {
                            continue;
                        }
                        return Ok(licence_text(&value.as_string()).map(str::to_owned));
                    }
                    return Ok(None);
                }
                Ok(None)
            }
            Self::Manifest(_) => self
                .scalar(path)
                .map(|value| value.and_then(|(_, text)| licence_text(&text).map(str::to_owned))),
        }
    }

    fn repository(&self, format: &str) -> Result<Option<(RepositorySlot, String)>, String> {
        let path = crosswalk::path(format, "codeRepository")?;
        match self {
            Self::Json(data) => fields::json_repository(data, path, format)
                .map(|value| value.filter(|(_, text)| format != "maven" || !text.contains("${"))),
            _ => Ok(self
                .scalar(path)?
                .filter(|(_, text)| fields::usable_repo(text))
                .map(|(slot, text)| (RepositorySlot::Scalar(slot), text))),
        }
    }

    fn set_repository(&mut self, slot: &RepositorySlot, value: String) -> Result<(), String> {
        match (self, slot) {
            (Self::Json(data), _) => slot.write_json(data, value),
            (doc, RepositorySlot::Scalar(slot)) => doc.replace(slot, &value),
            _ => Err("unsupported repository URL slot".into()),
        }
    }

    fn keywords(&self, format: &str) -> Result<Option<Vec<String>>, String> {
        let path = crosswalk::path(format, "keywords")?;
        let words = match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(doc) => return doc.keywords(path),
            Self::Json(data) => {
                match crosswalk::scalar_at(data, path.strip_suffix("[]").unwrap_or(path)) {
                    None | Some(Value::Null) => return Ok(None),
                    Some(Value::String(text)) => text
                        .split([',', '，', '、'])
                        .map(keywords::clean)
                        .collect::<Vec<_>>(),
                    Some(Value::Array(words)) => words
                        .iter()
                        .map(|word| {
                            word.as_str()
                                .map(keywords::clean)
                                .ok_or("expected an array of keyword strings")
                        })
                        .collect::<Result<_, _>>()?,
                    _ => return Err("expected text or an array of keyword strings".into()),
                }
            }
            Self::Cff(doc, _) => {
                let Some(node) = doc
                    .get(path)
                    .filter(|node| !node.as_scalar().is_some_and(|value| value.is_null()))
                else {
                    return Ok(None);
                };
                let words = node
                    .as_sequence()
                    .ok_or("expected a CFF keyword sequence")?;
                words
                    .values()
                    .map(|word| {
                        word.as_scalar()
                            .filter(|value| !value.is_null())
                            .map(|value| keywords::clean(&value.as_string()))
                            .ok_or("expected a CFF keyword scalar")
                    })
                    .collect::<Result<_, _>>()?
            }
        };
        if words
            .iter()
            .any(|word| word.is_empty() || word.chars().any(char::is_control))
        {
            return Err("keywords must be non-empty printable strings".into());
        }
        Ok((!words.is_empty()).then_some(words))
    }

    fn set_keywords(
        &mut self,
        format: &str,
        old_len: usize,
        plan: Vec<KeywordEdit>,
    ) -> Result<(), String> {
        let path = crosswalk::path(format, "keywords")?;
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(_) => {
                Err("native TOML manifest sync does not write keyword arrays".into())
            }
            Self::Json(data) => {
                let old = crosswalk::scalar_at_mut(data, path)
                    .and_then(Value::as_array_mut)
                    .filter(|words| words.len() == old_len)
                    .ok_or("writing keywords requires an existing JSON string array")?;
                let replacement = plan
                    .into_iter()
                    .map(|edit| match edit {
                        KeywordEdit::Keep(index) => {
                            old.get(index).cloned().ok_or("missing keyword index")
                        }
                        KeywordEdit::Replace(_, word) | KeywordEdit::Append(word) => {
                            Ok(word.into())
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                *old = replacement;
                Ok(())
            }
            Self::Cff(_, edits) => {
                edits.push(CffEdit::Keywords(path, old_len, plan));
                Ok(())
            }
        }
    }

    fn fill_repository(&mut self, key: &str, text: String) -> Result<(), String> {
        if let Self::Json(data) = self
            && let Some(value) = data.get(key)
            && !value.is_null()
            && !value.as_str().is_some_and(|text| text.trim().is_empty())
        {
            return Err("adding a repository URL would overwrite existing data".into());
        }
        self.fill_scalar(key, text)
    }

    fn authors(&self, format: &str) -> Result<(AuthorSlots, Vec<Author>), String> {
        self.authors_with_limit(format, false)
    }

    fn authors_with_limit(
        &self,
        format: &str,
        first_only: bool,
    ) -> Result<(AuthorSlots, Vec<Author>), String> {
        let slots = AuthorSlots::load(format)?;
        let authors = match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Manifest(_) => {
                return Err("native TOML manifest sync does not read authors".into());
            }
            Self::Json(data) => slots.read_json(data, first_only)?,
            Self::Cff(doc, _) => slots.read_cff(doc, first_only)?,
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
            Self::Cff(data, _) => data.get(key).is_some_and(|node| {
                !node.as_scalar().is_some_and(|value| value.is_null())
                    && node
                        .as_sequence()
                        .is_none_or(|items| items.values().next().is_some())
            }),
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
                        CffEdit::Keywords(slot, old_len, edits) => {
                            let mut order = Vec::new();
                            for edit in edits {
                                let item = match edit {
                                    KeywordEdit::Keep(index) => CffListItem::Existing(index),
                                    KeywordEdit::Replace(index, word) => {
                                        text = splice_cff_scalar(
                                            &text,
                                            &[CffStep::Key(slot), CffStep::Index(index)],
                                            &word,
                                        )
                                        .map_err(|error| error.to_string())?;
                                        CffListItem::Existing(index)
                                    }
                                    KeywordEdit::Append(word) => CffListItem::InsertScalar(word),
                                };
                                order.push(item);
                            }
                            if order.len() == old_len && order.iter().enumerate().all(|(index, item)| matches!(item, CffListItem::Existing(held) if *held == index)) {
                                text
                            } else {
                                edit_cff_keywords(&text, &[CffStep::Key(slot)], &order)
                                    .map_err(|error| error.to_string())?
                            }
                        }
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
        "composer.json" => "composer",
        "typst.toml" => "typst",
        "_extension.yml" | "_extension.yaml" => "quarto",
        "METADATA" | "PKG-INFO" => "pkg-info",
        "Project.toml" | "JuliaProject.toml" => "julia",
        "DESCRIPTION" => "r-description",
        "pom.xml" => "maven",
        _ => "codemeta",
    }
}

fn manifest(name: &str) -> bool {
    matches!(
        name,
        "pyproject.toml"
            | "Cargo.toml"
            | "package.json"
            | "typst.toml"
            | "_extension.yml"
            | "_extension.yaml"
            | "composer.json"
            | "METADATA"
            | "PKG-INFO"
            | "Project.toml"
            | "JuliaProject.toml"
            | "DESCRIPTION"
            | "pom.xml"
    )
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

fn same_scalar(term: &str, a: &str, b: &str) -> bool {
    a == b
        || match term {
            "license" => a.eq_ignore_ascii_case(b),
            "version" => versions::equivalent(a, b),
            "codeRepository" => fields::repository_key(a) == fields::repository_key(b),
            _ => false,
        }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn licence_text(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with('#') {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    for prefix in ["https://spdx.org/licenses/", "http://spdx.org/licenses/"] {
        if lower.starts_with(prefix) {
            let id = raw
                .get(prefix.len()..)?
                .strip_suffix('/')
                .unwrap_or(&raw[prefix.len()..]);
            if !id.is_empty() && !id.contains('/') {
                let lower = id.to_ascii_lowercase();
                for suffix in [".html", ".json"] {
                    if lower.ends_with(suffix) && id.len() > suffix.len() {
                        return id.get(..id.len() - suffix.len());
                    }
                }
                return Some(id);
            }
        }
    }
    Some(raw)
}

#[cfg(not(target_arch = "wasm32"))]
fn licence_key(text: &str) -> Vec<String> {
    let is_url = |item: &str| {
        ["http://", "https://", "ftp://", "sftp://"]
            .iter()
            .any(|prefix| {
                item.get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
            })
    };
    let grouped = text.split_whitespace().any(|word| {
        ["and", "with"]
            .iter()
            .any(|op| word.eq_ignore_ascii_case(op))
    });
    let mut parts = Vec::new();
    let mut start = 0;
    for (pos, ch) in text.char_indices() {
        if matches!(ch, 'o' | 'O')
            && text
                .get(pos..pos + 2)
                .is_some_and(|word| word.eq_ignore_ascii_case("or"))
            && pos > start
            && text[start..pos].ends_with(char::is_whitespace)
            && text[pos + 2..].starts_with(char::is_whitespace)
        {
            parts.push(text[start..pos].trim_end());
            start = pos + 2 + (text[pos + 2..].len() - text[pos + 2..].trim_start().len());
        }
    }
    parts.push(&text[start..]);
    let sole_url = parts.len() == 1 && is_url(parts[0]);
    let mut keys: Vec<String> = parts
        .into_iter()
        .map(|part| {
            let mut item = part;
            if !grouped && !sole_url {
                item = item
                    .trim_start_matches([' ', '(', '\t', '\r', '\n'])
                    .trim_end();
                let excess = item
                    .matches(')')
                    .count()
                    .saturating_sub(item.matches('(').count());
                for _ in 0..excess {
                    let Some(trimmed) = item.strip_suffix(')') else {
                        break;
                    };
                    item = trimmed.trim_end();
                }
            }
            if is_url(item) {
                item.to_owned()
            } else {
                item.to_lowercase()
            }
        })
        .collect();
    if !grouped {
        keys.sort();
    }
    keys
}

#[cfg(not(target_arch = "wasm32"))]
fn licence_equivalent(a: &str, b: &str) -> bool {
    a == b || licence_key(a) == licence_key(b)
}

fn scalar_disagreement(source: &str, left: &str, right: &str) -> String {
    format!(
        "{}, {source} has {}",
        preview_repr(right),
        preview_repr(left)
    )
}

fn author_disagreement(source: &str, left: &[Author], right: &[Author]) -> String {
    let shown = |people: &[Author]| {
        people
            .iter()
            .map(Author::shown)
            .collect::<Vec<_>>()
            .join("; ")
    };
    scalar_disagreement(source, &shown(left), &shown(right))
}

pub(super) fn licence_id(raw: &str) -> Option<&str> {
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
            "select one or more supported terms: name, version, author, license, codeRepository, description, keywords, datePublished".into(),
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
    #[cfg(not(target_arch = "wasm32"))]
    let quarto_version = if write && format(target_name) == "quarto" {
        let selected = rules.manifest_write_terms.unwrap_or_default();
        if selected.iter().any(|term| term == "author") {
            return Err(format!(
                "{target_path}: Quarto author changes need the Python writer"
            ));
        }
        selected.iter().any(|term| term == "version")
    } else {
        false
    };
    // Package imports are read-only. Quarto uses the guarded version splice below.
    let write = write
        && !matches!(
            format(target_name),
            "pkg-info" | "julia" | "r-description" | "maven" | "quarto"
        );
    let npm_author =
        target_name == "package.json" && people::supports_author_format(format(source_name));
    let toml_author = cfg!(not(target_arch = "wasm32"))
        && matches!(target_name, "pyproject.toml" | "Cargo.toml" | "typst.toml")
        && people::supports_author_format(format(source_name));
    let r_source_author = cfg!(not(target_arch = "wasm32"))
        && source_name == "DESCRIPTION"
        && people::supports_author_format(format(target_name));
    if !automatic
        && (manifest(source_name) || manifest(target_name))
        && terms.iter().any(|term| {
            !matches!(*term, "version" | "license" | "codeRepository" | "keywords")
                && !(*term == "author" && (npm_author || toml_author || r_source_author))
        })
    {
        return Err(
            "native sync compares only version, licence, repository URLs and keywords from package manifests"
                .into(),
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    let root = rules.root;
    #[cfg(target_arch = "wasm32")]
    let root: Option<&std::path::Path> = None;
    let source = Document::parse_at(
        source_name,
        source_text,
        root.map(|root| (root, source_path)),
    )?;
    let mut target = Document::parse_at(
        target_name,
        target_text,
        root.map(|root| (root, target_path)),
    )?;
    #[cfg(not(target_arch = "wasm32"))]
    if (write || quarto_version)
        && [&source, &target].into_iter().any(
            |doc| matches!(doc, Document::Manifest(manifest) if manifest.depends_on_workspace()),
        )
    {
        // Python refreshes inherited values after workspace edits in the same write.
        return Err("cross-file Cargo workspace inheritance needs the Python writer".into());
    }
    let mut findings = Vec::new();
    let mut fixed = 0;
    #[cfg(not(target_arch = "wasm32"))]
    let mut quarto_replacement = None;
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
            && !matches!(*term, "version" | "license" | "codeRepository" | "keywords")
            && !(*term == "author" && (npm_author || toml_author || r_source_author))
        {
            continue;
        }
        let manifests = (manifest(source_name), manifest(target_name));
        let rule = if *term == "keywords" && (manifests.0 || manifests.1) {
            "keywords-not-subset"
        } else {
            mismatch_rule(term)?
        };
        if rules.ignores(rule) {
            continue;
        }
        let edit = write
            && target_name != "composer.json"
            && (!manifest(target_name)
                || rules
                    .manifest_write_terms
                    .is_none_or(|names| names.iter().any(|name| name == *term)));
        if *term == "author" {
            let source_format = format(source_name);
            let target_format = format(target_name);
            #[cfg(not(target_arch = "wasm32"))]
            if r_source_author && let Document::Json(data) = &source {
                let authors = crate::r_description::authors(data)?;
                if authors.is_empty() || !target.has_authors(target_format) {
                    continue;
                }
                let Ok((slots, previous)) = target.authors(target_format) else {
                    continue;
                };
                if people::imported_names_agree(&authors, &previous, false) {
                    continue;
                }
                let message = author_disagreement(source_path, &authors, &previous);
                if edit && let Some(edits) = people::plan_same_position_renames(authors, &previous)
                {
                    target.sync_authors(slots, &previous, edits)?;
                    fixed += 1;
                }
                findings.push(finding(target_path, Some("author".into()), rule, message));
                continue;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if npm_author && let Document::Json(data) = &mut target {
                let enabled = rules
                    .manifest_write_terms
                    .is_some_and(|terms| terms.iter().any(|term| term == "author"));
                if let Some((message, changed)) =
                    plan_npm_author(source_path, &source, source_format, data, edit && enabled)?
                {
                    findings.push(finding(target_path, Some("author".into()), rule, message));
                    fixed += usize::from(changed);
                }
                continue;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if toml_author && let Document::Manifest(doc) = &mut target {
                let enabled = rules
                    .manifest_write_terms
                    .is_some_and(|terms| terms.iter().any(|term| term == "author"));
                if let Some((message, changed)) = plan_toml_authors(
                    source_path,
                    &source,
                    source_format,
                    doc,
                    target_format,
                    edit && enabled,
                )? {
                    findings.push(finding(target_path, Some("author".into()), rule, message));
                    fixed += usize::from(changed);
                }
                continue;
            }
            if automatic {
                if !source.has_authors(source_format) || !target.has_authors(target_format) {
                    continue;
                }
                if !people::supports_author_format(source_format)
                    || !people::supports_author_format(target_format)
                {
                    if !rules.ignores("not-checked") {
                        findings.push(finding(
                            target_path,
                            Some("author".into()),
                            "not-checked",
                            "native author comparisons require CFF or CodeMeta person lists".into(),
                        ));
                    }
                    continue;
                }
            }
            let left = source.authors(source_format);
            let right = target.authors(target_format);
            let (_, a) = left?;
            let (slot, b) = right?;
            if people::agree(&a, &b) {
                continue;
            }
            let message = author_disagreement(source_path, &a, &b);
            if edit {
                target.sync_authors(slot, &b, people::plan(a, &b)?)?;
                fixed += 1;
            }
            findings.push(finding(target_path, Some("author".into()), rule, message));
            continue;
        }
        if *term == "keywords" {
            if manifests == (true, true) {
                continue;
            }
            let source_format = format(source_name);
            let target_format = format(target_name);
            if automatic
                && [source_format, target_format]
                    .iter()
                    .any(|format| crosswalk::path(format, term).is_err())
            {
                continue;
            }
            let Some(left) = source.keywords(source_format)? else {
                if automatic {
                    continue;
                }
                return Err(format!("{source_path}: no text for {term}"));
            };
            let Some(right) = target.keywords(target_format)? else {
                if automatic {
                    continue;
                }
                return Err(format!("{target_path}: no existing text for {term}"));
            };
            let keywords = Keywords {
                case_sensitive: rules.keywords_case_sensitive,
                ignore_separators: rules.keywords_ignore_separators
                    || [source_format, target_format].contains(&"cargo"),
            };
            if let Some(message) = keywords.compare(
                &left,
                &right,
                (source_path, target_path),
                manifests,
                preview_repr,
            ) {
                if edit {
                    let plan = keywords.edits(&left, &right, !manifests.1, !manifests.0);
                    target.set_keywords(target_format, right.len(), plan)?;
                    fixed += 1;
                }
                findings.push(finding(target_path, Some((*term).into()), rule, message));
            }
            continue;
        }
        if *term == "codeRepository" {
            let source_format = format(source_name);
            let target_format = format(target_name);
            let fill = write && rules.fill.iter().any(|held| held == *term);
            if automatic
                && [source_format, target_format]
                    .iter()
                    .any(|format| crosswalk::path(format, term).is_err())
            {
                continue;
            }
            let left = source.repository(source_format)?;
            let right = target.repository(target_format)?;
            let Some((_, raw)) = left else {
                if automatic {
                    continue;
                }
                return Err(format!("{source_path}: no text for {term}"));
            };
            let left = fields::repository_decode(&raw, source_format);
            if left.is_empty() || left.chars().any(char::is_control) {
                return Err("repository URL must be non-empty printable text".into());
            }
            let Some((slot, raw)) = right else {
                if fill && edit {
                    let key = crosswalk::path(target_format, term)?
                        .split(" | ")
                        .next()
                        .ok_or("no repository URL slot")?;
                    target.fill_repository(key, left)?;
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
            let right = fields::repository_decode(&raw, target_format);
            if same_scalar(term, &left, &right) {
                continue;
            }
            if edit
                && (!automatic
                    || !matches!(&slot, RepositorySlot::Scalar(slot) if !target.scalar_editable(slot)))
            {
                let held = raw.trim();
                let prefix = if held.starts_with("git+") { "git+" } else { "" };
                let suffix = if held.ends_with(".git") { ".git" } else { "" };
                target.set_repository(&slot, format!("{prefix}{left}{suffix}"))?;
                fixed += 1;
            }
            let message = scalar_disagreement(source_path, &left, &right);
            findings.push(finding(target_path, Some((*term).into()), rule, message));
            continue;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if *term == "license" && [format(source_name), format(target_name)].contains(&"maven") {
            let reference = if rules.dataset
                && let Some(override_value) = rules.dataset_license
            {
                licence_text(override_value).map(str::to_owned)
            } else {
                source.comparison_licence(format(source_name))?
            };
            let target_licence = target.comparison_licence(format(target_name))?;
            if let (Some(a), Some(b)) = (&reference, &target_licence) {
                if licence_equivalent(a, b) {
                    continue;
                }
                // Compare custom URLs and alternatives without making them eligible for writes.
                let scalar_target =
                    crosswalk::path(format(target_name), term)
                        .ok()
                        .and_then(|path| {
                            target
                                .comparable_scalar(format(target_name), path)
                                .ok()
                                .flatten()
                        });
                if !edit
                    || licence_id(a).is_none()
                    || licence_id(b).is_none()
                    || scalar_target.is_none()
                {
                    findings.push(finding(
                        target_path,
                        Some((*term).into()),
                        rule,
                        scalar_disagreement(source_path, a, b),
                    ));
                    continue;
                }
            } else if automatic {
                continue;
            }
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
                Ok(path) => match source.comparable_scalar(format(source_name), path) {
                    Ok(value) => value.map(|(_, text)| text),
                    Err(message) if automatic && format(source_name) == "maven" => {
                        if !rules.ignores("not-checked") {
                            findings.push(finding(
                                target_path,
                                Some((*term).into()),
                                "not-checked",
                                format!("{source_path}: {message}"),
                            ));
                        }
                        continue;
                    }
                    Err(message) => return Err(message),
                },
                Err(_) if automatic => None,
                Err(error) => return Err(error),
            }
        };
        let Some(a) = a.filter(|text| !automatic || !text.trim().is_empty()) else {
            if automatic {
                continue;
            }
            return Err(format!("{source_path}: no text for {term}"));
        };
        let old = match target.comparable_scalar(format(target_name), target_key) {
            Ok(value) => value,
            Err(message) if automatic && format(target_name) == "maven" => {
                if !rules.ignores("not-checked") {
                    findings.push(finding(
                        target_path,
                        Some((*term).into()),
                        "not-checked",
                        message,
                    ));
                }
                continue;
            }
            Err(message) => return Err(message),
        };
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
        let import_licence = *term == "license"
            && [format(source_name), format(target_name)].contains(&"r-description");
        let decode = |text: &str| {
            normalize(term, text).or_else(|error| {
                if import_licence {
                    crate::core_metadata::licence(text)
                } else {
                    Err(error)
                }
            })
        };
        let (a, b) = (decode(&a)?, decode(&b)?);
        if a.is_empty() || b.is_empty() || a.chars().chain(b.chars()).any(char::is_control) {
            return Err(format!("{term}: expected non-empty printable text"));
        }
        if same_scalar(term, &a, &b) {
            continue;
        }
        let message = scalar_disagreement(source_path, &a, &b);
        #[cfg(not(target_arch = "wasm32"))]
        if quarto_version && *term == "version" {
            quarto_replacement = Some(
                crate::quarto::edit_version(target_text, target_slot, &original_target, &a)
                    .ok_or_else(|| {
                        format!("{target_path}: this Quarto version change needs the Python writer")
                    })?,
            );
            fixed += 1;
            findings.push(finding(target_path, Some((*term).into()), rule, message));
            continue;
        }
        let edit = edit
            && (!import_licence
                || [a.as_str(), b.as_str()]
                    .iter()
                    .all(|raw| licence_id(raw).is_some()));
        let edit = if edit && *term == "version" && format(target_name) == "typst" {
            match versions::encode_typst(&a) {
                Ok(_) => true,
                Err(_) if automatic => false,
                Err(error) => return Err(error),
            }
        } else {
            edit
        };
        if edit && (!automatic || target.scalar_editable(target_slot)) {
            let replacement = if *term == "license" {
                match format(target_name) {
                    "zenodo" if !a.eq_ignore_ascii_case("proprietary") => a.to_ascii_lowercase(),
                    "zenodo" => return Err("Zenodo needs a specific licence identifier".into()),
                    "cff-1.2.0" if target_key.split(" | ").next() != Some(target_slot)
                        || original_target.contains("://")
                        || a.eq_ignore_ascii_case("proprietary") =>
                        return Err("native CFF sync will not rewrite a licence URL or a proprietary licence".into()),
                    "codemeta" if original_target.starts_with("http") && !a.starts_with("LicenseRef-")
                        && !a.eq_ignore_ascii_case("proprietary") => format!("https://spdx.org/licenses/{a}"),
                    _ => a.clone(),
                }
            } else if *term == "version" {
                match format(target_name) {
                    "pep621" => versions::encode_pep440(&a)?,
                    "cargo" | "npm" => versions::encode_semver(&a)?,
                    "typst" => versions::encode_typst(&a)?,
                    _ => a.clone(),
                }
            } else {
                a.clone()
            };
            target.replace(target_slot, &replacement)?;
            fixed += 1;
        }
        findings.push(finding(target_path, Some((*term).into()), rule, message));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let replacement = if quarto_replacement.is_some() {
        quarto_replacement
    } else {
        replacement_text(target, target_text, fixed)?
    };
    #[cfg(target_arch = "wasm32")]
    let replacement = replacement_text(target, target_text, fixed)?;
    Ok(SyncPlan {
        report: Report {
            file: target_path,
            findings,
        },
        replacement,
        fixed,
    })
}

fn replacement_text(
    target: Document,
    original: &str,
    fixed: usize,
) -> Result<Option<String>, String> {
    (fixed > 0).then(|| target.render(original)).transpose()
}

#[cfg(not(target_arch = "wasm32"))]
fn manifest_author_leaf(kind: &str, path: &str) -> Result<Option<&'static str>, String> {
    let name = crosswalk::path(kind, "author.givenName")?;
    if crosswalk::path(kind, "author.familyName")? != name {
        return Err("expected a manifest author to have a single mapped name".into());
    }
    let relative = name
        .strip_prefix(path)
        .ok_or("expected the manifest name to be mapped relative to its author")?;
    if relative.is_empty() {
        Ok(None)
    } else {
        Ok(Some(
            relative
                .strip_prefix('.')
                .ok_or("expected a mapped author name key")?,
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn plan_toml_authors(
    source_path: &str,
    source: &Document,
    source_format: &str,
    target: &mut crate::manifest_edit::Manifest,
    target_format: &str,
    edit: bool,
) -> Result<Option<(String, bool)>, String> {
    let path = crosswalk::path(target_format, "author")?;
    let leaf = manifest_author_leaf(target_format, path)?;
    let path = path
        .strip_suffix("[]")
        .ok_or("expected a manifest author array")?;
    let previous: Vec<_> = target
        .author_names(path, leaf)?
        .into_iter()
        .filter_map(|text| people::manifest_author(text, target_format))
        .collect();
    let Ok((_, authors)) = source.authors(source_format) else {
        return Ok(None);
    };
    if previous.is_empty()
        || authors.is_empty()
        || people::manifest_names_agree(&authors, &previous, (false, true), false)
    {
        return Ok(None);
    }
    let changed = edit && previous.len() == authors.len() && {
        let agrees = |a: &Author, b: &Author| {
            people::manifest_names_agree(
                std::slice::from_ref(a),
                std::slice::from_ref(b),
                (false, true),
                false,
            )
        };
        let mut differences = authors
            .iter()
            .zip(&previous)
            .enumerate()
            .filter(|(_, (a, b))| !agrees(a, b));
        // A single replacement cannot move another author's name away from its comments.
        match (differences.next(), differences.next()) {
            (Some((index, (author, old))), None)
                if !authors
                    .iter()
                    .zip(&previous)
                    .enumerate()
                    .any(|(i, (a, b))| i != index && (agrees(author, b) || agrees(a, old))) =>
            {
                target.replace_author(path, leaf, previous.len(), index, &author.plain_name())
            }
            _ => false,
        }
    };
    Ok(Some((
        author_disagreement(source_path, &authors, &previous),
        changed,
    )))
}

#[cfg(not(target_arch = "wasm32"))]
fn plan_npm_author(
    source_path: &str,
    source: &Document,
    source_format: &str,
    target: &mut Value,
    edit: bool,
) -> Result<Option<(String, bool)>, String> {
    let slot = crosswalk::path("npm", "author")?;
    let path = crosswalk::path("npm", "author.givenName")?;
    let name = path
        .strip_prefix(slot)
        .and_then(|path| path.strip_prefix('.'))
        .filter(|name| {
            !name.is_empty()
                && !name.contains('.')
                && crosswalk::path("npm", "author.familyName") == Ok(path)
        })
        .ok_or("expected one mapped npm author name")?;
    let Some(entry) = target.get_mut(slot) else {
        return Ok(None);
    };
    let Some(name_value) = entry
        .as_str()
        .or_else(|| entry.get(name).and_then(Value::as_str))
    else {
        return Ok(None);
    };
    let Some(previous) = people::manifest_author(name_value, "npm") else {
        return Ok(None);
    };
    let Ok((_, first)) = source.authors_with_limit(source_format, true) else {
        return Ok(None);
    };
    let Some(person) = first.first() else {
        return Ok(None);
    };
    let previous = [previous];
    if people::manifest_names_agree(&first, &previous, (false, true), true) {
        return Ok(None);
    }

    let name_text = person.plain_name();
    let changed = edit
        && !name_value.contains(['<', '>', '(', ')'])
        && !name_text.contains(['<', '>', '(', ')'])
        && (entry.is_string() || entry.as_object().is_some_and(|object| object.len() == 1));
    if changed {
        let value = if entry.is_string() {
            entry
        } else {
            entry
                .get_mut(name)
                .ok_or("the npm author name disappeared")?
        };
        *value = name_text.into();
    }
    let authors = source
        .authors(source_format)
        .map_or(first, |(_, authors)| authors);
    Ok(Some((
        author_disagreement(source_path, &authors, &previous),
        changed,
    )))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_primary_json_version_does_not_move_the_selected_alias() -> Result<(), String> {
        let source = "cff-version: 1.2.0\nversion: 2.0.0\n";
        for blank in [r#""""#, "null", "[]"] {
            let target = format!(
                r#"{{"@context":"https://w3id.org/codemeta/4.0","softwareVersion": "1.0.0", "version": {blank}}}"#
            );
            let write = plan_sync(
                "CITATION.cff",
                source,
                "codemeta.json",
                &target,
                &["version"],
                true,
            )?;
            assert_eq!(write.fixed, 1);
            let expected = target.replace("1.0.0", "2.0.0");
            assert_eq!(write.replacement.as_deref(), Some(expected.as_str()));
            let repeat = plan_sync(
                "CITATION.cff",
                source,
                "codemeta.json",
                &expected,
                &["version"],
                true,
            )?;
            assert_eq!(repeat.report.exit_code(), 0);
            assert!(repeat.replacement.is_none());
        }
        Ok(())
    }

    #[test]
    fn blank_primary_cff_licence_does_not_hide_or_overwrite_the_url() -> Result<(), String> {
        let source = r#"{"@context":"https://w3id.org/codemeta/4.0","license":"https://spdx.org/licenses/Apache-2.0"}"#;
        for (blank, alias) in [
            ("''", "MIT"),
            ("''", "'https://spdx.org/licenses/MIT'"),
            ("null", "'https://spdx.org/licenses/MIT'"),
            ("[]", "'https://spdx.org/licenses/MIT'"),
        ] {
            let target = format!(
                "cff-version: 1.2.0\nlicense: {blank}\nlicense-url: {alias} # provenance\n"
            );
            let check = plan_sync(
                "codemeta.json",
                source,
                "CITATION.cff",
                &target,
                &["license"],
                false,
            )?;
            assert_eq!(check.report.findings.len(), 1);
            assert_eq!(check.report.findings[0].rule, "license-mismatch");
            assert_eq!(
                check.report.findings[0].message,
                "'MIT', codemeta.json has 'Apache-2.0'"
            );
            assert!(check.replacement.is_none());
            let write = plan_sync(
                "codemeta.json",
                source,
                "CITATION.cff",
                &target,
                &["license"],
                true,
            );
            assert!(
                matches!(write, Err(error) if error.contains("will not rewrite a licence URL"))
            );
        }
        Ok(())
    }
}
