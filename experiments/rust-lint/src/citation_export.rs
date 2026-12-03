//! Render citations from metadata records.

use crate::crosswalk::{path, resolve};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::{Value, json};
use std::fmt::Write as _;
use unicode_normalization::UnicodeNormalization;

mod datacite;
#[cfg(not(target_arch = "wasm32"))]
mod manifest;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod provider;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use manifest::{adapt as adapt_manifest, supported as supports_manifest};

const DATE_NOTE: &str = "BibTeX, CSL-JSON, APA, DataCite, RIS and EndNote: release date omitted because it is not a YYYY, YYYY-MM or YYYY-MM-DD date.";
const ROLE_NOTE: &str = "leaving out roles: no citation export has a field for CodeMeta contribution roles; codemeta.json keeps them";

#[derive(Debug, Serialize)]
pub struct CitationExport {
    pub text: String,
    pub notes: Vec<String>,
}

type Renderer = fn(&Record, bool) -> Result<String, String>;

fn renderer(format: &str) -> Option<Renderer> {
    Some(match format {
        "bibtex" => bibtex,
        "ris" => ris,
        "csl-json" => csl,
        "apa" => apa,
        "endnote" => endnote,
        "datacite" => datacite::render,
        "jsonld" => jsonld,
        _ => return None,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn supports_format(format: &str) -> bool {
    renderer(format).is_some()
}

/// Render existing metadata only. The caller owns any files or downloads.
pub fn render_metadata(
    filename: &str,
    input: &str,
    format: &str,
) -> Result<CitationExport, String> {
    let name = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    if !matches!(name, "codemeta.json" | "dataset.codemeta.json") {
        return Err("citation export requires a CodeMeta JSON file".into());
    }
    let render = renderer(format).ok_or(
        "citation export supports bibtex, ris, csl-json, apa, endnote, datacite and jsonld",
    )?;
    if input.len() > crate::MAX_BYTES {
        return Err("use a metadata file smaller than 1 MB".into());
    }
    let raw: Value = serde_json::from_str(input).map_err(|error| error.to_string())?;
    let object = raw.as_object().ok_or("CodeMeta requires a JSON object")?;
    if !matches!(
        crate::dataset::version(object),
        Some("2.0" | "3.0" | "3.1" | "4.0")
    ) {
        return Err("expected a supported CodeMeta context".into());
    }
    let dataset = crate::dataset::is_dataset(object);
    if name == "dataset.codemeta.json" && !dataset {
        return Err("expected the CodeMeta record to declare Dataset".into());
    }
    let record = Record::read(&raw, format)?;
    render_record(render, &record, dataset, format)
}

fn render_record(
    render: Renderer,
    record: &Record,
    dataset: bool,
    format: &str,
) -> Result<CitationExport, String> {
    let mut notes = Vec::new();
    if record.invalid_date && format != "jsonld" {
        notes.push(DATE_NOTE.into());
    }
    if record.roles {
        notes.push(ROLE_NOTE.into());
    }
    let text = render(record, dataset)?;
    Ok(CitationExport { text, notes })
}

fn mapped<'a>(record: &'a Value, term: &str) -> Result<Option<&'a Value>, String> {
    mapped_in(record, path("codemeta", term)?)
}

fn mapped_in<'a>(record: &'a Value, slot: &str) -> Result<Option<&'a Value>, String> {
    for alternative in slot.split(" | ") {
        let value = resolve(record, alternative)?.into_iter().find(|value| {
            !value.is_null()
                && value.as_str() != Some("")
                && !value.as_array().is_some_and(Vec::is_empty)
        });
        if value.is_some() {
            return Ok(value);
        }
    }
    Ok(None)
}

struct Person {
    name: String,
    given: String,
    family: String,
    organization: bool,
    orcid: Option<String>,
}

struct Record {
    title: String,
    version: String,
    authors: Vec<Person>,
    contributors: Vec<Person>,
    doi: String,
    swhid: String,
    repo: String,
    license: String,
    description: String,
    keywords: Vec<String>,
    date: Option<Vec<u32>>,
    invalid_date: bool,
    date_source: String,
    publisher: String,
    publisher_unusable: bool,
    roles: bool,
}

