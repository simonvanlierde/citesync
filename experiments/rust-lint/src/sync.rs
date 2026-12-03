use crate::writer::{CffStep, parse_cff, reorder_cff_sequence, splice_cff_scalar};
use crate::{Report, crosswalk, finding};
use serde::Serialize;
use serde_json::Value;
use yaml_edit::Document as YamlDocument;

const TERMS: &[&str] = &[
    "name",
    "version",
    "author",
    "license",
    "description",
    "datePublished",
];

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
}

enum Document {
    Json(Value),
    Cff(YamlDocument, Vec<CffEdit>),
}

enum CffEdit {
    Scalar(&'static str, String),
    Reorder(&'static str, Vec<usize>),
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
                Ok(Self::Json(
                    serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?,
                ))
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
                let table: toml::Table =
                    toml::from_str(text).map_err(|e| format!("{name}: {e}"))?;
                Ok(Self::Json(
                    serde_json::to_value(table).map_err(|e| format!("{name}: {e}"))?,
                ))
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
            Self::Json(data) => {
                let target =
                    crosswalk::scalar_at_mut(data, slot).ok_or("the JSON slot disappeared")?;
                *target = Value::String(value.to_owned());
            }
            Self::Cff(_, edits) => edits.push(CffEdit::Scalar(slot, value.to_owned())),
        }
        Ok(())
    }

