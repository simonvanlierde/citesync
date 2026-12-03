use crate::{MAX_BYTES, crosswalk, dataset, items, orcid};
use indexmap::IndexMap;
use serde_json::{Map, Value};
use std::collections::HashSet;

const FORMAT: &str = "codemeta";
const DEFAULT_VERSION: &str = "3.0";

/// A new dataset document and the source fields omitted from it.
pub struct NewDataset {
    pub text: String,
    pub skipped: IndexMap<String, String>,
}

/// Make dataset metadata from an explicit software CodeMeta source without reading or writing files.
pub fn create_dataset(
    source: &str,
    version: Option<&str>,
    licence: Option<&str>,
) -> Result<NewDataset, String> {
    if source.len() > MAX_BYTES {
        return Err("use a metadata file smaller than 1 MB".into());
    }
    let source: Value = serde_json::from_str(source).map_err(|error| error.to_string())?;
    let data = source
        .as_object()
        .ok_or("CodeMeta source must be a mapping")?;
    if !dataset::version(data).is_some_and(supported) {
        return Err("dataset creation needs a supported software CodeMeta context".into());
    }
    if dataset::is_dataset(data) {
        return Err("dataset creation needs software CodeMeta, not an existing dataset".into());
    }
    let version = version.unwrap_or(DEFAULT_VERSION);
    if !supported(version) {
        return Err(format!("unsupported CodeMeta version {version}"));
    }

    let mut output = Map::new();
    output.insert(
        "@context".into(),
        format!("https://w3id.org/codemeta/{version}").into(),
    );
    output.insert(
        destination("resourceType")?.into(),
        "https://schema.org/Dataset".into(),
    );
    let mut skipped = IndexMap::new();
    let mut read = HashSet::new();
    read.insert("@context");
    read.insert(destination("resourceType")?);
    read.insert("type");

    for term in [
        "name",
        "description",
        "version",
        "datePublished",
        "codeRepository",
    ] {
        let path = crosswalk::path(FORMAT, term)?;
        let slot = crosswalk::scalar_slot(&source, path)?;
        if let Some(slot) = slot {
            read.insert(slot);
            let held = crosswalk::scalar_at(&source, slot);
            let value = match term {
                "version" => held.and_then(version_text),
                "datePublished" => held
                    .and_then(Value::as_str)
                    .and_then(iso_day)
                    .map(str::to_owned),
                "codeRepository" => held
                    .and_then(Value::as_str)
                    .and_then(repository)
                    .map(str::to_owned),
                _ => held.and_then(clean_text),
            };
            if let Some(text) = value {
                output.insert(destination(term)?.into(), text.into());
            } else if held.is_some_and(|value| !value.is_null()) {
                skipped.insert(
                    term.into(),
                    "not a supported plain value for dataset creation".into(),
                );
            }
        }
    }

    let licence_key = destination("license")?;
    read.insert(licence_key);
    let explicit = licence.map(str::trim).map(Value::from);
    if explicit
        .as_ref()
        .and_then(Value::as_str)
        .is_some_and(|value| value.is_empty() || value.chars().any(char::is_control))
    {
        return Err(
            "dataset licence must be a non-empty printable SPDX id, expression or URL".into(),
        );
    }
    if let Some(raw) = explicit.as_ref().or_else(|| data.get(licence_key)) {
        match licences(raw) {
            Ok(Some(value)) => {
                output.insert(licence_key.into(), value);
            }
            Ok(None) if explicit.is_some() => {
                skipped.insert(
                    "license".into(),
                    "no representable licence in the override".into(),
                );
            }
            Ok(None) => {}
            Err(reason) => {
                skipped.insert("license".into(), reason.into());
            }
        }
    }

    for term in ["author", "contributor"] {
        let fields = PersonFields::load(term)?;
        read.insert(fields.list);
        if let Some(value) = data.get(fields.list) {
            let people = fields.read_people(value, term, &mut skipped);
            if !people.is_empty() {
                output.insert(fields.list.into(), Value::Array(people));
            }
        }
    }

    let word_key = destination("keywords")?;
    read.insert(word_key);
    if let Some(value) = data.get(word_key) {
        let mut words = Vec::new();
        let mut seen = HashSet::new();
        let mut append = |text: &str| {
            if let Some(word) = clean(text)
                && seen.insert(word.to_lowercase())
            {
                words.push(Value::String(word));
            }
        };
        match value {
            Value::String(text) => text.split([',', '，', '、']).for_each(&mut append),
            Value::Array(items) => {
                for item in items {
                    if let Some(word) = item.as_str() {
                        append(word);
                    } else {
                        skipped.insert(
                            "keywords".into(),
                            "only plain keyword strings were copied".into(),
                        );
                    }
                }
            }
            Value::Null => {}
            _ => {
                skipped.insert(
                    "keywords".into(),
                    "expected text or an array of keyword strings".into(),
                );
            }
        }
        if !words.is_empty() {
            output.insert(word_key.into(), Value::Array(words));
        }
    }

    let identifier = destination("identifier")?;
    for key in data.keys().filter(|key| !read.contains(key.as_str())) {
        let message = if matches!(key.as_str(), "@id" | "id") || key == identifier {
            "the software identifier is not assumed to identify the dataset"
        } else {
            "no supported copy to the dataset"
        };
        skipped.insert(key.clone(), message.into());
    }
    let text = serde_json::to_string_pretty(&output).map_err(|error| error.to_string())? + "\n";
    if text.len() > MAX_BYTES {
        return Err("new dataset metadata exceeds 1 MB".into());
    }
    Ok(NewDataset { text, skipped })
}