impl Record {
    fn read(value: &Value, format: &str) -> Result<Self, String> {
        let record = Self::read_mapped(value, format, "codemeta")?;
        if record.title.is_empty() {
            return Err(if format == "datacite"
                && mapped(value, "name")?
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.trim().is_empty())
            {
                "no file gives a title, which DataCite requires"
            } else {
                "no file gives a title, which a citation needs"
            }
            .into());
        }
        Ok(record)
    }

    fn read_mapped(value: &Value, render_format: &str, format: &str) -> Result<Self, String> {
        let xml = render_format == "datacite";
        let jsonld = render_format == "jsonld";
        let ordinary = |value| decode_text(value, xml);
        let number = |value| decode_number(value, xml);
        let cff = matches!(format, "cff-1.2.0" | "cff-preferred");
        let zenodo = format == "zenodo";
        let other = !cff && !matches!(format, "codemeta" | "zenodo");
        let field = |term| match path(format, term) {
            #[cfg(not(target_arch = "wasm32"))]
            Ok(slot) if other && term == "codeRepository" => Ok(manifest::repository(value, slot)?
                .filter(|node| {
                    format != "maven" || node.as_str().is_some_and(crate::maven::literal)
                })),
            #[cfg(not(target_arch = "wasm32"))]
            Ok(slot) if format == "maven" && term != "license" => Ok(mapped_in(value, slot)?
                .filter(|node| node.as_str().is_none_or(crate::maven::literal))),
            Ok(slot) => mapped_in(value, slot),
            Err(_) if other || ((cff || zenodo) && term == "publisher") => Ok(None),
            Err(error) => Err(error),
        };
        let title = ordinary(field("name")?);
        let date_value = field("datePublished")?;
        let date = if xml {
            date_value
                .and_then(Value::as_str)
                .map_or_else(|| string_or_number(date_value), |text| text.trim().into())
        } else {
            string_or_number(date_value)
        };
        let parsed = date_parts(&date);
        let invalid_date = !date.is_empty() && parsed.is_none();
        let (authors, author_roles) = if other {
            #[cfg(not(target_arch = "wasm32"))]
            {
                (
                    manifest::people(value, format, "author", render_format)?,
                    false,
                )
            }
            #[cfg(target_arch = "wasm32")]
            {
                return Err("unsupported export input format".into());
            }
        } else if cff {
            (cff_people(value, format, render_format)?, false)
        } else if zenodo {
            (zenodo_people(value, "author", render_format)?, false)
        } else {
            people(value, "author", render_format)?
        };
        let (contributors, contributor_roles) = if other {
            #[cfg(not(target_arch = "wasm32"))]
            {
                (
                    manifest::people(value, format, "contributor", render_format)?,
                    false,
                )
            }
            #[cfg(target_arch = "wasm32")]
            {
                return Err("unsupported export input format".into());
            }
        } else if cff {
            (Vec::new(), false)
        } else if zenodo {
            let needed = xml || jsonld;
            (
                if needed {
                    zenodo_people(value, "contributor", render_format)?
                } else {
                    Vec::new()
                },
                false,
            )
        } else if xml || jsonld {
            people(value, "contributor", render_format)?
        } else {
            (Vec::new(), has_roles(value, "contributor")?)
        };
        let publisher_value = field("publisher")?;
        let publisher = publisher(publisher_value, xml);
        let publisher_unusable = xml
            && publisher.is_empty()
            && publisher_value.is_some_and(|value| {
                let usable = |value: &Value| {
                    value.is_number() || value.as_str().is_some_and(|text| !text.trim().is_empty())
                };
                if let Some(items) = value.as_array() {
                    !items
                        .iter()
                        .all(|item| item.get("name").is_some_and(usable))
                } else {
                    !usable(value)
                }
            });
        Ok(Self {
            title,
            version: if jsonld {
                raw_number(field("version")?)
            } else {
                number(field("version")?)
            },
            authors,
            contributors,
            doi: identifier(field("identifier")?, doi).unwrap_or_default(),
            swhid: if zenodo {
                zenodo_swhid(value, field("swhid")?)?
            } else {
                identifier(field("swhid")?, swhid)
            }
            .unwrap_or_default(),
            repo: if zenodo {
                resolve(value, path(format, "codeRepository")?)?
                    .into_iter()
                    .find(|value| {
                        !value.is_null()
                            && value.as_str() != Some("")
                            && !value.as_array().is_some_and(Vec::is_empty)
                            && identifier(Some(value), doi).is_none()
                            && identifier(Some(value), swhid).is_none()
                    })
                    .map_or_else(String::new, |value| repo(Some(value), format))
            } else {
                repo(field("codeRepository")?, format)
            },
            license: {
                #[cfg(not(target_arch = "wasm32"))]
                if format == "maven" {
                    crate::maven::licence(value, path(format, "license")?)?.unwrap_or_default()
                } else {
                    license(field("license")?, xml)
                }
                #[cfg(target_arch = "wasm32")]
                {
                    license(field("license")?, xml)
                }
            },
            description: ordinary(field("description")?),
            keywords: match (cff || other, field("keywords")?) {
                #[cfg(not(target_arch = "wasm32"))]
                (_, _) if format == "composer" => {
                    let values = resolve(value, path(format, "keywords")?)?;
                    values
                        .into_iter()
                        .map(|node| ordinary(Some(node)))
                        .filter(|word| !word.is_empty())
                        .collect()
                }
                (true, Some(value @ Value::String(_))) => {
                    let text = ordinary(Some(value));
                    if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![text]
                    }
                }
                (_, raw) => keywords(raw, xml),
            },
            date: parsed,
            invalid_date,
            date_source: date_value
                .and_then(Value::as_str)
                .map_or(date, |text| text.trim().into()),
            publisher_unusable,
            publisher,
            roles: author_roles || contributor_roles,
        })
    }

    fn year(&self) -> String {
        self.date
            .as_deref()
            .and_then(|date| date.first())
            .map(u32::to_string)
            .unwrap_or_default()
    }
}

