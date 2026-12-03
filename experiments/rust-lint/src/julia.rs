#[cfg(not(target_arch = "wasm32"))]
use crate::people::Author;
use crate::{Report, crosswalk, orcid, unreadable};
use serde_json::Value;

pub(super) struct Error {
    message: String,
    offset: Option<usize>,
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self {
            message: message.into(),
            offset: None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

impl Error {
    pub(super) fn report<'a>(self, file: &'a str, text: &str) -> Report<'a> {
        let mut report = unreadable(file, self.message);
        if let Some(prefix) = self.offset.and_then(|offset| text.get(..offset)) {
            report.findings[0].line =
                Some(prefix.bytes().filter(|byte| *byte == b'\n').count() + 1);
            report.findings[0].column =
                Some(prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1);
        }
        report
    }
}

fn table(text: &str) -> Result<toml::Table, Error> {
    if text.starts_with('\u{feff}') {
        return Err("starts with a byte order mark: save it as UTF-8 without one".into());
    }
    toml::from_str(text).map_err(|error| Error {
        message: error.message().into(),
        offset: error.span().map(|range| range.start),
    })
}

pub(super) fn parse(text: &str) -> Result<Value, Error> {
    validate(table(text)?)
}

fn validate(table: toml::Table) -> Result<Value, Error> {
    let data = serde_json::to_value(table).map_err(|error| Error {
        message: error.to_string(),
        offset: None,
    })?;
    for term in ["name", "version"] {
        let path = crosswalk::path("julia", term).map_err(|error| Error {
            message: error,
            offset: None,
        })?;
        text_field(&data, path, "")?;
    }
    if let Some(uuid) = text_field(&data, "uuid", "")? {
        let uuid = uuid.replace("urn:", "").replace("uuid:", "");
        let uuid = uuid.trim_matches(['{', '}']).replace('-', "");
        if uuid.len() != 32 || !uuid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("uuid must be a Julia package UUID".into());
        }
    }
    let fields = author_slots()?;
    if let Some(raw) = data.get(fields.list) {
        for entry in raw
            .as_array()
            .ok_or("authors must be an array of names or CFF person/entity tables")?
        {
            validate_author(entry, &fields)?;
        }
    }
    Ok(data)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn playground_lint<'a>(file: &'a str, text: &str) -> Option<Report<'a>> {
    // Rust accepts TOML 1.1. Leave new escape, inline-table and time syntax to Python.
    if text.contains(['\\', '{', '\r']) {
        return None;
    }
    fn no_times(value: &toml::Value) -> bool {
        match value {
            toml::Value::Datetime(_) => false,
            toml::Value::Array(values) => values.iter().all(no_times),
            toml::Value::Table(values) => values.values().all(no_times),
            _ => true,
        }
    }
    let table = table(text).ok()?;
    if !table.values().all(no_times) {
        return None;
    }
    validate(table).ok()?;
    Some(Report {
        file,
        findings: Vec::new(),
    })
}

fn text_field<'a>(node: &'a Value, key: &str, prefix: &str) -> Result<Option<&'a str>, Error> {
    node.get(key)
        .map(|value| {
            value.as_str().map(str::trim).ok_or_else(|| Error {
                message: format!("{prefix}{key} must be text"),
                offset: None,
            })
        })
        .transpose()
}

struct Slots {
    list: &'static str,
    given: &'static str,
    family: &'static str,
    id: &'static str,
    entity: &'static str,
}

fn author_slots() -> Result<Slots, Error> {
    let path = |format, term| {
        crosswalk::path(format, term).map_err(|message| Error {
            message,
            offset: None,
        })
    };
    let list = path("julia", "author")?;
    let key = |format, parent, term| -> Result<&'static str, Error> {
        path(format, term)?
            .strip_prefix(parent)
            .and_then(|path| path.strip_prefix('.'))
            .ok_or_else(|| "expected a mapped Julia author field".into())
    };
    Ok(Slots {
        list: list
            .strip_suffix("[]")
            .ok_or("expected a mapped Julia author sequence")?,
        given: key("julia", list, "author.givenName")?,
        family: key("julia", list, "author.familyName")?,
        id: key("julia", list, "author.@id")?,
        entity: key(
            "cff-preferred",
            path("cff-preferred", "author")?,
            "author.name",
        )?,
    })
}

fn validate_author(entry: &Value, slots: &Slots) -> Result<(), Error> {
    if let Some(name) = entry.as_str() {
        return (!strip_email(name).is_empty())
            .then_some(())
            .ok_or_else(|| "author must have a name".into());
    }
    let table = entry
        .as_object()
        .ok_or("author must be a name or CFF person/entity table")?;
    let named = [slots.given, slots.family, slots.entity];
    for key in table.keys().map(String::as_str).filter(|key| {
        named.contains(key) || [slots.id, "name-particle", "name-suffix"].contains(key)
    }) {
        text_field(entry, key, "author ")?;
    }
    let has = |key| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    if has(slots.entity) && (has(slots.given) || has(slots.family)) {
        return Err("author must be a CFF person or entity, not both".into());
    }
    if !named.iter().any(|key| has(*key)) {
        return Err("author table needs a name".into());
    }
    if has(slots.id) && entry.get(slots.id).and_then(orcid).is_none() {
        return Err("author ORCID must be an ORCID iD or URL".into());
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn authors(data: &Value) -> Vec<Author> {
    let Ok(slots) = author_slots() else {
        return Vec::new();
    };
    data.get(slots.list)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            if let Some(raw) = entry.as_str() {
                return Author::new(None, Some(strip_email(raw).into()), None).ok();
            }
            let text = |key| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            };
            let given = text(slots.given).map(str::to_owned);
            let entity = text(slots.entity).is_some();
            let family = [
                text("name-particle"),
                text(slots.family).or_else(|| text(slots.entity)),
                text("name-suffix"),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            let id = entry.get(slots.id).and_then(orcid);
            if family.is_empty() {
                return crate::people::given_only(given, id).ok();
            }
            Author::new(given, Some(family), id)
                .ok()
                .map(|author| author.with_entity_kind(entity))
        })
        .collect()
}

pub(super) fn strip_email(text: &str) -> &str {
    let text = text.trim();
    if let Some((name, email)) = text
        .strip_suffix('>')
        .and_then(|text| text.rsplit_once('<'))
        && !email.is_empty()
        && !email.contains('>')
    {
        name.trim_end()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_defers_toml_syntax_and_validation_differences() {
        let file = "JuliaProject.toml";
        assert!(playground_lint(file, "name = 'LensGauge'\n[deps]\nOptics = 'example'").is_some());
        for text in [
            "authors = [1]",
            "authors = [{ name = 'Lens Laboratory' }]",
            "name = \"Lens\\x47auge\"",
            "name = 'LensGauge'\n[extra]\ntime = 09:00",
            "name = 'LensGauge'\r",
            "\u{feff}name = 'LensGauge'",
        ] {
            assert!(playground_lint(file, text).is_none(), "{text}");
        }
    }
}