fn supported(version: &str) -> bool {
    matches!(version, "2.0" | "3.0" | "3.1" | "4.0")
}

fn destination(term: &str) -> Result<&'static str, String> {
    crosswalk::path(FORMAT, term)?
        .split(" | ")
        .next()
        .filter(|key| simple_key(key))
        .ok_or_else(|| format!("{term}: expected a mapped dataset key"))
}

fn simple_key(key: &str) -> bool {
    !key.is_empty() && !key.contains(['.', ' ', '[', '|', '+'])
}

fn clean(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

fn clean_text(value: &Value) -> Option<String> {
    clean(value.as_str()?)
}

fn version_text(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.trim().into(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

fn iso_day(text: &str) -> Option<&str> {
    let text = text.trim();
    let date = text.get(..10)?;
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    if [year.len(), month.len(), day.len()] != [4, 2, 2]
        || ![year, month, day]
            .iter()
            .all(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
        || (text.len() > 10 && text.as_bytes().get(10) != Some(&b'T'))
    {
        return None;
    }
    let year: u32 = year.parse().ok()?;
    let month: u32 = month.parse().ok()?;
    let day: u32 = day.parse().ok()?;
    let limit = match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    (year > 0 && (1..=limit).contains(&day)).then_some(date)
}

fn repository(text: &str) -> Option<&str> {
    let mut url = text.trim();
    url = url.strip_prefix("git+").unwrap_or(url);
    while url.ends_with('/') || url.ends_with(".git") {
        url = url
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .trim_end();
    }
    (matches!(url.split_once("://"), Some(("http" | "https", host)) if !host.is_empty())
        && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace()))
    .then_some(url)
}

fn url(text: &str) -> bool {
    matches!(text.split_once("://"), Some((scheme, tail))
        if ["http", "https", "ftp", "sftp"].iter().any(|supported| scheme.eq_ignore_ascii_case(supported))
        && !tail.is_empty() && !text.chars().any(|ch| ch.is_control() || ch.is_whitespace()))
}

fn licences(value: &Value) -> Result<Option<Value>, &'static str> {
    let mut rendered = Vec::new();
    for raw in items(value) {
        if raw.is_null() {
            continue;
        }
        let text = if let Some(text) = raw.as_str() {
            text
        } else if let Some(text) = raw.get("text").and_then(Value::as_str) {
            text
        } else {
            return Err("expected plain licence text, an SPDX expression or a URL");
        };
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let words: Vec<_> = text.split_whitespace().collect();
        if words
            .iter()
            .any(|op| op.eq_ignore_ascii_case("and") || op.eq_ignore_ascii_case("with"))
        {
            return Err("a licence list can only say OR, not AND or WITH");
        }
        for item in words.split(|token| token.eq_ignore_ascii_case("or")) {
            let [item] = item else {
                return Err("a licence must be an SPDX identifier or a URL");
            };
            let mut item = item.trim_start_matches('(');
            let extra = item
                .matches(')')
                .count()
                .saturating_sub(item.matches('(').count());
            for _ in 0..extra {
                let Some(tail) = item.strip_suffix(')') else {
                    break;
                };
                item = tail;
            }
            rendered.push(Value::String(licence_value(item)?));
        }
    }
    Ok(match rendered.len() {
        0 => None,
        1 => rendered.pop(),
        _ => Some(Value::Array(rendered)),
    })
}

fn licence_value(item: &str) -> Result<String, &'static str> {
    let lower = item.to_ascii_lowercase();
    let spdx_url = ["https://spdx.org/licenses/", "http://spdx.org/licenses/"]
        .iter()
        .find(|prefix| lower.starts_with(*prefix));
    let raw = if let Some(prefix) = spdx_url {
        let id = item[prefix.len()..].trim_end_matches('/');
        let lower = id.to_ascii_lowercase();
        if lower.ends_with(".html") || lower.ends_with(".json") {
            &id[..id.len() - 5]
        } else {
            id
        }
    } else {
        item
    };
    if url(raw) || raw.starts_with("LicenseRef-") || raw.eq_ignore_ascii_case("proprietary") {
        Ok(raw.into())
    } else if !raw.is_empty()
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'+'))
    {
        Ok(format!("https://spdx.org/licenses/{raw}"))
    } else {
        Err("a licence must be an SPDX identifier or a URL")
    }
}