fn cff_people(value: &Value, format: &str, render_format: &str) -> Result<Vec<Person>, String> {
    let parent = path(format, "author")?;
    let relative = |field| {
        path(format, field)?
            .strip_prefix(parent)
            .and_then(|tail| tail.strip_prefix('.'))
            .ok_or_else(|| "unpaired CFF author mapping".to_owned())
    };
    let given = relative("author.givenName")?;
    let family = relative("author.familyName")?;
    let id = relative("author.@id")?;
    let entity = if format == "cff-preferred" {
        relative("author.name")?
    } else {
        // The base CFF name-shape adaptation is shared with repository export.
        "name"
    };
    let mut authors = Vec::new();
    for node in resolve(value, parent)? {
        let organization = node.get(given).is_none() && node.get(entity).is_some();
        let part = |value| person_text(value, render_format);
        let given = part(node.get(given));
        let declared_family = part(node.get(family));
        let base_family = if organization && declared_family.is_empty() {
            part(node.get(entity))
        } else {
            declared_family
        };
        // These are CFF name-shape adaptations, not separate comparison terms.
        let family = [
            part(node.get("name-particle")),
            base_family,
            part(node.get("name-suffix")),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
        let mut name = format!("{given} {family}").trim().to_owned();
        if format == "cff-preferred" && name.is_empty() {
            name = part(node.get(entity));
        }
        let orcid = node.get(id).and_then(crate::orcid);
        if !name.is_empty() {
            authors.push(Person {
                name,
                family,
                given,
                organization,
                orcid,
            });
        } else if format != "cff-preferred" && orcid.is_some() {
            return Err("cannot render a CFF author without a name".into());
        }
    }
    Ok(authors)
}

fn zenodo_swhid(value: &Value, mapped: Option<&Value>) -> Result<Option<String>, String> {
    if mapped.is_some() {
        return Ok(identifier(mapped, swhid));
    }
    let slot = path("zenodo", "swhid")?;
    let (parent, rest) = slot
        .split_once('[')
        .ok_or("expected a filtered Zenodo SWHID path")?;
    let (filter, leaf) = rest
        .split_once("].")
        .ok_or("expected a Zenodo SWHID field")?;
    let (scheme, _) = filter
        .split_once('=')
        .ok_or("expected a Zenodo SWHID scheme filter")?;
    // Zenodo also recognizes a SWHID when an entry does not declare its scheme.
    Ok(resolve(value, &format!("{parent}[]"))?
        .into_iter()
        .filter(|entry| {
            entry
                .get(scheme)
                .is_none_or(|value| value.is_null() || value.as_str() == Some(""))
        })
        .find_map(|entry| entry.get(leaf)?.as_str().and_then(swhid)))
}

pub(super) fn family_comma_given(full: &str) -> (String, String) {
    static SUFFIXES: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../src/citesync/shared-names.json"))
            .unwrap_or(Value::Null)
    });
    let (family, given) = full.split_once(',').unwrap_or((full, ""));
    let (mut family, mut given) = (family.trim().to_owned(), given.trim().to_owned());
    if let Some((first, suffix)) = given.split_once(',') {
        let suffix = suffix.trim();
        let key: String = suffix
            .nfd()
            .filter(|ch| !unicode_normalization::char::is_combining_mark(*ch))
            .flat_map(char::to_lowercase)
            .collect();
        if !family.is_empty()
            && !first.trim().is_empty()
            && SUFFIXES["name_parts"]["suffixes"]
                .as_array()
                .is_some_and(|suffixes| {
                    suffixes
                        .iter()
                        .any(|known| known.as_str() == Some(key.trim_end_matches('.')))
                })
        {
            family.push(' ');
            family.push_str(suffix);
            given = first.trim().to_owned();
        }
    }
    (family, given)
}

fn zenodo_people(value: &Value, term: &str, render_format: &str) -> Result<Vec<Person>, String> {
    let parent = path("zenodo", term)?;
    let relative = |field| {
        path("zenodo", &format!("{term}.{field}"))?
            .strip_prefix(parent)
            .and_then(|tail| tail.strip_prefix('.'))
            .ok_or_else(|| format!("unpaired Zenodo {term} path for {field}"))
    };
    let whole = relative("givenName")?;
    if relative("familyName")? != whole {
        return Err("expected one mapped Zenodo person name".into());
    }
    let id = relative("@id")?;
    let mut people = Vec::new();
    for entry in resolve(value, parent)? {
        let full = person_text(entry.get(whole), render_format);
        let (family, given) = family_comma_given(&full);
        let name = format!("{given} {family}").trim().to_owned();
        if !name.is_empty() {
            people.push(Person {
                name,
                family,
                given,
                organization: false,
                orcid: entry.get(id).and_then(crate::orcid),
            });
        }
    }
    Ok(people)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn render_merged<'a>(
    docs: impl IntoIterator<Item = (&'a str, &'a Value)>,
    format: &str,
) -> Result<CitationExport, String> {
    let render = renderer(format).ok_or("no native citation renderer for this export format")?;
    let mut docs = docs.into_iter().peekable();
    let (source_format, source) = docs.next().ok_or("no metadata files to export")?;
    if source_format == "codemeta" && docs.peek().is_none() {
        return render_record(render, &Record::read(source, format)?, false, format);
    }
    let mut record = Record::read_mapped(source, format, source_format)?;
    for (peer_format, peer) in docs {
        record.fill_from(Record::read_mapped(peer, format, peer_format)?);
    }
    if record.title.is_empty() {
        return Err("no file gives a title".into());
    }
    render_record(render, &record, false, format)
}

