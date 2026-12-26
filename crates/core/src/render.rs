//! Regenerate complete managed files from the authority's mapped fields.

use crate::{
    citation_export,
    crosswalk::{path, slot},
    metadata::{self, CFF, CM3, CM4, Metadata, Person},
    normalization::writable_name,
};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;

pub(super) enum Renderer {
    Codemeta3,
    Codemeta4,
    Cff,
    Zenodo,
    Citation(&'static str),
}

fn root_slot(format: &str, term: &str) -> Result<Option<&'static str>, String> {
    Ok(slot(format, term)?.and_then(|path| path.split(" | ").next()))
}

/// The `YYYY-MM-DD` date of a full date or a datetime, the one shape CFF and Zenodo take.
pub(super) fn full_date(text: &str) -> Option<&str> {
    citation_export::date_parts(text)
        .filter(|parts| parts.len() == 3)
        .and_then(|_| text.get(..10))
}

pub(super) fn set_simple(
    root: &mut Map<String, Value>,
    key: &str,
    value: Value,
) -> Result<(), String> {
    if let Some((parent, child)) = key.split_once('.') {
        if let Some((list, predicate)) = parent.split_once('[') {
            let (field, expected) = predicate
                .strip_suffix(']')
                .and_then(|value| value.split_once('='))
                .ok_or("expected a mapped list filter")?;
            let items = root
                .entry(list)
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                .ok_or("mapped list overlaps another field")?;
            let mut item = Map::new();
            item.insert(field.into(), expected.into());
            set_simple(&mut item, child, value)?;
            items.push(item.into());
        } else {
            let node = root
                .entry(parent)
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or("mapped object overlaps another field")?;
            set_simple(node, child, value)?;
        }
    } else {
        if key.is_empty() || key.contains(['[', ']', '+', ' ']) {
            return Err("unsupported mapped write slot".into());
        }
        root.insert(key.into(), value);
    }
    Ok(())
}

