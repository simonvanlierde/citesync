//! Convert a DOI provider response without network, filesystem, or clock access.

use crate::{
    citation_export::{doi, render},
    crosswalk::{path, resolve, slot},
    metadata::{Person, record},
    render::{Renderer, set_simple},
};
use serde_json::{Map, Value, json};

fn mapped<'a>(data: &'a Value, provider: &str, term: &str) -> Result<Vec<&'a Value>, String> {
    slot(provider, term)?.map_or_else(|| Ok(Vec::new()), |slot| resolve(data, slot))
}

fn clean(text: &str) -> String {
    text.split(|ch: char| {
        ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

fn date(raw: &Value) -> Option<String> {
    if let Some(parts) = raw
        .get(0)
        .and_then(Value::as_array)
        .filter(|parts| (1..=3).contains(&parts.len()))
    {
        let values = parts
            .iter()
            .take_while(|part| !part.is_null())
            .enumerate()
            .map(|(index, part)| {
                let number = part.as_u64().filter(|n| (1..10_000).contains(n))?;
                Some(if index == 0 {
                    format!("{number:04}")
                } else {
                    format!("{number:02}")
                })
            })
            .collect::<Option<Vec<_>>>()?;
        return (!values.is_empty()).then(|| values.join("-"));
    }
    raw.as_str()
        .map(str::to_owned)
        .or_else(|| raw.as_number().map(ToString::to_string))
}

fn kind(terms: Vec<&Value>) -> Option<(&'static str, &'static str)> {
    let get = |value: &Value| match value.as_str()?.rsplit('/').next()? {
        "Software" | "SoftwareSourceCode" | "software" => Some(("software", "Software")),
        "Dataset" | "dataset" => Some(("dataset", "Dataset")),
        "JournalArticle" | "ScholarlyArticle" | "journal-article" | "article" => {
            Some(("article", "article"))
        }
        "ConferencePaper" | "proceedings-article" | "conference-paper" => {
            Some(("conference", "conference-paper"))
        }
        "Preprint" | "posted-content" | "preprint" => Some(("preprint", "preprint")),
        _ => None,
    };
    let mut resolved = terms
        .into_iter()
        .flat_map(|term| {
            term.as_array()
                .map_or_else(|| std::slice::from_ref(term), Vec::as_slice)
        })
        .filter_map(get);
    let first = resolved.next()?;
    resolved.all(|value| value == first).then_some(first)
}

fn person_value(person: &Person) -> Value {
    let name = match (&person.given, &person.family) {
        (Some(given), Some(family)) => format!("{given} {family}"),
        (Some(part), None) | (None, Some(part)) => part.clone(),
        (None, None) => person.name.clone().unwrap_or_default(),
    };
    json!({
        "name": name,
        "given": person.given,
        "family": person.family,
        "orcid": person.orcid,
        "organization": person.kind.as_deref() == Some("Organization")
    })
}

fn mapped_orcid(value: &Value) -> Option<String> {
    let raw = value.as_str()?.trim().to_ascii_lowercase();
    let raw = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(&raw);
    let id = raw.strip_prefix("www.").unwrap_or(raw);
    let id = id
        .strip_prefix("orcid.org/")
        .unwrap_or(id)
        .trim_end_matches('/')
        .to_ascii_uppercase();
    (id.len() == 19
        && id.bytes().enumerate().all(|(index, byte)| match index {
            4 | 9 | 14 => byte == b'-',
            18 => byte.is_ascii_digit() || byte == b'X',
            _ => byte.is_ascii_digit(),
        }))
    .then_some(id)
}

fn datacite_people(
    data: &Value,
    roles: &mut std::collections::BTreeMap<&str, Vec<Person>>,
) -> Result<(), String> {
    for (&role, people) in roles.iter_mut() {
        let parent = path("datacite", role)?;
        let orcid = path("datacite", &format!("{role}.@id"))?
            .strip_prefix(parent)
            .and_then(|suffix| suffix.strip_prefix('.'))
            .ok_or("expected a mapped provider identity path")?;
        for (person, raw) in people.iter_mut().zip(resolve(data, parent)?) {
            person.orcid = resolve(raw, orcid)?.into_iter().find_map(mapped_orcid);
            if person.kind.as_deref() == Some("Organizational") {
                person.kind = Some("Organization".into());
            } else if person.given.is_none()
                && person.family.is_none()
                && let Some((family, given)) = person
                    .name
                    .as_deref()
                    .and_then(|value| value.split_once(','))
                && !given.trim().is_empty()
                && !family.trim().is_empty()
            {
                person.given = Some(given.trim().to_owned());
                person.family = Some(family.trim().to_owned());
            }
        }
    }
    Ok(())
}

pub fn hosted_cite(
    provider: &str,
    identifier: &str,
    source: &str,
    bytes: &[u8],
    format: &str,
) -> Result<Value, String> {
    let context = |reason| format!("{source}: {reason}");
    let provider = match provider {
        "crossref" => "crossref",
        "datacite" => "datacite",
        _ => return Err("unsupported DOI provider".into()),
    };
    if bytes.len() > 4_000_000 {
        return Err("citation metadata response exceeds 4 MB".into());
    }
    let raw: Value = serde_json::from_slice(bytes).map_err(|_| context("invalid JSON metadata"))?;
    let fields = if provider == "crossref" {
        raw.get("message")
    } else {
        raw.pointer("/data/attributes")
    };
    let data = fields
        .filter(|value| value.is_object())
        .ok_or_else(|| context("expected a metadata object"))?;
    let canonical = mapped(data, provider, "identifier")?
        .into_iter()
        .find_map(|value| value.as_str().and_then(doi))
        .filter(|value| value.eq_ignore_ascii_case(identifier))
        .ok_or_else(|| format!("{provider}: returned DOI does not match the request"))?;
    let (kind, render_kind) = kind(mapped(data, provider, "resourceType")?)
        .ok_or_else(|| context("citation metadata does not identify a supported resource type"))?;
    let mut adapted = data.clone();
    let root = adapted
        .as_object_mut()
        .ok_or("expected a provider metadata object")?;
    let date_slot = path(provider, "datePublished")?
        .split(" | ")
        .next()
        .ok_or("expected a mapped date path")?;
    if let Some(date) = mapped(data, provider, "datePublished")?
        .into_iter()
        .find_map(date)
    {
        set_simple(root, date_slot, date.into())?;
    }
    let keywords = if provider == "datacite" {
        let list = path(provider, "keywords")?
            .split_once('[')
            .map(|(list, _)| list)
            .ok_or("expected a mapped keyword list")?;
        root.remove(list);
        Some(
            mapped(data, provider, "keywords")?
                .into_iter()
                .filter_map(Value::as_str)
                .map(clean)
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    let mut metadata = record(&adapted, provider)?;
    metadata.keywords = keywords.or(metadata.keywords);
    metadata.scalars.insert("identifier", canonical);
    metadata
        .bibliography
        .insert("resourceType", render_kind.into());
    if let Some(pages) = mapped(data, provider, "pagination")?
        .into_iter()
        .filter_map(Value::as_str)
        .map(clean)
        .find(|value| !value.is_empty())
    {
        metadata.bibliography.insert("pagination", pages);
    }

    if !metadata.scalars.contains_key("name") {
        return Err(context("citation metadata has no title"));
    }
    if provider == "datacite" {
        datacite_people(data, &mut metadata.people)?;
    }
    for value in metadata
        .scalars
        .values_mut()
        .chain(metadata.bibliography.values_mut())
    {
        *value = clean(value);
    }

    let (text, notes) = match format {
        "cff" | "codemeta" if kind != "software" && kind != "dataset" => {
            return Err(format!(
                "{format} is available for software and dataset citations"
            ));
        }
        "cff" | "codemeta" => (
            String::from_utf8(Renderer::parse(format)?.render(&metadata)?)
                .map_err(|error| error.to_string())?,
            Vec::new(),
        ),
        "bibtex" | "ris" | "csl-json" => {
            let citation = render(&metadata, format)?;
            (citation.text, citation.notes)
        }
        _ => return Err("choose a citation format: bibtex, ris, csl-json, cff, codemeta".into()),
    };

    let mut fields = Map::new();
    for (&term, value) in &metadata.scalars {
        fields.insert(term.into(), value.as_str().into());
    }
    for (&term, value) in &metadata.bibliography {
        match term {
            "resourceType" => {}
            "pagination" => {
                fields.insert("pages".into(), value.as_str().into());
            }
            _ => {
                fields.insert(term.into(), value.as_str().into());
            }
        }
    }
    if let Some(keywords) = metadata.keywords.filter(|values| !values.is_empty()) {
        fields.insert("keywords".into(), json!(keywords));
    }
    for (role, people) in metadata.people {
        if !people.is_empty() {
            fields.insert(
                role.into(),
                Value::Array(people.iter().map(person_value).collect()),
            );
        }
    }
    let mut related = Map::new();
    for term in ["isVersionOf", "hasVersion"] {
        let values: Vec<_> = mapped(data, provider, term)?
            .into_iter()
            .filter_map(|value| value.as_str().and_then(doi))
            .collect();
        if !values.is_empty() {
            related.insert(term.into(), json!(values));
        }
    }
    Ok(json!({
        "work": {
            "kind": kind, "record": fields, "source": source, "revision": null,
            "related": related, "preferred": null, "preferred_issue": null, "attribution": [],
        },
        "citation": { "format": format, "text": text },
        "notes": notes
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_pinned_crossref_date_and_pagination() -> Result<(), String> {
        let body = br#"{"message":{"DOI":"10.1234/river","title":["River notebook"],"type":"journal-article","author":[{"given":"Ada","family":"Example"}],"issued":{"date-parts":[[2021,3,7]]},"volume":"2","issue":"4","page":"S12-S19"}}"#;
        let result = hosted_cite("crossref", "10.1234/river", "test", body, "ris")?;
        assert_eq!(result["work"]["kind"], "article");
        assert_eq!(result["work"]["record"]["datePublished"], "2021-03-07");
        assert_eq!(result["work"]["record"]["pages"], "S12-S19");
        assert!(
            result["citation"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("SP  - S12") && text.contains("EP  - S19"))
        );
        assert!(hosted_cite("crossref", "10.1234/another", "test", body, "ris").is_err());
        Ok(())
    }

    #[test]
    fn resolves_datacite_related_dois_and_named_people() -> Result<(), String> {
        let body = br#"{"data":{"attributes":{"doi":"10.1234/river","titles":[{"title":"River notebook"}],"types":{"resourceTypeGeneral":"Dataset"},"creators":[{"name":"Example, Ada","nameType":"Personal","nameIdentifiers":[{"nameIdentifierScheme":"ORCID","nameIdentifier":"https://orcid.org/0000-0002-1825-0097"}]}],"publicationYear":2021,"subjects":[{"subject":"rivers"},{"subject":"water"}],"relatedIdentifiers":[{"relationType":"IsVersionOf","relatedIdentifier":"10.1234/parent"}]}}}"#;
        let result = hosted_cite("datacite", "10.1234/river", "test", body, "csl-json")?;
        assert_eq!(result["work"]["kind"], "dataset");
        assert_eq!(result["work"]["record"]["datePublished"], "2021");
        assert_eq!(
            result["work"]["record"]["keywords"],
            json!(["rivers", "water"])
        );
        assert_eq!(
            result["work"]["record"]["author"][0]["orcid"],
            "0000-0002-1825-0097"
        );
        assert_eq!(
            result["work"]["related"]["isVersionOf"],
            json!(["10.1234/parent"])
        );
        Ok(())
    }
}