#[cfg(not(target_arch = "wasm32"))]
impl Record {
    fn fill_from(&mut self, peer: Self) {
        for (field, value) in [
            (&mut self.title, peer.title),
            (&mut self.version, peer.version),
            (&mut self.doi, peer.doi),
            (&mut self.swhid, peer.swhid),
            (&mut self.repo, peer.repo),
            (&mut self.license, peer.license),
            (&mut self.description, peer.description),
            (&mut self.publisher, peer.publisher),
        ] {
            if field.is_empty() {
                *field = value;
            }
        }
        if self.authors.is_empty() {
            self.authors = peer.authors;
        }
        if self.contributors.is_empty() {
            self.contributors = peer.contributors;
        }
        if self.keywords.is_empty() {
            self.keywords = peer.keywords;
        }
        if self.date_source.is_empty() {
            self.date_source = peer.date_source;
            self.date = peer.date;
            self.invalid_date = peer.invalid_date;
        }
        self.publisher_unusable |= peer.publisher_unusable;
        self.roles |= peer.roles;
    }
}

fn has_roles(value: &Value, term: &str) -> Result<bool, String> {
    let list = path("codemeta", term)?
        .strip_suffix("[]")
        .ok_or("expected a mapped people list")?;
    let kind = path("codemeta", &format!("{term}.resourceType"))?
        .rsplit('.')
        .next()
        .ok_or("expected a mapped person type")?;
    Ok(resolve(value, list)?
        .into_iter()
        .flat_map(crate::items)
        .any(|person| person_type(person, kind) == Some("Role")))
}

// CodeMeta exports use the mapped person subrows and keep unsplit organizations whole.
fn people(value: &Value, term: &str, format: &str) -> Result<(Vec<Person>, bool), String> {
    let xml = format == "datacite";
    let parent = path("codemeta", term)?;
    let relative = |field| {
        path("codemeta", &format!("{term}.{field}"))?
            .strip_prefix(parent)
            .and_then(|tail| tail.strip_prefix('.'))
            .ok_or_else(|| format!("unpaired CodeMeta {term} path for {field}"))
    };
    let (given, family, name, kind, id) = (
        relative("givenName")?,
        relative("familyName")?,
        relative("name")?,
        relative("resourceType")?,
        relative("@id")?,
    );
    let mut people = Vec::new();
    let ordinary = |value| person_text(value, format);
    let list = parent
        .strip_suffix("[]")
        .ok_or("expected a mapped people list")?;
    for node in resolve(value, list)?.into_iter().flat_map(crate::items) {
        let kind = person_type(node, kind);
        if kind == Some("Role") {
            continue;
        }
        let mut given_name = ordinary(resolve(node, given)?.first().copied());
        let mut family_name = ordinary(resolve(node, family)?.first().copied());
        let whole = ordinary(resolve(node, name)?.first().copied());
        let prefer_whole = given_name.is_empty() != family_name.is_empty() && !whole.is_empty();
        if given_name.is_empty() && family_name.is_empty() {
            if !xml || (node.get(given).is_none() && node.get(family).is_none()) {
                family_name.clone_from(&whole);
            }
        } else if prefer_whole {
            let words: String = whole.nfc().collect();
            if family_name.is_empty() {
                let given: String = given_name.nfc().collect();
                let leading = remove_name_part(&words, &given, false);
                // Bibliographies split family-first author names, while JSON-LD keeps their declared parts.
                let trailing = || {
                    if term == "author"
                        && format != "jsonld"
                        && kind != Some("Organization")
                        && !is_group_name(&words)
                    {
                        remove_name_part(&words, &given, true)
                    } else {
                        None
                    }
                };
                if let Some(part) = leading.or_else(trailing) {
                    family_name = part.into();
                }
            } else {
                let family: String = family_name.nfc().collect();
                if let Some(part) = remove_name_part(&words, &family, true)
                    .or_else(|| remove_name_part(&words, &family, false))
                {
                    given_name = part.into();
                }
            }
        }
        let name = if prefer_whole || (given_name.is_empty() && family_name.is_empty()) {
            whole
        } else if xml {
            datacite::xml_text(&format!("{given_name} {family_name}"))
        } else {
            clean(&format!("{given_name} {family_name}"))
        };
        if !name.is_empty() {
            let orcid = if xml || format == "jsonld" {
                resolve(node, id)?
                    .first()
                    .and_then(|value| crate::orcid(value))
                    .or_else(|| node.get("id").and_then(crate::orcid))
            } else {
                None
            };
            people.push(Person {
                name,
                family: family_name,
                given: given_name,
                organization: kind == Some("Organization"),
                orcid,
            });
        }
    }
    Ok((people, has_roles(value, term)?))
}

fn person_text(value: Option<&Value>, format: &str) -> String {
    if format == "jsonld" {
        return value
            .and_then(Value::as_str)
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    }
    decode_text(value, format == "datacite")
}

fn person_type<'a>(person: &'a Value, path: &str) -> Option<&'a str> {
    person
        .get(path)
        .or_else(|| {
            person
                .as_object()
                .and_then(|object| crate::ld(object, "type"))
        })
        .and_then(Value::as_str)
}

fn remove_name_part<'a>(name: &'a str, part: &str, at_end: bool) -> Option<&'a str> {
    if at_end {
        name.strip_suffix(part)?.strip_suffix(' ')
    } else {
        name.strip_prefix(part)?.strip_prefix(' ')
    }
}

fn is_group_name(name: &str) -> bool {
    name.split_whitespace().next_back().is_some_and(|last| {
        last == "AI"
            || crate::CATALOG
                .group_words
                .contains(last.to_lowercase().as_str())
    })
}

