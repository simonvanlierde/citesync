//! Render the mapped provider record with the shared bibliography writers.

use super::{
    Bibliography, CitationExport, CitationKind, DATE_NOTE, Person, Record, bibtex_work, clean,
    csl_work, date_parts, family_comma_given, license, publisher, ris_work,
};
use crate::cite_replay::identifiers;
use crate::cite_replay::identifiers::doi as normalise_doi;
use crate::crosswalk::{path, resolve};
use serde_json::{Value, json};
use unicode_normalization::{UnicodeNormalization, is_nfc};

fn first<'a>(root: &'a Value, path: &str) -> Result<Option<&'a Value>, String> {
    Ok(resolve(root, path)?.into_iter().find(|value| {
        !value.is_null()
            && value.as_str() != Some("")
            && !value.as_array().is_some_and(Vec::is_empty)
    }))
}

fn mapped<'a>(provider: &str, root: &'a Value, term: &str) -> Result<Option<&'a Value>, String> {
    let Ok(slots) = path(provider, term) else {
        return Ok(None);
    };
    first(root, slots)
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(clean)
        .filter(|s| !s.is_empty())
}

fn authors(provider: &str, data: &Value) -> Result<Vec<Person>, String> {
    let parent = path(provider, "author")?;
    let relative = |term| {
        path(provider, term)?
            .strip_prefix(parent)
            .and_then(|tail| tail.strip_prefix('.'))
            .ok_or_else(|| format!("unpaired {provider} mapping for {term}"))
    };
    let (family_slot, given_slot, name_slot) = (
        relative("author.familyName").ok(),
        relative("author.givenName").ok(),
        relative("author.name")?,
    );
    let kind = (provider == "datacite")
        .then(|| relative("author.resourceType"))
        .transpose()?;
    let mut authors = Vec::new();
    for person in resolve(data, parent)? {
        let part = |slot: Option<&str>| -> Result<Option<String>, String> {
            slot.map(|slot| first(person, slot))
                .transpose()
                .map(|value| text(value.flatten()))
        };
        let mut family = part(family_slot)?;
        let mut given = part(given_slot)?;
        let name = text(first(person, name_slot)?);
        let kind = kind
            .map(|slot| first(person, slot))
            .transpose()?
            .flatten()
            .and_then(Value::as_str);
        let organization = kind == Some("Organizational");
        if kind == Some("Personal")
            && given.is_none()
            && family.is_none()
            && let Some(name) = name.as_deref()
        {
            let (last, first) = family_comma_given(name);
            if !first.is_empty() {
                given = Some(first);
                family = (!last.is_empty()).then_some(last);
            }
        }
        let name = if given.is_some() || family.is_some() {
            [given.as_deref(), family.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            name.unwrap_or_default()
        };
        if !name.is_empty() {
            authors.push(Person {
                name,
                family: family.unwrap_or_default(),
                given: given.unwrap_or_default(),
                organization,
                orcid: None,
            });
        }
    }
    Ok(authors)
}

fn scalar_text(value: Option<&Value>) -> Option<String> {
    text(value).or_else(|| {
        let number = value?.as_number()?;
        if !number.is_f64() {
            return Some(number.to_string());
        }
        // Python prints a sign and at least two digits for scientific exponents.
        let formatted = format!("{:?}", number.as_f64()?);
        let Some((mantissa, exponent)) = formatted.split_once('e') else {
            return Some(formatted);
        };
        Some(format!("{mantissa}e{:+03}", exponent.parse::<i32>().ok()?))
    })
}

fn citation_type(raw: Option<&Value>) -> Option<CitationKind> {
    fn kind(raw: &Value) -> Option<CitationKind> {
        match raw.as_str()?.rsplit('/').next()? {
            "Software" | "SoftwareSourceCode" | "software" => Some(CitationKind::Software),
            "Dataset" | "dataset" => Some(CitationKind::Dataset),
            "JournalArticle" | "ScholarlyArticle" | "journal-article" | "article" => {
                Some(CitationKind::Article)
            }
            "ConferencePaper" | "proceedings-article" | "conference-paper" => {
                Some(CitationKind::Conference)
            }
            "Preprint" | "posted-content" | "preprint" => Some(CitationKind::Preprint),
            _ => None,
        }
    }
    let raw = raw?;
    if let Some(items) = raw.as_array() {
        let mut found = items.iter().filter_map(kind);
        let expected = found.next()?;
        found.all(|held| held == expected).then_some(expected)
    } else {
        kind(raw)
    }
}

fn publication_date(raw: &Value) -> Option<String> {
    if let Some(parts) = raw
        .get(0)
        .and_then(Value::as_array)
        .filter(|parts| (1..=3).contains(&parts.len()))
    {
        let values = parts
            .iter()
            .take_while(|part| !part.is_null())
            .enumerate()
            .map(|(i, part)| {
                let part = part.as_u64().filter(|n| (1..10_000).contains(n))?;
                Some(if i == 0 {
                    format!("{part:04}")
                } else {
                    format!("{part:02}")
                })
            })
            .collect::<Option<Vec<_>>>()?;
        return (!values.is_empty()).then(|| values.join("-"));
    }
    scalar_text(Some(raw))
}

pub(crate) fn render_doi(
    provider: &str,
    source: &str,
    data: &Value,
    requested: &str,
    format: &str,
) -> Result<CitationExport, String> {
    let (record, kind, bibliography) = doi_record(provider, source, data, requested)?;
    render(record, kind, bibliography, format)
}

fn doi_record(
    provider: &str,
    source: &str,
    data: &Value,
    requested: &str,
) -> Result<(Record, CitationKind, Bibliography), String> {
    let field = |term| mapped(provider, data, term);
    let doi = field("identifier")?
        .and_then(Value::as_str)
        .and_then(normalise_doi)
        .filter(|doi| doi.eq_ignore_ascii_case(requested))
        .ok_or_else(|| format!("{provider}: returned DOI does not match the request"))?;
    let title =
        text(field("name")?).ok_or_else(|| format!("{source}: citation metadata has no title"))?;
    let kind = citation_type(field("resourceType")?).ok_or_else(|| {
        format!("{source}: citation metadata does not identify a supported resource type")
    })?;
    let date_source = field("datePublished")?
        .and_then(publication_date)
        .unwrap_or_default();
    let date = date_parts(&date_source);
    let invalid_date = !date_source.is_empty() && date.is_none();
    let keywords = match path(provider, "keywords") {
        Ok(slot) => first(data, slot)?
            .map(|value| {
                crate::items(value)
                    .iter()
                    .filter_map(|value| text(Some(value)))
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let record = Record {
        title,
        version: scalar_text(field("version")?).unwrap_or_default(),
        authors: authors(provider, data)?,
        contributors: Vec::new(),
        doi,
        swhid: String::new(),
        repo: String::new(),
        license: license(field("license")?, false),
        description: text(field("description")?).unwrap_or_default(),
        keywords,
        date,
        invalid_date,
        date_source,
        publisher: publisher(field("publisher")?, false),
        publisher_unusable: false,
        roles: false,
    };
    let bibliography = Bibliography {
        url: text(field("url")?).unwrap_or_default(),
        container: text(field("containerTitle")?).unwrap_or_default(),
        volume: scalar_text(field("volume")?).unwrap_or_default(),
        issue: scalar_text(field("issue")?).unwrap_or_default(),
        pages: text(field("pagination")?).unwrap_or_default(),
        ..Bibliography::default()
    };
    Ok((record, kind, bibliography))
}

pub(crate) fn datacite_dataset_report(
    source: &str,
    data: &Value,
    requested: &str,
) -> Result<Option<(CitationExport, Value)>, String> {
    const PROVIDER: &str = "datacite";
    let field = |term| mapped(PROVIDER, data, term);
    let (record, kind, bibliography) = doi_record(PROVIDER, source, data, requested)?;
    if kind != CitationKind::Dataset
        || !super::printable_export_metadata(data)
        || !record.date_source.is_ascii()
        || record.date_source.contains('T')
        || field("datePublished")?.is_some_and(|value| !value.is_string() && !value.is_u64())
        || field("version")?.is_some_and(|value| !value.is_string())
        || field("publisher")?.is_some_and(|value| !value.as_str().is_some_and(is_nfc))
    {
        return Ok(None);
    }
    // The bibliography alone cannot show whether a mapped report field was dropped.
    for term in [
        "author.@id",
        "contributor",
        "license",
        "description",
        "keywords",
        "isVersionOf",
        "hasVersion",
    ] {
        if field(term)?.is_some() {
            return Ok(None);
        }
    }
    // Complex comma names need a separate comparison of the parsed given and family names.
    if resolve(data, path(PROVIDER, "author.name")?)?
        .into_iter()
        .filter_map(Value::as_str)
        .any(|name| {
            name.split_once(',')
                .is_some_and(|(family, rest)| family.trim().is_empty() || rest.contains(','))
        })
    {
        return Ok(None);
    }
    let mut fields = serde_json::Map::new();
    if !record.version.is_empty() {
        fields.insert("version".into(), json!(record.version));
    }
    if !record.authors.is_empty() {
        let part = |value: &str| {
            if value.is_empty() {
                Value::Null
            } else {
                json!(value)
            }
        };
        fields.insert(
            "author".into(),
            Value::Array(
                record
                    .authors
                    .iter()
                    .map(|author| {
                        json!({
                            "name": author.name,
                            "given": part(&author.given),
                            "family": part(&author.family),
                            "orcid": null,
                            "organization": author.organization,
                        })
                    })
                    .collect(),
            ),
        );
    }
    for (term, value) in [
        ("identifier", &record.doi),
        ("publisher", &record.publisher),
        ("datePublished", &record.date_source),
        ("name", &record.title),
        ("url", &bibliography.url),
    ] {
        if !value.is_empty() {
            fields.insert(term.into(), json!(value));
        }
    }
    let citation = render(record, kind, bibliography, "csl-json")?;
    Ok(Some((citation, Value::Object(fields))))
}

pub(crate) fn arxiv_id(data: &Value) -> Result<Option<String>, String> {
    Ok(mapped("arxiv", data, "arxivId")?
        .and_then(Value::as_str)
        .and_then(identifiers::arxiv))
}

pub(crate) fn render_arxiv(
    data: &Value,
    source: &str,
    canonical: &str,
    version: &str,
    structured: Option<&Value>,
    format: &str,
) -> Result<CitationExport, String> {
    let field = |term| mapped("arxiv", data, term);
    let title =
        text(field("name")?).ok_or_else(|| format!("{source}: citation metadata has no title"))?;
    let date_source = field("datePublished")?
        .and_then(publication_date)
        .unwrap_or_default();
    let date = date_parts(&date_source);
    let invalid_date = !date_source.is_empty() && date.is_none();
    let mut names = authors("arxiv", data)?;
    let structured = structured
        .and_then(|data| authors("datacite", data).ok())
        .unwrap_or_default();
    let key = |name: &str| name.nfc().flat_map(char::to_lowercase).collect::<String>();
    for person in &mut names {
        if super::is_group_name(&person.name) {
            continue;
        }
        if let Some(known) = structured.iter().rev().find(|author| {
            !author.given.is_empty()
                && !author.family.is_empty()
                && key(&format!("{} {}", author.given, author.family)) == key(&person.name)
        }) {
            person.given.clone_from(&known.given);
            person.family.clone_from(&known.family);
        } else {
            let words = person.name.split_whitespace().collect::<Vec<_>>();
            if let [given, family] = words.as_slice() {
                person.given = (*given).into();
                person.family = (*family).into();
            }
        }
    }
    let record = Record {
        title,
        version: version.into(),
        authors: names,
        contributors: Vec::new(),
        doi: String::new(),
        swhid: String::new(),
        repo: String::new(),
        license: String::new(),
        description: text(field("description")?).unwrap_or_default(),
        keywords: Vec::new(),
        date,
        invalid_date,
        date_source,
        publisher: String::new(),
        publisher_unusable: false,
        roles: false,
    };
    let bibliography = Bibliography {
        url: format!("https://arxiv.org/abs/{canonical}"),
        arxiv: canonical.into(),
        ..Bibliography::default()
    };
    render(record, CitationKind::Preprint, bibliography, format)
}

pub(crate) fn render_repository(
    data: &Value,
    source: &str,
    url: &str,
    metadata_format: &str,
    output_format: &str,
    preferred: bool,
) -> Result<CitationExport, String> {
    fn preserves_unicode(data: &Value) -> bool {
        match data {
            Value::String(value) => is_nfc(value),
            Value::Array(values) => values.iter().all(preserves_unicode),
            Value::Object(values) => values.values().all(preserves_unicode),
            _ => true,
        }
    }
    // The shared export reader normalizes names, but provider citations keep their spelling.
    if !preserves_unicode(data) {
        return Err(
            "use the Python citesync command for repository citations with non-NFC text".into(),
        );
    }
    let kind = if metadata_format == "codemeta" {
        let object = data
            .as_object()
            .ok_or_else(|| format!("{source}: expected a metadata object"))?;
        if crate::dataset::version(object).is_none() {
            return Err(format!("{source}: expected a supported CodeMeta context"));
        }
        if crate::dataset::is_dataset(object) {
            Some(CitationKind::Dataset)
        } else {
            object
                .get(crate::dataset::type_key(object))
                .into_iter()
                .flat_map(crate::items)
                .filter_map(Value::as_str)
                .find_map(|kind| {
                    matches!(
                        kind,
                        "SoftwareSourceCode"
                            | "https://schema.org/SoftwareSourceCode"
                            | "http://schema.org/SoftwareSourceCode"
                            | "schema:SoftwareSourceCode"
                    )
                    .then_some(CitationKind::Software)
                })
        }
    } else {
        let raw = mapped(metadata_format, data, "resourceType")?;
        if raw.is_none() {
            Some(CitationKind::Software)
        } else {
            citation_type(raw)
        }
    }
    .ok_or_else(|| {
        format!("{source}: citation metadata does not identify a supported resource type")
    })?;
    let mut record = Record::read_mapped(data, output_format, metadata_format)?;
    if record.title.is_empty() {
        return Err(format!("{source}: citation metadata has no title"));
    }
    if preferred {
        return if metadata_format == "cff-1.2.0" {
            render_preferred(data, source, output_format)
        } else {
            Err(format!("{source}: no preferred citation"))
        };
    }
    if record.repo.is_empty() {
        record.repo = url.into();
    }
    let bibliography = Bibliography {
        url: text(mapped(metadata_format, data, "url")?).unwrap_or_default(),
        ..Bibliography::default()
    };
    render(record, kind, bibliography, output_format)
}

fn render_preferred(
    data: &Value,
    source: &str,
    output_format: &str,
) -> Result<CitationExport, String> {
    const PREFERRED: &str = "cff-preferred";
    let data = mapped("cff-1.2.0", data, "preferredCitation")?
        .ok_or_else(|| format!("{source}: no preferred citation"))?;
    if !data.is_object() {
        return Err(format!("{source}: expected a metadata object"));
    }
    let field = |term| mapped(PREFERRED, data, term);
    let reference_type = field("resourceType")?;
    let kind = if reference_type.and_then(Value::as_str) == Some("data") {
        CitationKind::Dataset
    } else {
        citation_type(reference_type).ok_or_else(|| {
            format!("{source}: citation metadata does not identify a supported resource type")
        })?
    };
    let mut record = Record::read_mapped(data, output_format, PREFERRED)?;
    record.title = text(field("name")?)
        .ok_or_else(|| format!("{source} preferred citation: citation metadata has no title"))?;
    let pages = resolve(data, path(PREFERRED, "pagination")?)?
        .into_iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("-");
    let bibliography = Bibliography {
        url: text(field("url")?).unwrap_or_default(),
        container: text(field("containerTitle")?).unwrap_or_default(),
        volume: scalar_text(field("volume")?).unwrap_or_default(),
        issue: scalar_text(field("issue")?).unwrap_or_default(),
        pages: clean(&pages),
        ..Bibliography::default()
    };
    render(record, kind, bibliography, output_format)
}

fn render(
    record: Record,
    kind: CitationKind,
    bibliography: Bibliography,
    format: &str,
) -> Result<CitationExport, String> {
    if format != "csl-json"
        && [
            &bibliography.container,
            &bibliography.volume,
            &bibliography.issue,
            &bibliography.pages,
            &bibliography.arxiv,
        ]
        .iter()
        .any(|field| !field.is_empty())
    {
        return Err(format!(
            "use the Python citesync command for {format} citations with journal or arXiv fields"
        ));
    }
    let text = match format {
        "bibtex" => bibtex_work(&record, kind, &bibliography),
        "ris" => ris_work(&record, kind, &bibliography),
        "csl-json" => csl_work(&record, kind, &bibliography),
        _ => return Err(format!("unsupported citation format {format}")),
    }?;
    let notes = if record.invalid_date {
        vec![DATE_NOTE.into()]
    } else {
        Vec::new()
    };
    Ok(CitationExport { text, notes })
}