struct PersonFields {
    list: &'static str,
    kind: &'static str,
    name: &'static str,
    given: &'static str,
    family: &'static str,
    identifier: &'static str,
}

impl PersonFields {
    fn load(term: &str) -> Result<Self, String> {
        let path = crosswalk::path(FORMAT, term)?;
        let list = path
            .strip_suffix("[]")
            .filter(|list| simple_key(list))
            .ok_or("expected a mapped people list")?;
        let leaf = |suffix| {
            crosswalk::path(FORMAT, &format!("{term}.{suffix}"))?
                .strip_prefix(path)
                .and_then(|path| path.strip_prefix('.'))
                .filter(|leaf| simple_key(leaf))
                .ok_or_else(|| format!("{term}.{suffix} has no supported mapped slot"))
        };
        Ok(Self {
            list,
            kind: leaf("resourceType")?,
            name: leaf("name")?,
            given: leaf("givenName")?,
            family: leaf("familyName")?,
            identifier: leaf("@id")?,
        })
    }

    fn read_people(
        &self,
        value: &Value,
        term: &str,
        skipped: &mut IndexMap<String, String>,
    ) -> Vec<Value> {
        let Some(list) = value.as_array() else {
            skipped.insert(term.into(), "expected a mapped list of people".into());
            return Vec::new();
        };
        let mut people = Vec::new();
        for element in list {
            let Some(person) = element.as_object() else {
                skipped.insert(term.into(), "some entries were not person objects".into());
                continue;
            };
            let kind = match person.get(self.kind).or_else(|| person.get("type")) {
                None | Some(Value::Null) => "Person",
                Some(Value::String(kind)) => kind,
                Some(_) => {
                    skipped.insert(
                        term.into(),
                        "expected a single person or organization type".into(),
                    );
                    continue;
                }
            };
            if kind == "Role" {
                skipped.insert("roles".into(), "a new codemeta.json gets the people, not their CodeMeta contribution roles; the source keeps them".into());
                continue;
            }
            if !matches!(kind, "Person" | "Organization") {
                skipped.insert(
                    term.into(),
                    format!("cannot copy a {kind} entry as a person or organization"),
                );
                continue;
            }
            let mut record = Map::new();
            record.insert(self.kind.into(), kind.into());
            let name = person.get(self.name).and_then(clean_text);
            if kind == "Person" {
                let given = person.get(self.given).and_then(clean_text);
                let family = person.get(self.family).and_then(clean_text);
                let whole = name.filter(|name| {
                    (given.is_none() || family.is_none())
                        && given.as_deref().or(family.as_deref()) != Some(name.as_str())
                });
                for (key, held) in [
                    (self.given, given),
                    (self.family, family),
                    (self.name, whole),
                ] {
                    if let Some(value) = held {
                        record.insert(key.into(), value.into());
                    }
                }
                if let Some(id) = person
                    .get(self.identifier)
                    .and_then(orcid)
                    .or_else(|| person.get("id").and_then(orcid))
                {
                    record.insert(
                        self.identifier.into(),
                        format!("https://orcid.org/{id}").into(),
                    );
                } else if person.contains_key(self.identifier) || person.contains_key("id") {
                    skipped.insert(
                        term.into(),
                        "only an ORCID is copied as a person identifier".into(),
                    );
                }
            } else if let Some(name) = name {
                record.insert(self.name.into(), name.into());
            }
            if record.len() == 1 {
                skipped.insert(
                    term.into(),
                    "an entry held no supported name or ORCID".into(),
                );
                continue;
            }
            if person.keys().any(|key| {
                ![
                    self.kind,
                    self.name,
                    self.given,
                    self.family,
                    self.identifier,
                    "type",
                    "id",
                ]
                .contains(&key.as_str())
            }) {
                skipped
                    .entry(term.into())
                    .or_insert_with(|| "only mapped names and ORCIDs were copied".into());
            }
            people.push(Value::Object(record));
        }
        people
    }
}

/// Generate a dataset document in Wasm without filesystem access.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn create_dataset_json(request: &str) -> Result<String, wasm_bindgen::JsError> {
    #[derive(serde::Deserialize)]
    struct Request {
        source: String,
        version: Option<String>,
        licence: Option<String>,
    }
    let request: Request = serde_json::from_str(request)?;
    let dataset = create_dataset(
        &request.source,
        request.version.as_deref(),
        request.licence.as_deref(),
    )
    .map_err(|message| wasm_bindgen::JsError::new(&message))?;
    let skipped = dataset
        .skipped
        .into_iter()
        .map(|(term, reason)| serde_json::json!({ "term": term, "reason": reason }))
        .collect::<Vec<_>>();
    serde_json::to_string(&serde_json::json!({ "text": dataset.text, "skipped": skipped }))
        .map_err(Into::into)
}