fn unsafe_character(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(crate) fn printable_export_metadata(data: &Value) -> bool {
    match data {
        Value::String(text) => !text
            .chars()
            .any(|ch| unsafe_character(ch) && !ch.is_whitespace()),
        Value::Array(values) => values.iter().all(printable_export_metadata),
        Value::Object(values) => values.values().all(printable_export_metadata),
        _ => true,
    }
}

fn clean(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || unsafe_character(c))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_text(value: Option<&Value>, xml: bool) -> String {
    let text = value.and_then(Value::as_str).unwrap_or_default();
    if xml {
        datacite::xml_text(text)
    } else {
        clean(text).nfc().collect()
    }
}

fn string_or_number(value: Option<&Value>) -> String {
    decode_number(value, false)
}

fn raw_number(value: Option<&Value>) -> String {
    if let Some(number) = value.and_then(Value::as_number) {
        return number.to_string();
    }
    value
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .into()
}

fn decode_number(value: Option<&Value>, xml: bool) -> String {
    let number = value.and_then(Value::as_number);
    number.map_or_else(|| decode_text(value, xml), ToString::to_string)
}

fn license(value: Option<&Value>, xml: bool) -> String {
    let one = |text: &str| -> Option<String> {
        let clean = |text| {
            if xml {
                datacite::xml_text(text)
            } else {
                clean(text)
            }
        };
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            return None;
        }
        let lower = text.to_ascii_lowercase();
        for prefix in ["https://spdx.org/licenses/", "http://spdx.org/licenses/"] {
            if let Some(tail) = lower.strip_prefix(prefix) {
                let name = tail.trim_end_matches('/');
                if !name.is_empty() && !name.contains('/') {
                    let id = name
                        .strip_suffix(".json")
                        .or_else(|| name.strip_suffix(".html"))
                        .unwrap_or(name);
                    return text.get(prefix.len()..prefix.len() + id.len()).map(clean);
                }
            }
        }
        Some(clean(text))
    };
    match value {
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(Value::as_str)
            .filter_map(one)
            .collect::<Vec<_>>()
            .join(" OR "),
        Some(Value::Object(value)) => value
            .get("text")
            .and_then(Value::as_str)
            .and_then(one)
            .unwrap_or_default(),
        Some(Value::String(value)) => one(value).unwrap_or_default(),
        _ => String::new(),
    }
}

pub(super) fn identifier(
    value: Option<&Value>,
    read: fn(&str) -> Option<String>,
) -> Option<String> {
    let value = value?;
    let first = |item: &Value| {
        if let Some(object) = item.as_object() {
            ["value", "url"]
                .iter()
                .filter_map(|key| object.get(*key)?.as_str())
                .find_map(read)
        } else {
            item.as_str().and_then(read)
        }
    };
    crate::items(value).iter().find_map(first)
}

pub(super) fn doi(value: &str) -> Option<String> {
    let mut value = value.trim();
    let lower = value.to_ascii_lowercase();
    let prefixes = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
    ];
    let decoded;
    if let Some(prefix) = prefixes.iter().find(|prefix| lower.starts_with(*prefix)) {
        decoded = decode_url(value.get(prefix.len()..)?.split(['#', '?']).next()?);
        value = &decoded;
    } else if lower.starts_with("doi:") {
        value = value.get(4..)?.trim_start();
    }
    let (registrant, suffix) = value.strip_prefix("10.")?.split_once('/')?;
    (!registrant.is_empty()
        && registrant.bytes().all(|c| c.is_ascii_digit())
        && !suffix.is_empty()
        && !suffix
            .chars()
            .any(|c| c.is_whitespace() || unsafe_character(c)))
    .then(|| value.into())
}

fn decode_url(input: &str) -> String {
    let mut bytes = input.as_bytes().iter().copied().peekable();
    let mut result = Vec::new();
    while let Some(byte) = bytes.next() {
        let mut look = bytes.clone();
        let digit = |byte: u8| char::from(byte).to_digit(16).map(|d| d as u8);
        if byte == b'%'
            && let Some(a) = look.next().and_then(digit)
            && let Some(b) = look.next().and_then(digit)
        {
            bytes = look;
            result.push(a * 16 + b);
        } else {
            result.push(byte);
        }
    }
    String::from_utf8_lossy(&result).into_owned()
}

pub(super) fn swhid(value: &str) -> Option<String> {
    let value = value.trim();
    let mut bits = value.strip_prefix("swh:1:")?.splitn(2, ':');
    let kind = bits.next()?;
    let mut parts = bits.next()?.split(';');
    let hash = parts.next()?;
    (matches!(kind, "cnt" | "dir" | "rev" | "rel" | "snp")
        && hash.len() == 40
        && hash.bytes().all(|c| c.is_ascii_hexdigit())
        && parts.all(|part| {
            !part.is_empty()
                && !part
                    .chars()
                    .any(|c| c.is_whitespace() || unsafe_character(c))
        }))
    .then(|| value.into())
}

fn repo(value: Option<&Value>, format: &str) -> String {
    let raw = value.and_then(Value::as_str).unwrap_or_default();
    clean(&crate::sync::repository_decode(raw, format))
}