    fn authors(&self, format: &str) -> Result<(&'static str, Vec<Author>), String> {
        let path = crosswalk::path(format, "author")?;
        let root = path
            .strip_suffix("[]")
            .filter(|root| !root.contains(['.', ' ', '[', ']']))
            .ok_or("expected an author sequence at a single mapped key")?;
        let leaf = |term| {
            crosswalk::path(format, term)?
                .strip_prefix(path)
                .and_then(|path| path.strip_prefix('.'))
                .filter(|key| !key.contains(['.', ' ', '[', ']']))
                .ok_or_else(|| format!("{format}: unsupported author mapping path for {term}"))
        };
        let fields = [
            leaf("author.givenName")?,
            leaf("author.familyName")?,
            leaf("author.@id")?,
        ];
        let authors = match self {
            Self::Json(data) => {
                data.get(root)
                    .and_then(Value::as_array)
                    .ok_or("expected an author array")?
                    .iter()
                    .map(|author| {
                        Author::from_fields(fields.map(|field| {
                            author.get(field).and_then(Value::as_str).map(str::to_owned)
                        }))
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
            Self::Cff(doc, _) => doc
                .get_sequence(root)
                .ok_or("expected an author sequence")?
                .values()
                .map(|author| {
                    let person = author.as_mapping().ok_or("expected an author mapping")?;
                    Author::from_fields(fields.map(|field| {
                        person.get(field).and_then(|value| {
                            value
                                .as_scalar()
                                .filter(|value| !value.is_null())
                                .map(yaml_edit::Scalar::as_string)
                        })
                    }))
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        if authors.is_empty() {
            return Err("expected at least one author".into());
        }
        Ok((root, authors))
    }

    fn reorder(&mut self, slot: &'static str, permutation: Vec<usize>) -> Result<(), String> {
        match self {
            Self::Json(data) => {
                let array = data
                    .get_mut(slot)
                    .and_then(Value::as_array_mut)
                    .ok_or("the JSON author array disappeared")?;
                let mut old = std::mem::take(array)
                    .into_iter()
                    .map(Some)
                    .collect::<Vec<_>>();
                for index in permutation {
                    array.push(
                        old.get_mut(index)
                            .and_then(Option::take)
                            .ok_or("invalid author permutation")?,
                    );
                }
            }
            Self::Cff(_, edits) => edits.push(CffEdit::Reorder(slot, permutation)),
        }
        Ok(())
    }

    fn render(self, original: &str) -> Result<String, String> {
        match self {
            Self::Json(data) => {
                crate::writer::splice_json(original, &data).map_err(|e| e.to_string())
            }
            Self::Cff(_, edits) => {
                let mut text = original.to_owned();
                for edit in edits {
                    text = match edit {
                        CffEdit::Scalar(slot, value) => {
                            splice_cff_scalar(&text, &[CffStep::Key(slot)], &value)
                        }
                        CffEdit::Reorder(slot, order) => {
                            reorder_cff_sequence(&text, &[CffStep::Key(slot)], &order)
                        }
                    }
                    .map_err(|e| e.to_string())?;
                }
                Ok(text)
            }
        }
    }
}

struct Author {
    given: String,
    family: String,
    id: Option<String>,
}

impl Author {
    fn from_fields([given, family, id]: [Option<String>; 3]) -> Result<Self, String> {
        let given = value("name", &given.unwrap_or_default());
        let family = value(
            "name",
            &family.ok_or("expected a mapped author family name")?,
        );
        if family.is_empty() {
            return Err("expected a non-empty author family name".into());
        }
        let id = id
            .map(|id| crate::orcid(&Value::String(id)).ok_or("invalid author ORCID"))
            .transpose()?;
        Ok(Self { given, family, id })
    }

    fn matches(&self, other: &Self) -> bool {
        self.given == other.given
            && self.family == other.family
            && self
                .id
                .as_ref()
                .zip(other.id.as_ref())
                .is_none_or(|(a, b)| a == b)
    }

    fn shown(&self) -> String {
        let name = if self.given.is_empty() {
            self.family.clone()
        } else {
            format!("{} {}", self.given, self.family)
        };
        self.id
            .as_ref()
            .map_or_else(|| name.clone(), |id| format!("{name} ({id})"))
    }
}

fn author_order(source: &[Author], target: &[Author]) -> Result<Vec<usize>, String> {
    if source.len() != target.len() {
        return Err(
            "native author sync can reorder existing people but cannot add or remove them".into(),
        );
    }
    if source.iter().zip(target).all(|(a, b)| a.matches(b)) {
        return Ok((0..source.len()).collect());
    }
    let mut order = Vec::new();
    for author in source {
        let mut candidates = target
            .iter()
            .enumerate()
            .filter(|(_, other)| author.matches(other));
        let (index, _) = candidates
            .next()
            .ok_or("native author sync cannot change names or ORCIDs")?;
        if candidates.next().is_some() || order.contains(&index) {
            return Err("ambiguous author identity; cannot reorder safely".into());
        }
        order.push(index);
    }
    Ok(order)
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

fn numeric_version(text: &str) -> Option<Vec<&str>> {
    let body = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let mut parts = Vec::new();
    for part in body.split('.') {
        if part.is_empty() || !part.bytes().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        parts.push(part.trim_start_matches('0'));
    }
    while parts.last() == Some(&"") {
        parts.pop();
    }
    Some(parts)
}

fn value(term: &str, text: &str) -> String {
    if term == "version" {
        text.trim().into()
    } else {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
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
    let (source_name, target_name) = (filename(source_path), filename(target_path));
    if manifest(target_name) {
        return Err("native sync reads package manifests as sources but does not edit them".into());
    }
    if manifest(source_name)
        && terms
            .iter()
            .any(|term| !matches!(*term, "version" | "license"))
    {
        return Err("native sync compares only version and licence from package manifests".into());
    }
    let source = Document::parse(source_name, source_text)?;
    let mut target = Document::parse(target_name, target_text)?;
    let mut findings = Vec::new();
    for term in TERMS.iter().filter(|term| terms.contains(term)) {
        if *term == "author" {
            let (_, a) = source.authors(format(source_name))?;
            let (slot, b) = target.authors(format(target_name))?;
            let order = author_order(&a, &b)?;
            if order.iter().copied().eq(0..order.len()) {
                continue;
            }
            if write {
                target.reorder(slot, order)?;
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
            findings.push(finding(
                target_path,
                Some("author".into()),
                mismatch_rule("author")?,
                message,
            ));
            continue;
        }
        let source_key = crosswalk::path(format(source_name), term)?;
        let target_key = crosswalk::path(format(target_name), term)?;
        let Some((_, a)) = source.scalar(source_key)? else {
            return Err(format!("{source_path}: no text for {term}"));
        };
        let Some((target_slot, b)) = target.scalar(target_key)? else {
            return Err(format!("{target_path}: no existing text for {term}"));
        };
        let original_target = b.trim().to_owned();
        let normalise = |text: &str| match *term {
            "license" => licence_id(text.trim())
                .map(str::to_owned)
                .ok_or("native sync needs a single SPDX licence identifier"),
            "datePublished" => release_date(text.trim())
                .map(str::to_owned)
                .ok_or("native sync needs an ISO release date"),
            _ => Ok(value(term, text)),
        };
        let (a, b) = (normalise(&a)?, normalise(&b)?);
        if a.is_empty() || b.is_empty() || a.chars().chain(b.chars()).any(char::is_control) {
            return Err(format!("{term}: expected non-empty printable text"));
        }
        if a == b || *term == "license" && a.eq_ignore_ascii_case(&b) {
            continue;
        }
        if *term == "version" {
            let (left, right) = (numeric_version(&a), numeric_version(&b));
            if left.is_none() || right.is_none() {
                return Err("the native sync path compares dotted numeric versions only".into());
            }
            if left == right {
                continue;
            }
        }
        if write {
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
            } else {
                a.clone()
            };
            target.replace(target_slot, &replacement)?;
        }
        let rule = mismatch_rule(term)?;
        let message = format!(
            "{}, {source_path} has {}",
            preview_repr(&b),
            preview_repr(&a)
        );
        findings.push(finding(target_path, Some((*term).into()), rule, message));
    }
    let replacement = if write && !findings.is_empty() {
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