pub(super) fn document(
    source: &Metadata,
    format: &str,
    incomplete: bool,
) -> Result<Map<String, Value>, String> {
    let mut body = Map::new();
    if let Some(context) = match format {
        "codemeta" => Some(CM3),
        "codemeta-4" => Some(CM4),
        _ => None,
    } {
        body.insert("@context".into(), context.into());
    }
    if format == CFF {
        body.insert("cff-version".into(), "1.2.0".into());
        body.insert(
            "message".into(),
            "If you use this software, please cite it.".into(),
        );
    }
    let kind = source.bibliography.get("resourceType").map(String::as_str);
    let dataset = matches!(kind, Some("Dataset" | "dataset"));
    if let Some(kind_slot) = root_slot(format, "resourceType")? {
        let kind = match format {
            "zenodo" | CFF => {
                if dataset {
                    "dataset"
                } else {
                    "software"
                }
            }
            "cff-preferred" => kind.ok_or("preferred citation needs a type")?,
            _ => {
                if dataset {
                    "Dataset"
                } else {
                    "SoftwareSourceCode"
                }
            }
        };
        body.insert(kind_slot.into(), kind.into());
    }
    if !incomplete
        && (!source.scalars.contains_key("name")
            || source.people.get("author").is_none_or(Vec::is_empty))
    {
        return Err(format!(
            "{} requires a source name and authors",
            match format {
                "zenodo" => "Zenodo",
                "cff-preferred" | CFF => "CFF",
                _ => "CodeMeta",
            }
        ));
    }
    for (&term, text) in &source.scalars {
        let Some(key) = root_slot(format, term)? else {
            continue;
        };
        if term == "datePublished" && matches!(format, CFF | "cff-preferred" | "zenodo") {
            if let Some(date) = full_date(text) {
                set_simple(&mut body, key, date.into())?;
            } else if format == "cff-preferred"
                && let Some([year]) = citation_export::date_parts(text).as_deref()
                && let Some(slot) = path(format, term)?
                    .split(" | ")
                    .find(|slot| *slot == "year")
            {
                set_simple(&mut body, slot, (*year).into())?;
            }
            continue;
        }
        let value = if matches!(format, CFF | "cff-preferred") && term == "license" {
            if let Some((scheme, rest)) = text.split_once("://")
                && ["https", "http", "sftp", "ftp"]
                    .iter()
                    .any(|kind| scheme.eq_ignore_ascii_case(kind))
                && !rest.is_empty()
                && !rest.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            {
                let (_, url) = path(format, term)?
                    .split_once(" | ")
                    .ok_or("no CFF license URL slot")?;
                set_simple(&mut body, url, text.as_str().into())?;
                continue;
            }
            let ids = metadata::license_alternatives(text).ok_or(
                "CFF license needs an SPDX ID, alternatives joined by OR, or a license URL",
            )?;
            match ids.as_slice() {
                [id] => (*id).into(),
                _ => json!(ids),
            }
        } else if format == "zenodo" && term == "license" {
            if !spdx::identifiers::LICENSES
                .iter()
                .any(|license| license.name.eq_ignore_ascii_case(text))
            {
                return Err("Zenodo takes one licence ID, not an expression".into());
            }
            Value::String(text.to_ascii_lowercase())
        } else if format == "zenodo" && term == "description" {
            // Zenodo reads the description as HTML.
            Value::String(
                text.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;"),
            )
        } else if format == CFF && term == "swhid" {
            Value::String(text.split(';').next().unwrap_or(text).to_owned())
        } else if format.starts_with("codemeta") && term == "license" {
            // CodeMeta types license as @id, so a bare SPDX ID would be a relative IRI.
            citation_export::schema_license(text).unwrap_or_else(|| text.as_str().into())
        } else if format.starts_with("codemeta") && term == "identifier" {
            Value::String(format!("https://doi.org/{text}"))
        } else {
            Value::String(text.clone())
        };
        if term == "swhid" && root_slot(format, "identifier")? == Some(key) {
            if let Some(prior) = body.get_mut(key) {
                *prior = Value::Array(vec![prior.clone(), value]);
            } else {
                set_simple(&mut body, key, value)?;
            }
        } else {
            set_simple(&mut body, key, value)?;
            if format == "zenodo" && term == "swhid" {
                // The SWHID archives this record's own source code; Zenodo requires a relation.
                let (list, _) = key.split_once('[').ok_or("expected a mapped list filter")?;
                if let Some(Value::Object(entry)) = body
                    .get_mut(list)
                    .and_then(Value::as_array_mut)
                    .and_then(|items| items.last_mut())
                {
                    entry.insert("relation".into(), "isIdenticalTo".into());
                }
            }
        }
    }
    for term in ["publisher", "url", "containerTitle", "volume", "issue"] {
        if let Some(value) = source.bibliography.get(term)
            && let Some(key) = root_slot(format, term)?
        {
            set_simple(&mut body, key, value.as_str().into())?;
        }
    }
    if let Some(keywords) = &source.keywords
        && let Some(key) = root_slot(format, "keywords")?
    {
        set_simple(&mut body, key, json!(keywords))?;
    }
    for (&role, people) in &source.people {
        let Some(key) = root_slot(format, role)? else {
            continue;
        };
        let key = key
            .strip_suffix("[]")
            .ok_or("expected a mapped role list")?;
        let rendered = people
            .iter()
            .map(|person| render_person(person, format, role, incomplete))
            .collect::<Result<Vec<_>, _>>()?;
        set_simple(&mut body, key, json!(rendered))?;
    }
    if format == CFF
        && let Some(preferred) = &source.preferred
    {
        let key = path(format, "preferredCitation")?;
        set_simple(
            &mut body,
            key,
            document(preferred, "cff-preferred", false)?.into(),
        )?;
    }
    if format.starts_with("codemeta")
        && let Some(preferred) = &source.preferred
    {
        let mut work = document(preferred, format, true)?;
        work.shift_remove("@context");
        if let Some(kind_slot) = root_slot(format, "resourceType")? {
            let kind = match preferred
                .bibliography
                .get("resourceType")
                .map(String::as_str)
            {
                Some("article" | "conference-paper" | "conference" | "preprint") => {
                    "ScholarlyArticle"
                }
                Some("data" | "dataset" | "database") => "Dataset",
                Some(kind) if kind.starts_with("software") => "SoftwareSourceCode",
                _ => "CreativeWork",
            };
            work.insert(kind_slot.into(), kind.into());
        }
        set_simple(&mut body, path(format, "preferredCitation")?, work.into())?;
    }
    if format == "cff-preferred"
        && let Some(pages) = source.bibliography.get("pagination")
    {
        let fields: Vec<_> = path(format, "pagination")?.split(" + ").collect();
        if let [start, end] = fields.as_slice() {
            if let Some((first, last)) = pages.split_once('–') {
                set_simple(&mut body, start, first.into())?;
                set_simple(&mut body, end, last.into())?;
            } else {
                set_simple(&mut body, start, pages.as_str().into())?;
            }
        } else {
            return Err("expected two mapped CFF pagination fields".into());
        }
    }
    Ok(body)
}