fn keywords(value: Option<&Value>, xml: bool) -> Vec<String> {
    let clean = |text| {
        if xml {
            datacite::xml_text(text)
        } else {
            clean(text)
        }
    };
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(clean)
            .filter(|word| !word.is_empty())
            .collect(),
        Some(Value::String(text)) => text
            .split([',', '\u{ff0c}', '\u{3001}'])
            .map(clean)
            .filter(|word| !word.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn publisher(value: Option<&Value>, xml: bool) -> String {
    if let Some(items) = value.and_then(Value::as_array) {
        let names = items
            .iter()
            .map(|item| decode_number(item.get("name"), xml))
            .collect::<Vec<_>>();
        if names.iter().all(|name| !name.is_empty()) {
            return names.into_iter().next().unwrap_or_default();
        }
        return String::new();
    }
    decode_number(value, xml)
}

pub(super) fn date_parts(text: &str) -> Option<Vec<u32>> {
    let date = text
        .get(..10)
        .filter(|_| text.as_bytes().get(10) == Some(&b'T'))
        .unwrap_or(text);
    let mut parts = Vec::new();
    for (index, part) in date.split('-').enumerate() {
        if index > 2
            || part.len() != if index == 0 { 4 } else { 2 }
            || !part.bytes().all(|ch| ch.is_ascii_digit())
        {
            return None;
        }
        parts.push(part.parse::<u32>().ok()?);
    }
    let year = *parts.first()?;
    let month = parts.get(1).copied().unwrap_or(1);
    let day = parts.get(2).copied().unwrap_or(1);
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => return None,
    };
    (year != 0 && (1..=max).contains(&day)).then_some(parts)
}

fn tex(text: &str) -> String {
    let mut escaped = String::new();
    for ch in clean(text).chars() {
        match ch {
            '\\' => escaped.push_str("\\textbackslash{}"),
            '~' => escaped.push_str("\\textasciitilde{}"),
            '^' => escaped.push_str("\\textasciicircum{}"),
            '{' | '}' | '&' | '%' | '$' | '#' | '_' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

pub(super) fn citation_key(title: &str) -> String {
    let mut truncated = title.split(':').next().unwrap_or(title);
    for marker in [" - ", " \u{2013} ", " \u{2014} "] {
        truncated = truncated.split(marker).next().unwrap_or(truncated);
    }
    // NFKD does not split these letters, so retain their ASCII approximations.
    let mut ascii = String::new();
    for ch in truncated.to_lowercase().chars() {
        ascii.push_str(match ch {
            'ł' => "l",
            'ø' => "o",
            'đ' => "d",
            'ħ' => "h",
            '\u{0131}' => "i",
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            'þ' => "th",
            _ => {
                ascii.push(ch);
                continue;
            }
        });
    }
    let ascii: String = ascii.nfkd().filter(char::is_ascii).collect();
    let words = ascii
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if words.is_empty() {
        "software".into()
    } else {
        words.join("-")
    }
}

fn brace_safe(value: &str) -> String {
    value.replace('{', "%7B").replace('}', "%7D")
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "Wasm exports only repository software and dataset records"
    )
)]
enum CitationKind {
    Software,
    Dataset,
    Article,
    Conference,
    Preprint,
}

impl From<bool> for CitationKind {
    fn from(dataset: bool) -> Self {
        if dataset {
            Self::Dataset
        } else {
            Self::Software
        }
    }
}

#[derive(Default)]
struct Bibliography {
    url: String,
    container: String,
    volume: String,
    issue: String,
    pages: String,
    arxiv: String,
}

fn bibtex(record: &Record, dataset: bool) -> Result<String, String> {
    bibtex_work(record, dataset.into(), &Bibliography::default())
}

fn bibtex_work(
    record: &Record,
    kind: CitationKind,
    bibliography: &Bibliography,
) -> Result<String, String> {
    let authors = record
        .authors
        .iter()
        .map(|person| {
            if person.organization || person.family.is_empty() {
                format!("{{{}}}", tex(&person.name))
            } else if person.given.is_empty() {
                format!("{{{}}}", tex(&person.family))
            } else {
                format!("{{{}}}, {{{}}}", tex(&person.family), tex(&person.given))
            }
        })
        .collect::<Vec<_>>()
        .join(" and ");
    let date = record
        .date
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|part| format!("{part:02}"))
        .collect::<Vec<_>>()
        .join("-");
    let year = record.year();
    let mut fields = IndexMap::new();
    for (term, value) in [
        ("name", format!("{{{}}}", tex(&record.title))),
        ("author", authors),
        ("version", tex(&record.version)),
        ("datePublished", date),
        ("identifier", brace_safe(&record.doi)),
        ("swhid", brace_safe(&record.swhid)),
        ("codeRepository", brace_safe(&record.repo)),
        ("license", tex(&record.license)),
        ("description", tex(&record.description)),
        ("keywords", tex(&record.keywords.join(", "))),
        (
            "publisher",
            if kind != CitationKind::Software {
                tex(&record.publisher)
            } else {
                String::new()
            },
        ),
    ] {
        if !value.is_empty() {
            for field in path("bibtex", term)?.split(" | ") {
                fields.entry(field).or_insert_with(|| {
                    if field == "year" {
                        year.clone()
                    } else {
                        value.clone()
                    }
                });
            }
        }
    }
    if !bibliography.url.is_empty()
        && !fields.contains_key("url")
        && let Some(slot) = path("bibtex", "codeRepository")?
            .split(" | ")
            .find(|slot| *slot == "url")
    {
        fields.insert(slot, brace_safe(&bibliography.url));
    }
    let kind = match kind {
        CitationKind::Software => "software",
        CitationKind::Dataset => "dataset",
        CitationKind::Article => "article",
        CitationKind::Conference => "inproceedings",
        CitationKind::Preprint => "misc",
    };
    let mut output = format!("@{kind}{{{},\n", citation_key(&record.title));
    for (field, value) in fields {
        let _ = writeln!(output, "  {field} = {{{value}}},");
    }
    output.push_str("}\n");
    Ok(output)
}

fn ris(record: &Record, dataset: bool) -> Result<String, String> {
    ris_work(record, dataset.into(), &Bibliography::default())
}

fn ris_work(
    record: &Record,
    kind: CitationKind,
    bibliography: &Bibliography,
) -> Result<String, String> {
    let entry = match kind {
        CitationKind::Software => "COMP",
        CitationKind::Dataset => "DATA",
        CitationKind::Article => "JOUR",
        CitationKind::Conference => "CPAPER",
        CitationKind::Preprint => "UNPB",
    };
    tagged(record, "ris", entry, &bibliography.url)
}

fn endnote(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("endnote does not support citation kind 'dataset'".into());
    }
    tagged(record, "endnote", "Computer Program", "")
}

fn tagged(record: &Record, format: &str, kind: &str, url: &str) -> Result<String, String> {
    let mut output = String::new();
    let mut add = |term, value: &str| -> Result<(), String> {
        let value = clean(value);
        if !value.is_empty() {
            let path = path(format, term)?;
            let tag = path
                .split(" | ")
                .next()
                .unwrap_or(path)
                .split(" + ")
                .next()
                .unwrap_or(path);
            let tag = tag.strip_suffix("[]").unwrap_or(tag);
            if format == "ris" {
                let _ = writeln!(output, "{tag}  - {value}");
            } else {
                let tag = tag.strip_prefix('_').unwrap_or(tag);
                let _ = writeln!(output, "%{tag} {value}");
            }
        }
        Ok(())
    };
    add("resourceType", kind)?;
    add("name", &record.title)?;
    add("version", &record.version)?;
    for author in &record.authors {
        if author.organization || author.given.is_empty() || author.family.is_empty() {
            add("author", &author.name)?;
        } else {
            add("author", &format!("{}, {}", author.family, author.given))?;
        }
    }
    add("identifier", &record.doi)?;
    add(
        "codeRepository",
        if record.repo.is_empty() {
            url
        } else {
            &record.repo
        },
    )?;
    add("description", &record.description)?;
    for keyword in &record.keywords {
        add("keywords", keyword)?;
    }
    add("datePublished", &record.year())?;
    add("publisher", &record.publisher)?;
    if format == "ris" {
        output.push_str("ER  -\n");
    }
    Ok(output)
}

fn csl(record: &Record, dataset: bool) -> Result<String, String> {
    csl_work(record, dataset.into(), &Bibliography::default())
}

fn csl_work(
    record: &Record,
    kind: CitationKind,
    bibliography: &Bibliography,
) -> Result<String, String> {
    let authors: Vec<_> = record
        .authors
        .iter()
        .map(|author| {
            if author.organization || author.family.is_empty() {
                json!({ "literal": author.name })
            } else if author.given.is_empty() {
                json!({ "family": author.family })
            } else {
                json!({ "family": author.family, "given": author.given })
            }
        })
        .collect();
    let mut citation = json!({
        "id": citation_key(&record.title),
        "type": match kind {
            CitationKind::Software => "software",
            CitationKind::Dataset => "dataset",
            CitationKind::Article => "article-journal",
            CitationKind::Conference => "paper-conference",
            CitationKind::Preprint => "manuscript",
        },
        "title": record.title,
        "author": authors,
    });
    for (field, value) in [
        ("DOI", &record.doi),
        (
            "URL",
            if record.repo.is_empty() {
                &bibliography.url
            } else {
                &record.repo
            },
        ),
        ("version", &record.version),
        ("container-title", &bibliography.container),
        ("volume", &bibliography.volume),
        ("issue", &bibliography.issue),
        ("page", &bibliography.pages),
    ] {
        if !value.is_empty() {
            citation[field] = json!(value);
        }
    }
    if kind != CitationKind::Software && !record.publisher.is_empty() {
        citation["publisher"] = json!(record.publisher);
    }
    if kind == CitationKind::Preprint {
        citation["genre"] = json!("Preprint");
        if !bibliography.arxiv.is_empty() {
            citation["archive"] = json!("arXiv");
            citation["archive_location"] = json!(bibliography.arxiv);
        }
    }
    if let Some(date) = &record.date {
        citation["issued"] = json!({ "date-parts": [date] });
    }
    serde_json::to_string_pretty(&[citation])
        .map(|text| text + "\n")
        .map_err(|error| error.to_string())
}