fn render_person(
    person: &Person,
    format: &str,
    role: &str,
    incomplete: bool,
) -> Result<Value, String> {
    let mut value = Map::new();
    let mut put = |suffix: &str, text: &str| -> Result<bool, String> {
        if let Some(key) = crate::crosswalk::person_slot(format, role, suffix)? {
            set_simple(&mut value, key, text.into())?;
            Ok(true)
        } else {
            Ok(false)
        }
    };
    let organization = person.kind.as_deref() == Some("Organization");
    // A file without a name slot writes the parts 0.10.0's `init` wrote, or the whole name.
    let writable = || {
        writable_name(
            person.given.as_deref(),
            person.family.as_deref(),
            person.name.as_deref(),
            organization,
        )
    };
    if format == "zenodo" {
        let name = match (organization, writable()) {
            (false, (Some(given), Some(family))) => format!("{family}, {given}"),
            _ => person
                .name
                .clone()
                .or_else(|| person.family.clone())
                .or_else(|| person.given.clone())
                .unwrap_or_default(),
        };
        put("familyName", &name)?;
    } else {
        put("resourceType", person.kind.as_deref().unwrap_or("Person"))?;
        let cff = matches!(format, CFF | "cff-preferred");
        let name_slot = crate::crosswalk::person_slot(format, role, "name")?.is_some();
        // A CFF authors entry is a person with name parts or an entity with a name, never both.
        let (given, family, name) = match (cff, organization) {
            (true, false) => {
                let (given, family) = writable();
                (given, family, None)
            }
            (true, true) if name_slot && person.name.is_some() => (None, None, person.name.clone()),
            _ => (
                person.given.clone(),
                person.family.clone(),
                person.name.clone(),
            ),
        };
        if cff && organization && !name_slot && given.is_none() && family.is_none() {
            return Err("the pinned CFF mapping has no slot for an organization author".into());
        }
        for (suffix, text) in [
            ("givenName", &given),
            ("familyName", &family),
            ("name", &name),
        ] {
            if let Some(text) = text {
                put(suffix, text)?;
            }
        }
    }
    if let Some(id) = &person.orcid {
        if format == "zenodo" {
            if !id.contains("://") {
                put("@id", id)?;
            }
        } else if id.contains("://") {
            if format.starts_with("codemeta") {
                put("@id", id)?;
            }
        } else {
            put("@id", &format!("https://orcid.org/{id}"))?;
        }
    }
    if !incomplete && value.is_empty() {
        return Err("no mapped names to render".into());
    }
    if format == "zenodo" && role == "contributor" {
        // Zenodo requires a type for each contributor. `Other` claims no role, like DataCite's contributorType.
        value.insert("type".into(), "Other".into());
    }
    Ok(value.into())
}

fn yaml_line(out: &mut String, prefix: &str, value: &Value, depth: usize) -> Result<(), String> {
    let indent = " ".repeat(depth);
    match value {
        Value::Array(items) if !items.is_empty() => {
            let _ = writeln!(out, "{indent}{prefix}");
            for item in items {
                yaml_line(out, "-", item, depth + 2)?;
            }
        }
        Value::Object(values) if !values.is_empty() => {
            let _ = writeln!(out, "{indent}{prefix}");
            for (key, value) in values {
                yaml_line(out, &format!("{key}:"), value, depth + 2)?;
            }
        }
        _ => {
            let scalar = serde_json::to_string(value).map_err(|error| error.to_string())?;
            let _ = write!(out, "{indent}{prefix} ");
            // JSON escapes only C0; YAML also refuses these raw, so escape them in its quoted form.
            for ch in scalar.chars() {
                match ch {
                    '\u{7f}'..='\u{9f}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{feff}'
                    | '\u{fffe}'
                    | '\u{ffff}' => {
                        let _ = write!(out, "\\u{:04X}", u32::from(ch));
                    }
                    _ => out.push(ch),
                }
            }
            out.push('\n');
        }
    }
    Ok(())
}

impl Renderer {
    pub(super) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "codemeta-3.0" | "codemeta" => Ok(Self::Codemeta3),
            "codemeta-4.0" => Ok(Self::Codemeta4),
            "cff" => Ok(Self::Cff),
            "zenodo" => Ok(Self::Zenodo),
            "bibtex" => Ok(Self::Citation("bibtex")),
            "ris" => Ok(Self::Citation("ris")),
            _ => Err(format!("unsupported managed renderer {value:?}")),
        }
    }

    pub(super) fn permits_replacing_existing(&self, bytes: &[u8], migrate: bool) -> bool {
        matches!(self, Self::Codemeta4)
            || matches!(self, Self::Codemeta3) && migrate
            || !serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                .is_ok_and(|doc| metadata::has_codemeta4(&doc))
    }

    pub(super) fn render(&self, source: &Metadata) -> Result<Vec<u8>, String> {
        let format = match self {
            Self::Codemeta3 => "codemeta",
            Self::Codemeta4 => "codemeta-4",
            Self::Cff => CFF,
            Self::Zenodo => "zenodo",
            Self::Citation(format) => {
                return citation_export::render(source, format)
                    .map(|result| result.text.into_bytes());
            }
        };
        let doc = document(source, format, false)?;
        let bytes = if matches!(self, Self::Cff) {
            let mut yaml = String::new();
            for (key, value) in &doc {
                yaml_line(&mut yaml, &format!("{key}:"), value, 0)?;
            }
            yaml.into_bytes()
        } else {
            json_bytes(&doc)?
        };
        let verified = metadata::read("managed", &bytes, Some(format), None)?;
        if !source.compare("authority", "output", &verified).is_empty() {
            return Err("rendered output does not agree with the authority".into());
        }
        Ok(bytes)
    }
}

pub(super) fn json_bytes(value: &impl serde::Serialize) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}