fn jsonld(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("jsonld does not support citation kind 'dataset'".into());
    }
    let mut node = serde_json::Map::new();
    node.insert("@context".into(), "https://schema.org".into());
    node.insert("@type".into(), "SoftwareSourceCode".into());
    for (term, text) in [
        ("name", record.title.as_str()),
        ("description", &record.description),
        ("version", &record.version),
        ("codeRepository", &record.repo),
        ("datePublished", schema_date(&record.date_source)),
    ] {
        if !text.is_empty() {
            node.insert(schema_key(term)?.into(), text.into());
        }
    }
    if !record.doi.is_empty() {
        node.insert(
            schema_key("identifier")?.into(),
            format!("https://doi.org/{}", record.doi).into(),
        );
    }
    if let Some(license) = schema_license(&record.license) {
        node.insert(schema_key("license")?.into(), license);
    }
    if !record.keywords.is_empty() {
        node.insert(schema_key("keywords")?.into(), json!(record.keywords));
    }
    for (term, people) in [
        ("author", &record.authors),
        ("contributor", &record.contributors),
    ] {
        if !people.is_empty() {
            let people = people
                .iter()
                .map(|person| schema_person(term, person))
                .collect::<Result<Vec<_>, _>>()?;
            node.insert(schema_key(term)?.into(), people.into());
        }
    }

    // The output may be embedded in a script tag.
    let text = serde_json::to_string_pretty(&node).map_err(|error| error.to_string())?;
    Ok(text.replace('<', "\\u003c") + "\n")
}

fn schema_key(term: &str) -> Result<&'static str, String> {
    // CodeMeta's canonical names are the schema.org properties in this export.
    let slot = path("codemeta", term)?;
    let first = slot.split(" | ").next().unwrap_or(slot);
    Ok(first
        .rsplit('.')
        .next()
        .unwrap_or(first)
        .trim_end_matches("[]"))
}

fn schema_person(term: &str, person: &Person) -> Result<Value, String> {
    let mut data = serde_json::Map::new();
    if person.organization {
        data.insert("@type".into(), "Organization".into());
        data.insert(
            schema_key(&format!("{term}.name"))?.into(),
            person.name.as_str().into(),
        );
    } else {
        data.insert("@type".into(), "Person".into());
        if let Some(id) = &person.orcid {
            data.insert(
                schema_key(&format!("{term}.@id"))?.into(),
                format!("https://orcid.org/{id}").into(),
            );
        }
        for (field, text) in [
            ("givenName", &person.given),
            ("familyName", &person.family),
            ("name", &person.name),
        ] {
            if !text.is_empty() {
                data.insert(
                    schema_key(&format!("{term}.{field}"))?.into(),
                    text.as_str().into(),
                );
            }
        }
    }
    Ok(data.into())
}

fn schema_date(value: &str) -> &str {
    if let Some((date, _)) = value.split_once('T')
        && date.len() == 10
        && date.bytes().enumerate().all(|(index, ch)| match index {
            4 | 7 => ch == b'-',
            _ => ch.is_ascii_digit(),
        })
    {
        return date;
    }
    value
}

fn schema_license(value: &str) -> Option<Value> {
    if let Some(url) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        && !url.is_empty()
        && !url.chars().any(char::is_whitespace)
    {
        return Some(value.into());
    }
    let expression = value
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(value);
    let ids = expression.split(" OR ").collect::<IndexSet<_>>();
    if !ids.iter().all(|id| {
        !id.is_empty()
            && !id.eq_ignore_ascii_case("proprietary")
            && !id.to_ascii_lowercase().starts_with("licenseref-")
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte))
    }) {
        return None;
    }
    let urls = ids
        .into_iter()
        .map(|id| format!("https://spdx.org/licenses/{id}"));
    if urls.len() == 1 {
        urls.into_iter().next().map(Value::String)
    } else {
        Some(Value::Array(urls.map(Value::String).collect()))
    }
}

fn apa(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("apa does not support citation kind 'dataset'".into());
    }
    let names = record
        .authors
        .iter()
        .map(|author| {
            if author.organization || author.family.is_empty() {
                return author.name.clone();
            }
            let initials = author
                .given
                .split_whitespace()
                .map(|word| {
                    word.split('-')
                        .filter_map(|part| part.chars().next())
                        .map(|first| format!("{}.", first.to_uppercase()))
                        .collect::<Vec<_>>()
                        .join("-")
                })
                .collect::<Vec<_>>()
                .join(" ");
            if initials.is_empty() {
                author.family.clone()
            } else {
                format!("{}, {initials}", author.family)
            }
        })
        .collect::<Vec<_>>();
    let authors = match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [others @ .., last] if names.len() > 20 => {
            format!("{}, . . . {last}", others[..19].join(", "))
        }
        [others @ .., last] => format!("{}, & {last}", others.join(", ")),
    };
    let year = record.year();
    let year = if year.is_empty() { "n.d." } else { &year };
    let version = if record.version.is_empty() {
        String::new()
    } else {
        format!(" (Version {})", record.version)
    };
    let work = format!("{}{version} [Computer software].", record.title);
    let mut text = if authors.is_empty() {
        format!("{work} ({year}).")
    } else {
        let period = if authors.ends_with('.') { "" } else { "." };
        format!("{authors}{period} ({year}). {work}")
    };
    if !record.doi.is_empty() {
        let _ = write!(text, " https://doi.org/{}", record.doi);
    } else if !record.repo.is_empty() {
        let _ = write!(text, " {}", record.repo);
    }
    text.push('\n');
    Ok(text)
}

/// Export a CodeMeta citation in Wasm without opening files or making requests.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn render_metadata_json(
    filename: &str,
    input: &str,
    format: &str,
) -> Result<String, wasm_bindgen::JsError> {
    let exported = render_metadata(filename, input, format)
        .map_err(|message| wasm_bindgen::JsError::new(&message))?;
    serde_json::to_string(&exported).map_err(Into::into)
}
