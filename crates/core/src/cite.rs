//! Convert a public citation provider response without network, filesystem, or clock access.

use crate::{
    citation_export::{date_parts, render_hosted},
    crosswalk::{path, resolve, slot},
    ids::{arxiv_id, arxiv_parts, doi},
    metadata::{Metadata, Person, document, lenient_record, provider_orcid},
    render::{Renderer, full_date, set_simple},
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

mod openalex;
mod resolve;
mod text;

pub use openalex::{openalex_evidence, openalex_target, openalex_work};
pub use resolve::{CITE_FORMATS, CiteRequest, Step as CiteStep};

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
        return (!values.is_empty())
            .then(|| values.join("-"))
            .filter(|date| date_parts(date).is_some());
    }
    raw.as_str()
        .map(str::to_owned)
        .or_else(|| raw.as_number().map(ToString::to_string))
        .filter(|date| date_parts(date).is_some())
}

/// Read a provider document, keeping its first valid date and leaving out an invalid date and a
/// person with no name, each with a note. Titles and descriptions come back as plain text.
fn provider_record(
    doc: &mut Value,
    format: &'static str,
    notes: &mut Vec<String>,
) -> Result<Metadata, String> {
    if let Some(paths) = slot(format, "datePublished")? {
        let found = mapped(doc, format, "datePublished")?;
        let given = found.iter().any(|value| !value.is_null());
        let valid = found.into_iter().find_map(date);
        let root = doc
            .as_object_mut()
            .ok_or("expected a provider metadata object")?;
        // The date keys hold no other mapped term, so a whole key can go.
        for alternative in paths.split(" | ") {
            root.remove(alternative.split(['.', '[']).next().unwrap_or(alternative));
        }
        match valid {
            Some(valid) => set_simple(root, paths.split(" | ").next().unwrap_or(paths), valid.into())?,
            None if given => notes.push(
                "The citation omits the publication date because the provider's is not a valid date."
                    .into(),
            ),
            None => {}
        }
    }
    let mut metadata = lenient_record(doc, format)?;
    for fields in [&mut metadata.scalars, &mut metadata.bibliography] {
        for term in ["name", "description", "containerTitle", "publisher"] {
            if let Some(value) = fields.get_mut(term) {
                *value = text::plain_text(value);
                if value.is_empty() {
                    fields.remove(term);
                }
            }
        }
    }
    for (role, position) in &metadata.unnamed {
        notes.push(format!(
            "The citation omits {role} {position} because the provider gives no name."
        ));
    }
    Ok(metadata)
}

/// The kind and rendered type of each resource type that citesync can cite.
fn kinds<'a>(terms: Vec<&'a Value>) -> impl Iterator<Item = (&'static str, &'static str)> + 'a {
    let get = |value: &Value| match value.as_str()?.rsplit(['/', ':']).next()? {
        "Software" | "SoftwareSourceCode" | "SoftwareApplication" | "software" => {
            Some(("software", "Software"))
        }
        // `data` is the CFF reference type for a dataset.
        "Dataset" | "dataset" | "data" => Some(("dataset", "Dataset")),
        "JournalArticle" | "ScholarlyArticle" | "journal-article" | "article" => {
            Some(("article", "article"))
        }
        "ConferencePaper" | "proceedings-article" | "conference-paper" => {
            Some(("conference", "conference-paper"))
        }
        "Preprint" | "posted-content" | "preprint" => Some(("preprint", "preprint")),
        _ => None,
    };
    terms
        .into_iter()
        .flat_map(|term| {
            term.as_array()
                .map_or_else(|| std::slice::from_ref(term), Vec::as_slice)
        })
        .filter_map(get)
}

fn kind(terms: Vec<&Value>) -> Option<(&'static str, &'static str)> {
    let mut resolved = kinds(terms);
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

/// Give each creator the type `Person` or `Organization` where the provider tells, and a person
/// kept as `"Family, Given"` their name parts.
fn creators(people: &mut BTreeMap<&str, Vec<Person>>, provider: &str) {
    for person in people.values_mut().flatten() {
        let name_type = person.kind.take();
        let is = |kind: &str| {
            name_type
                .as_deref()
                .is_some_and(|value| value.eq_ignore_ascii_case(kind))
        };
        let unsplit = person.given.is_none() && person.family.is_none();
        // Crossref gives an organization, and only an organization, one name.
        if is("Organizational") || (provider == "crossref" && unsplit) {
            person.kind = Some("Organization".into());
            continue;
        }
        let personal = is("Personal");
        if personal {
            person.kind = Some("Person".into());
        }
        if unsplit
            && let Some(name) = person.name.as_deref()
            && let Some((given, family)) = if personal {
                crate::normalization::zenodo_name(name)
            } else {
                crate::normalization::comma_name(name).filter(|(given, family)| {
                    crate::normalization::comma_split_is_person(given, family)
                })
            }
            && !given.is_empty()
            && !family.is_empty()
        {
            person.given = Some(given);
            person.family = Some(family);
        }
        if person.given.is_some() && person.family.is_some() {
            // The parts say it all, and DataCite's name is in the "Family, Given" form.
            person.name = None;
        }
    }
}

/// Render one provider response. An arXiv record goes through [`cite_arxiv`] without
/// DataCite name boundaries.
pub fn cite(
    provider: &str,
    identifier: &str,
    source: &str,
    bytes: &[u8],
    format: &str,
) -> Result<Value, String> {
    if bytes.len() > 4_000_000 {
        return Err("citation metadata response exceeds 4 MB".into());
    }
    match provider {
        "arxiv" => return cite_arxiv(identifier, source, bytes, format, |_| None),
        "github" | "github-preferred" => {
            return github(
                identifier,
                source,
                bytes,
                format,
                provider == "github-preferred",
            );
        }
        _ => {}
    }
    let context = |reason| format!("{source}: {reason}");
    let provider = match provider {
        "crossref" => "crossref",
        "datacite" => "datacite",
        _ => return Err("unsupported DOI provider".into()),
    };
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
    let mut notes = Vec::new();
    let mut metadata = provider_record(&mut adapted, provider, &mut notes)?;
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
    creators(&mut metadata.people, provider);
    for value in metadata
        .scalars
        .values_mut()
        .chain(metadata.bibliography.values_mut())
    {
        *value = clean(value);
    }

    let (text, render_notes) = render_citation(&metadata, kind, format)?;
    notes.extend(render_notes);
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
    let mut result = work(&metadata, kind, source, None, related);
    if provider == "crossref" {
        result["attribution"] = crossref_attribution(data)?;
    }
    Ok(json!({
        "work": result,
        "citation": { "format": format, "text": text },
        "notes": notes
    }))
}

fn crossref_attribution(data: &Value) -> Result<Value, String> {
    let parent = path("crossref", "author")?;
    let mut evidence = Vec::new();
    for (index, author) in resolve(data, parent)?.into_iter().enumerate() {
        let roles = author
            .get("role")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|claim| claim.get("vocabulary").and_then(Value::as_str) == Some("credit"))
            .collect::<Vec<_>>();
        if !roles.is_empty() {
            evidence.push(json!({
                "provider": "crossref",
                "author_position": index + 1,
                "orcid": provider_orcid(author, "crossref", "author")?,
                "roles": roles,
            }));
        }
    }
    Ok(Value::Array(evidence))
}

fn render_citation(
    metadata: &Metadata,
    kind: &str,
    format: &str,
) -> Result<(String, Vec<String>), String> {
    match format {
        "cff" | "codemeta" if kind != "software" && kind != "dataset" => Err(format!(
            "{format} is available for software and dataset citations"
        )),
        "cff" | "codemeta" => {
            let mut notes = Vec::new();
            if format == "cff"
                && metadata
                    .scalars
                    .get("datePublished")
                    .is_some_and(|date| full_date(date).is_none())
            {
                notes.push(
                    "CITATION.cff omits the release date because it is not a YYYY-MM-DD date."
                        .into(),
                );
            }
            let text = String::from_utf8(Renderer::parse(format)?.render(metadata)?)
                .map_err(|error| error.to_string())?;
            Ok((text, notes))
        }
        "bibtex" | "ris" | "csl-json" => {
            let citation = render_hosted(metadata, format)?;
            Ok((citation.text, citation.notes))
        }
        _ => Err("choose a citation format: bibtex, ris, csl-json, cff, codemeta".into()),
    }
}

fn work(
    metadata: &Metadata,
    kind: &str,
    source: &str,
    revision: Option<&str>,
    related: Map<String, Value>,
) -> Value {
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
    if let Some(keywords) = metadata
        .keywords
        .as_ref()
        .filter(|values| !values.is_empty())
    {
        fields.insert("keywords".into(), json!(keywords));
    }
    for (&role, people) in &metadata.people {
        if !people.is_empty() {
            fields.insert(
                role.into(),
                Value::Array(people.iter().map(person_value).collect()),
            );
        }
    }
    json!({
        "kind": kind, "record": fields, "source": source, "revision": revision,
        "related": related, "preferred": null, "preferred_issue": null, "attribution": [],
    })
}

fn atom_object(entry: roxmltree::Node<'_, '_>, authors: bool) -> Value {
    let mut object = Map::new();
    for child in entry.children().filter(roxmltree::Node::is_element) {
        let key = child.tag_name().name().replace('-', "_");
        let attributes = || {
            Value::Object(
                child
                    .attributes()
                    .map(|attribute| (attribute.name().into(), attribute.value().into()))
                    .collect(),
            )
        };
        let item = match key.as_str() {
            "author" if authors => Some(atom_object(child, false)),
            "category" | "link" => Some(attributes()),
            _ => None,
        };
        if let Some(item) = item {
            if let Some(items) = object
                .entry(key)
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
            {
                items.push(item);
            }
        } else if child.attributes().len() > 0 {
            object.entry(key).or_insert_with(attributes);
        } else if let Some(text) = child.text() {
            object.entry(key).or_insert_with(|| text.trim().into());
        }
    }
    Value::Object(object)
}

fn name_key(name: &str) -> String {
    clean(name).nfc().flat_map(char::to_lowercase).collect()
}

fn name_boundaries(bytes: &[u8], arxiv: &str) -> Option<BTreeMap<String, Option<usize>>> {
    if bytes.len() > 4_000_000 {
        return None;
    }
    let raw: Value = serde_json::from_slice(bytes).ok()?;
    let mut data = raw.pointer("/data/attributes")?.clone();
    if let Some(raw_doi) = mapped(&data, "datacite", "identifier").ok()?.first()
        && !raw_doi
            .as_str()
            .and_then(doi)
            .is_some_and(|id| id.eq_ignore_ascii_case(&format!("10.48550/arXiv.{arxiv}")))
    {
        return None;
    }
    let mut boundaries = BTreeMap::new();
    let mut metadata = provider_record(&mut data, "datacite", &mut Vec::new()).ok()?;
    for person in metadata.people.remove("author").into_iter().flatten() {
        if matches!(
            person.kind.as_deref(),
            Some("Organization" | "Organizational")
        ) {
            continue;
        }
        let (Some(given), Some(family)) = (person.given, person.family) else {
            continue;
        };
        let index = given.split_whitespace().count();
        if index == 0 || family.split_whitespace().next().is_none() {
            continue;
        }
        boundaries
            .entry(name_key(&format!("{given} {family}")))
            .and_modify(|previous| {
                if *previous != Some(index) {
                    *previous = None;
                }
            })
            .or_insert(Some(index));
    }
    Some(boundaries)
}

fn arxiv_data(identifier: &str, bytes: &[u8]) -> Result<(String, Value), String> {
    if bytes.len() > 4_000_000 {
        return Err("citation metadata response exceeds 4 MB".into());
    }
    let xml = std::str::from_utf8(bytes).map_err(|_| "arXiv: invalid Atom response")?;
    if xml.contains("<!DOCTYPE") || xml.contains("<!ENTITY") {
        return Err("arXiv: unexpected XML declaration".into());
    }
    let atom = roxmltree::Document::parse(xml).map_err(|_| "arXiv: invalid Atom response")?;
    let (wanted_id, wanted_version) = arxiv_parts(identifier);
    for entry in atom
        .root_element()
        .children()
        .filter(|node| node.has_tag_name(("http://www.w3.org/2005/Atom", "entry")))
    {
        let data = atom_object(entry, true);
        let Some(canonical) = mapped(&data, "arxiv", "arxivId")?
            .into_iter()
            .filter_map(Value::as_str)
            .find_map(arxiv_id)
        else {
            continue;
        };
        let (found_id, version) = arxiv_parts(&canonical);
        if !found_id.eq_ignore_ascii_case(wanted_id)
            || (!wanted_version.is_empty() && !version.eq_ignore_ascii_case(wanted_version))
        {
            continue;
        }
        return Ok((canonical, data));
    }
    Err(format!(
        "arXiv {identifier:?}: no matching record for the requested identifier and version"
    ))
}

/// Get the identifier as returned in the matching Atom entry.
pub fn arxiv_record_id(identifier: &str, bytes: &[u8]) -> Result<String, String> {
    arxiv_data(identifier, bytes).map(|(canonical, _)| canonical)
}

/// Render one matching Atom entry, using optional DataCite bytes for that entry's canonical ID.
pub fn cite_arxiv<'a>(
    identifier: &str,
    source: &str,
    bytes: &[u8],
    format: &str,
    datacite: impl FnOnce(&str) -> Option<&'a [u8]>,
) -> Result<Value, String> {
    let (canonical, mut data) = arxiv_data(identifier, bytes)?;
    let (found_id, version) = arxiv_parts(&canonical);
    let mut notes = Vec::new();
    let mut metadata = provider_record(&mut data, "arxiv", &mut notes)?;
    metadata.bibliography.insert("arxivId", canonical.clone());
    metadata
        .bibliography
        .insert("url", format!("https://arxiv.org/abs/{canonical}"));
    if !version.is_empty() {
        metadata.scalars.insert("version", version.into());
    }
    if let Some(date) = metadata.scalars.get_mut("datePublished")
        && let Some((day, _)) = date.split_once('T')
    {
        *date = day.to_owned();
    }
    let structured = datacite(&canonical).and_then(|payload| name_boundaries(payload, found_id));
    for people in metadata.people.values_mut() {
        for person in people {
            let Some(name) = person.name.as_deref() else {
                continue;
            };
            let organization = person.kind.as_deref() == Some("Organization");
            if person.family.is_some() || crate::normalization::keeps_whole(name, organization) {
                continue;
            }
            if let Some((given, family)) = crate::normalization::comma_name(name) {
                let confirmed = structured.as_ref().is_some_and(|table| {
                    table.get(&name_key(&format!("{given} {family}")))
                        == Some(&Some(given.split_whitespace().count()))
                });
                if confirmed || crate::normalization::comma_split_is_person(&given, &family) {
                    person.given = Some(given);
                    person.family = Some(family);
                }
                continue;
            }
            let words = name.split_whitespace().collect::<Vec<_>>();
            if words.is_empty() {
                continue;
            }
            let key = name_key(name);
            let boundary = structured
                .as_ref()
                .and_then(|table| table.get(&key))
                .copied()
                .flatten()
                .or_else(|| {
                    (words.len() == 2
                        && !words
                            .iter()
                            .any(|word| crate::normalization::is_name_part(word)))
                    .then_some(1)
                });
            if let Some(index) = boundary.filter(|&index| index < words.len()) {
                // Only the boundary comes from DataCite, never the spelling or an identity.
                person.given = Some(words[..index].join(" "));
                person.family = Some(words[index..].join(" "));
            }
        }
    }
    let mut related = Map::new();
    if let Some(doi) = mapped(&data, "arxiv", "relatedDoi")?
        .into_iter()
        .filter_map(Value::as_str)
        .find_map(doi)
    {
        related.insert("journalDoi".into(), doi.into());
    }
    let (text, render_notes) = render_citation(&metadata, "preprint", format)?;
    notes.extend(render_notes);
    let mut result = work(&metadata, "preprint", source, Some(&canonical), related);
    if let Some(record) = result.get_mut("record").and_then(Value::as_object_mut) {
        record.remove("arxivId");
        record.insert("arxiv".into(), canonical.into());
    }
    Ok(json!({"work": result, "citation": { "format": format, "text": text }, "notes": notes}))
}

fn github(
    identifier: &str,
    source: &str,
    bytes: &[u8],
    format: &str,
    preferred: bool,
) -> Result<Value, String> {
    let (prefix, filename) = source
        .rsplit_once('/')
        .ok_or("expected a GitHub citation source")?;
    let revision = prefix
        .rsplit('/')
        .next()
        .filter(|sha| {
            sha.len() == 40
                && sha
                    .bytes()
                    .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
        })
        .ok_or("expected a fixed GitHub revision")?;
    let (mut data, source_format) =
        document(filename, bytes, None, None).map_err(|error| format!("{source}: {error}"))?;
    let alternate = if source_format == "cff-1.2.0" {
        let key = path(source_format, "preferredCitation")?;
        data.as_object_mut().and_then(|object| object.remove(key))
    } else {
        None
    };
    let mut notes = Vec::new();
    let mut metadata = provider_record(&mut data, source_format, &mut notes)?;
    if !metadata.scalars.contains_key("name") {
        return Err(format!("{source}: citation metadata has no title"));
    }
    let primary_kind = if source_format == "cff-1.2.0"
        && !metadata.bibliography.contains_key("resourceType")
    {
        "software"
    } else {
        kinds(mapped(&data, source_format, "resourceType")?)
            .map(|(kind, _)| kind)
            .find(|kind| matches!(*kind, "software" | "dataset"))
            .ok_or_else(|| {
                format!("{source}: citation metadata does not identify a supported resource type")
            })?
    };
    metadata
        .bibliography
        .insert("resourceType", primary_kind.into());
    metadata
        .scalars
        .entry("codeRepository")
        .or_insert_with(|| format!("https://github.com/{identifier}"));
    let mut primary = work(&metadata, primary_kind, source, Some(revision), Map::new());
    let resolved = alternate.map(|mut value| {
        let types = mapped(&value, "cff-preferred", "resourceType")?;
        let (kind, render_kind) = kind(types).ok_or_else(|| {
            format!("{source}: citation metadata does not identify a supported resource type")
        })?;
        let mut notes = Vec::new();
        let mut metadata = provider_record(&mut value, "cff-preferred", &mut notes)?;
        if !metadata.scalars.contains_key("name") {
            return Err(format!(
                "{source} preferred citation: citation metadata has no title"
            ));
        }
        metadata
            .bibliography
            .insert("resourceType", render_kind.into());
        Ok::<_, String>((metadata, kind, notes))
    });
    // The notes are about the citation, so they follow the record it cites.
    let selected = match &resolved {
        Some(Ok((record, kind, preferred_notes))) => {
            primary["preferred"] = work(record, kind, source, Some(revision), Map::new());
            if preferred {
                notes.clone_from(preferred_notes);
                (record, *kind)
            } else {
                (&metadata, primary_kind)
            }
        }
        Some(Err(issue)) if !preferred => {
            primary["preferred_issue"] = issue.as_str().into();
            (&metadata, primary_kind)
        }
        Some(Err(issue)) => return Err(issue.clone()),
        None if preferred => return Err(format!("{source}: no preferred citation")),
        None => (&metadata, primary_kind),
    };
    let (text, render_notes) = render_citation(selected.0, selected.1, format)?;
    notes.extend(render_notes);
    Ok(json!({"work": primary, "citation": { "format": format, "text": text }, "notes": notes}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_pinned_crossref_date_and_pagination() -> Result<(), String> {
        let body = br#"{"message":{"DOI":"10.1234/river","title":["River notebook"],"type":"journal-article","author":[{"given":"Ada","family":"Example"}],"issued":{"date-parts":[[2021,3,7]]},"volume":"2","issue":"4","page":"S12-S19"}}"#;
        let result = cite("crossref", "10.1234/river", "test", body, "ris")?;
        assert_eq!(result["work"]["kind"], "article");
        assert_eq!(result["work"]["record"]["datePublished"], "2021-03-07");
        assert_eq!(result["work"]["record"]["pages"], "S12-S19");
        assert!(
            result["citation"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("SP  - S12") && text.contains("EP  - S19"))
        );
        assert!(cite("crossref", "10.1234/another", "test", body, "ris").is_err());
        Ok(())
    }

    #[test]
    fn resolves_datacite_related_dois_and_named_people() -> Result<(), String> {
        let body = br#"{"data":{"attributes":{"doi":"10.1234/river","titles":[{"title":"River notebook"}],"types":{"resourceTypeGeneral":"Dataset"},"creators":[{"name":"Example, Ada","nameType":"Personal","nameIdentifiers":[{"nameIdentifierScheme":"ORCID","nameIdentifier":"https://orcid.org/0000-0002-1825-0097"}]}],"publicationYear":2021,"subjects":[{"subject":"rivers"},{"subject":"water"}],"relatedIdentifiers":[{"relationType":"IsVersionOf","relatedIdentifier":"10.1234/parent"}]}}}"#;
        let result = cite("datacite", "10.1234/river", "test", body, "csl-json")?;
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

    const SHA: &str = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
    const AUTHOR_NOTE: &str = "The citation omits author 1 because the provider gives no name.";
    const DATE_NOTE: &str =
        "The citation omits the publication date because the provider's is not a valid date.";

    /// One provider response with `date` in the provider's date field (raw JSON, or raw text for
    /// arXiv and CFF) and `authors` as the provider's author list.
    fn response(provider: &str, date: &str, authors: &str) -> String {
        match provider {
            "crossref" => format!(
                r#"{{"message":{{"DOI":"10.1234/river","title":["River notebook"],"type":"journal-article","author":{authors},"issued":{{"date-parts":{date}}}}}}}"#
            ),
            "datacite" => format!(
                r#"{{"data":{{"attributes":{{"doi":"10.1234/river","titles":[{{"title":"River notebook"}}],"types":{{"resourceTypeGeneral":"Dataset"}},"creators":{authors},"publicationYear":{date}}}}}}}"#
            ),
            "datacite-dates" => format!(
                r#"{{"data":{{"attributes":{{"doi":"10.1234/river","titles":[{{"title":"River notebook"}}],"types":{{"resourceTypeGeneral":"Dataset"}},"creators":{authors},"dates":[{{"dateType":"Issued","date":{date}}}]}}}}}}"#
            ),
            "arxiv" => format!(
                r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>https://arxiv.org/abs/2101.00001v1</id><title>River notebook</title><published>{date}</published>{authors}</entry></feed>"#
            ),
            "github" => format!(
                "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: River notebook\ndate-released: {date}\nauthors:\n{authors}"
            ),
            "github-preferred" => format!(
                "cff-version: 1.2.0\nmessage: Cite this software.\ntitle: River notebook\nauthors:\n  - name: Lab\npreferred-citation:\n  type: article\n  title: River paper\n  date-published: {date}\n  authors:\n{}",
                authors
                    .lines()
                    .map(|line| format!("  {line}\n"))
                    .collect::<String>()
            ),
            "github-codemeta" => format!(
                r#"{{"@context":"https://w3id.org/codemeta/3.0","@type":"SoftwareSourceCode","name":"River notebook","datePublished":{date},"author":{authors}}}"#
            ),
            _ => unreachable!("{provider}"),
        }
    }

    /// The provider's author list: one entry with no name, then Ada Example.
    fn nameless_first(provider: &str) -> &'static str {
        match provider {
            "crossref" => r#"[{"sequence":"first"},{"given":"Ada","family":"Example"}]"#,
            "datacite" | "datacite-dates" => {
                r#"[{"nameType":"Personal"},{"name":"Example, Ada","nameType":"Personal"}]"#
            }
            "arxiv" => "<author><name> </name></author><author><name>Ada Example</name></author>",
            "github" | "github-preferred" => {
                "  - affiliation: Lab\n  - given-names: Ada\n    family-names: Example\n"
            }
            "github-codemeta" => {
                r#"[{"@type":"Person"},{"@type":"Person","givenName":"Ada","familyName":"Example"}]"#
            }
            _ => unreachable!("{provider}"),
        }
    }

    fn named(provider: &str) -> &'static str {
        match provider {
            "crossref" => r#"[{"given":"Ada","family":"Example"}]"#,
            "datacite" | "datacite-dates" => r#"[{"name":"Example, Ada","nameType":"Personal"}]"#,
            "arxiv" => "<author><name>Ada Example</name></author>",
            "github" | "github-preferred" => "  - given-names: Ada\n    family-names: Example\n",
            "github-codemeta" => r#"[{"@type":"Person","givenName":"Ada","familyName":"Example"}]"#,
            _ => unreachable!("{provider}"),
        }
    }

    /// Cite through the same entry point the CLI and the Worker call; return the cited work.
    fn cited(provider: &str, body: &str) -> Result<(Value, Vec<String>), String> {
        let github =
            |file: &str| format!("https://raw.githubusercontent.com/example/river/{SHA}/{file}");
        let result = match provider {
            "crossref" => cite(
                "crossref",
                "10.1234/river",
                "test",
                body.as_bytes(),
                "csl-json",
            )?,
            "datacite" | "datacite-dates" => cite(
                "datacite",
                "10.1234/river",
                "test",
                body.as_bytes(),
                "csl-json",
            )?,
            "arxiv" => cite("arxiv", "2101.00001", "test", body.as_bytes(), "csl-json")?,
            "github" | "github-preferred" => cite(
                provider,
                "example/river",
                &github("CITATION.cff"),
                body.as_bytes(),
                "csl-json",
            )?,
            "github-codemeta" => cite(
                "github",
                "example/river",
                &github("codemeta.json"),
                body.as_bytes(),
                "csl-json",
            )?,
            _ => unreachable!("{provider}"),
        };
        let work = if provider == "github-preferred" {
            result["work"]["preferred"]["record"].clone()
        } else {
            result["work"]["record"].clone()
        };
        let notes = serde_json::from_value(result["notes"].clone()).map_err(|e| e.to_string())?;
        Ok((work, notes))
    }

    #[test]
    fn keeps_a_valid_provider_date_and_omits_any_other_with_a_note() {
        let cases = [
            ("crossref", "[[2021,3,7]]", Some("2021-03-07")),
            ("crossref", "[[2021]]", Some("2021")),
            ("crossref", "[[null]]", None),
            ("crossref", "[[]]", None),
            ("crossref", "[]", None),
            ("crossref", r#"[["2020"]]"#, None),
            ("crossref", "[[2020.5]]", None),
            ("crossref", "[[-5]]", None),
            ("crossref", "[[0]]", None),
            ("crossref", "[[10000]]", None),
            ("crossref", "[[2020,0]]", None),
            ("crossref", "[[2020,13]]", None),
            ("crossref", "[[2021,2,29]]", None),
            ("crossref", "[[2020,1,2,3]]", None),
            ("crossref", "[[null],[2020]]", None),
            ("datacite", "2021", Some("2021")),
            ("datacite", r#""2021""#, Some("2021")),
            ("datacite", "[2026]", None),
            ("datacite", "-1", None),
            ("datacite", "1e20", None),
            ("datacite", r#""n.d.""#, None),
            ("datacite-dates", r#""2021-03-07""#, Some("2021-03-07")),
            ("datacite-dates", r#""2020-13-40""#, None),
            ("datacite-dates", r#""2020/2021""#, None),
            ("arxiv", "2021-03-07T03:04:05Z", Some("2021-03-07")),
            ("arxiv", "2021-03-07", Some("2021-03-07")),
            ("arxiv", "x", None),
            ("arxiv", "2021-02-30T00:00:00Z", None),
            ("github", "2021-03-07", Some("2021-03-07")),
            ("github", "\"2020-13-40\"", None),
            ("github", "n.d.", None),
            ("github-preferred", "2021-03-07", Some("2021-03-07")),
            ("github-preferred", "\"x\"", None),
            ("github-codemeta", r#""2021-03-07""#, Some("2021-03-07")),
            ("github-codemeta", r#"["2020"]"#, None),
            ("github-codemeta", r#""2020-13-40""#, None),
            ("github-codemeta", "2020", Some("2020")),
        ];
        for (provider, date, expected) in cases {
            let body = response(provider, date, named(provider));
            let (work, notes) =
                cited(provider, &body).unwrap_or_else(|error| panic!("{provider} {date}: {error}"));
            assert_eq!(
                work["datePublished"].as_str(),
                expected,
                "{provider} {date}"
            );
            assert_eq!(
                notes.iter().any(|note| note == DATE_NOTE),
                expected.is_none(),
                "{provider} {date}: {notes:?}"
            );
        }
    }

    #[test]
    fn keeps_an_organisation_author_of_a_github_repository() -> Result<(), String> {
        let cff = "  - name: Example Lab\n  - given-names: Ada\n    family-names: Example\n";
        let codemeta = r#"[{"@type":"Organization","name":"Example Lab"},{"@type":"Person","givenName":"Ada","familyName":"Example"}]"#;
        for (provider, date, authors) in [
            ("github", "2021-03-07", cff),
            ("github-preferred", "2021-03-07", cff),
            ("github-codemeta", r#""2021-03-07""#, codemeta),
        ] {
            let (work, notes) = cited(provider, &response(provider, date, authors))?;
            assert_eq!(
                work["author"][0]["name"], "Example Lab",
                "{provider}: {work}"
            );
            assert_eq!(
                work["author"][0]["organization"], true,
                "{provider}: {work}"
            );
            assert_eq!(work["author"][1]["family"], "Example", "{provider}: {work}");
            assert!(
                !notes.iter().any(|note| note.contains("gives no name")),
                "{provider}: {notes:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn omits_a_person_with_no_name_and_keeps_the_others() -> Result<(), String> {
        for provider in [
            "crossref",
            "datacite",
            "arxiv",
            "github",
            "github-preferred",
            "github-codemeta",
        ] {
            let date = match provider {
                "crossref" => "[[2021]]",
                "arxiv" => "2021-03-07T00:00:00Z",
                _ => "2021",
            };
            let body = response(provider, date, nameless_first(provider));
            let (work, notes) =
                cited(provider, &body).unwrap_or_else(|error| panic!("{provider}: {error}"));
            let authors = work["author"].as_array().map(Vec::len);
            assert_eq!(authors, Some(1), "{provider}: {work}");
            assert_eq!(work["author"][0]["name"], "Ada Example", "{provider}");
            assert!(
                notes.iter().any(|note| note == AUTHOR_NOTE),
                "{provider}: {notes:?}"
            );
        }
        // A local file is checked, not cited: the missing name stays an error there.
        let body = response("github", "2021-03-07", nameless_first("github"));
        let (doc, format) = document("CITATION.cff", body.as_bytes(), None, None)?;
        assert_eq!(
            crate::metadata::record(&doc, format).err().as_deref(),
            Some("author: expected a name")
        );
        Ok(())
    }

    #[test]
    fn splits_arxiv_names_only_at_a_known_boundary() {
        let datacite = br#"{"data":{"attributes":{"doi":"10.48550/arXiv.2101.00001","creators":[{"name":"Beethoven, Ludwig van","givenName":"Ludwig","familyName":"van Beethoven"}]}}}"#;
        let institute = br#"{"data":{"attributes":{"doi":"10.48550/arXiv.2101.00001","creators":[{"name":"Example Institute, Ada","givenName":"Ada","familyName":"Example Institute"}]}}}"#;
        let cases = [
            ("Ada Example", None, Some(("Ada", "Example"))),
            ("Example, Ada", None, Some(("Ada", "Example"))),
            (
                "Example, Ada",
                Some(&datacite[..]),
                Some(("Ada", "Example")),
            ),
            (
                "Picard, Jean-Luc, Jr.",
                None,
                Some(("Jean-Luc", "Picard Jr.")),
            ),
            ("Picard Jr.", None, None),
            ("van Beethoven", None, None),
            ("Ada van Example", None, None),
            (
                "Ludwig van Beethoven",
                Some(&datacite[..]),
                Some(("Ludwig", "van Beethoven")),
            ),
            ("Example Lab", None, None),
            ("University of California, Berkeley", None, None),
            ("Ada Example, PhD", None, None),
            ("Example, Ada, M.D.", None, None),
            (
                "Example Institute, Ada",
                Some(&institute[..]),
                Some(("Ada", "Example Institute")),
            ),
        ];
        for (name, enrichment, expected) in cases {
            let body = response(
                "arxiv",
                "2021-03-07T00:00:00Z",
                &format!("<author><name>{name}</name></author>"),
            );
            let result = cite_arxiv("2101.00001", "test", body.as_bytes(), "csl-json", |_| {
                enrichment
            })
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            let author = &result["work"]["record"]["author"][0];
            let split = author["given"].as_str().zip(author["family"].as_str());
            assert_eq!(split, expected, "{name}");
        }
    }

    #[test]
    fn reads_openalex_evidence_with_null_or_missing_lists() -> Result<(), String> {
        let selected = json!({"record": {"identifier": "10.1234/river"}});
        let references = br#"{"references":[]}"#;
        for authorships in [
            "",
            r#","authorships":null"#,
            r#","authorships":[]"#,
            r#","authorships":[{"raw_author_name":"Ada Example"}]"#,
            r#","authorships":[{"raw_author_name":"Ada Example","contributor_roles":null}]"#,
        ] {
            let work: Value = serde_json::from_str(&format!(
                r#"{{"id":"https://openalex.org/W1","doi":"https://doi.org/10.1234/river"{authorships}}}"#
            ))
            .map_err(|error| error.to_string())?;
            let evidence = openalex_evidence("W1", &work, references, &selected)
                .unwrap_or_else(|error| panic!("{authorships}: {error}"));
            for item in evidence["authorships"].as_array().into_iter().flatten() {
                assert_eq!(item["contributor_roles"], json!([]), "{authorships}");
            }
        }
        Ok(())
    }

    #[test]
    fn types_and_splits_a_datacite_creator_by_name_type() -> Result<(), String> {
        let ada = Some(("Ada", "Example"));
        for (creator, kind, name, split) in [
            (
                r#""Example, Ada","nameType":"Personal""#,
                "Person",
                None,
                ada,
            ),
            (
                r#""Example, Ada","nameType":"personal""#,
                "Person",
                None,
                ada,
            ),
            (
                r#""Example, Ada","nameType":"Personal","givenName":"Ada","familyName":"Example""#,
                "Person",
                None,
                ada,
            ),
            (
                r#""Example, Ada","givenName":"Ada","familyName":"Example""#,
                "Person",
                None,
                ada,
            ),
            (
                r#""Plato","nameType":"Personal""#,
                "Person",
                Some("Plato"),
                None,
            ),
            // "Family, Given" is DataCite's form for a person, whatever the words.
            (
                r#""Lab, Ada","nameType":"Personal""#,
                "Person",
                None,
                Some(("Ada", "Lab")),
            ),
            (r#""Example, Ada""#, "Person", None, ada),
            (r#""Example, Ada","nameType":null"#, "Person", None, ada),
            (r#""Example, Ada","nameType":"""#, "Person", None, ada),
            (r#""Example, Ada","nameType":"Robot""#, "Person", None, ada),
            (
                r#""University of California, Berkeley""#,
                "Person",
                Some("University of California, Berkeley"),
                None,
            ),
            (
                r#""University of California, Berkeley","nameType":"Robot""#,
                "Person",
                Some("University of California, Berkeley"),
                None,
            ),
            (
                r#""Ada Example, PhD""#,
                "Person",
                Some("Ada Example, PhD"),
                None,
            ),
            (
                r#""Lens, Mirror, Prism""#,
                "Person",
                Some("Lens, Mirror, Prism"),
                None,
            ),
            (
                r#""Example, Ada","nameType":"Organizational""#,
                "Organization",
                Some("Example, Ada"),
                None,
            ),
            (
                r#""Berkeley, Campus","nameType":"organizational""#,
                "Organization",
                Some("Berkeley, Campus"),
                None,
            ),
        ] {
            let body = response("datacite", "2021", &format!(r#"[{{"name":{creator}}}]"#));
            let result = cite(
                "datacite",
                "10.1234/river",
                "test",
                body.as_bytes(),
                "codemeta",
            )
            .map_err(|error| format!("{creator}: {error}"))?;
            let text = result["citation"]["text"].as_str().unwrap_or_default();
            let codemeta: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
            let author = &codemeta["author"][0];
            assert_eq!(author["@type"], kind, "{creator}");
            assert_eq!(author["name"].as_str(), name, "{creator}");
            let reported = &result["work"]["record"]["author"][0];
            for author in [
                (&author["givenName"], &author["familyName"]),
                (&reported["given"], &reported["family"]),
            ] {
                assert_eq!(author.0.as_str().zip(author.1.as_str()), split, "{creator}");
            }
        }
        for wrong in ["5", "true", r#"["Personal"]"#, "{}"] {
            let body = response(
                "datacite",
                "2021",
                &format!(r#"[{{"name":"Example, Ada","nameType":{wrong}}}]"#),
            );
            let result = cite(
                "datacite",
                "10.1234/river",
                "test",
                body.as_bytes(),
                "bibtex",
            );
            assert_eq!(
                result.err().as_deref(),
                Some("expected a string"),
                "{wrong}"
            );
        }
        Ok(())
    }

    #[test]
    fn types_a_crossref_author_with_one_name_as_an_organization() -> Result<(), String> {
        let body = response(
            "crossref",
            "[[2021,3,7]]",
            r#"[{"name":"River Commons"},{"given":"Ada","family":"Example"},{"family":"Plato"}]"#,
        )
        .replace("journal-article", "dataset");
        for (format, expected) in [
            ("codemeta", r#""@type": "Organization","#),
            ("cff", r#"name: "River Commons""#),
        ] {
            let result = cite("crossref", "10.1234/river", "test", body.as_bytes(), format)?;
            let text = result["citation"]["text"].as_str().unwrap_or_default();
            assert_eq!(text.matches(expected).count(), 1, "{text}");
        }
        Ok(())
    }

    #[test]
    fn reads_every_providers_text_as_plain_text() -> Result<(), String> {
        let raw = "A <i>Homo</i> &amp; B, a < b";
        let plain = "A Homo & B, a < b";
        let xml = raw.replace('&', "&amp;").replace('<', "&lt;");
        for (provider, date, text, extra) in [
            (
                "crossref",
                "[[2021]]",
                raw,
                r#""container-title":["J &amp; K"],"publisher":"L &amp; M","abstract":"<jats:p>One</jats:p><jats:p>two</jats:p>","DOI""#,
            ),
            (
                "datacite",
                "2021",
                raw,
                r#""publisher":"L &amp; M","descriptions":[{"descriptionType":"Abstract","description":"<p>One</p><p>two</p>"}],"doi""#,
            ),
            (
                "arxiv",
                "2021-03-07",
                xml.as_str(),
                "<summary>One&lt;br/&gt;two</summary><title>",
            ),
            (
                "github",
                "2021-03-07",
                raw,
                "abstract: <p>One</p><p>two</p>\ntitle:",
            ),
            (
                "github-preferred",
                "2021-03-07",
                raw,
                "journal: J &amp; K\n  title:",
            ),
            (
                "github-codemeta",
                "2021",
                raw,
                r#""description":"<p>One</p><p>two</p>","name""#,
            ),
        ] {
            let key = match provider {
                "crossref" => r#""DOI""#,
                "datacite" => r#""doi""#,
                "arxiv" => "<title>",
                "github-codemeta" => r#""name""#,
                _ => "title:",
            };
            let title = if provider == "github-preferred" {
                "River paper"
            } else {
                "River notebook"
            };
            let body = response(provider, date, named(provider));
            // The preferred citation's title is the last one; the other formats have one key.
            let at = if provider.starts_with("github-p") {
                body.rfind(key)
            } else {
                body.find(key)
            }
            .ok_or("no key")?;
            let mut body = body;
            body.replace_range(at..at + key.len(), extra);
            let body = body.replace(title, text);
            let (work, _) = cited(provider, &body).map_err(|e| format!("{provider}: {e}"))?;
            assert_eq!(work["name"], plain, "{provider}");
            for (term, expected) in [
                ("description", "One two"),
                ("containerTitle", "J & K"),
                ("publisher", "L & M"),
            ] {
                if let Some(value) = work.get(term) {
                    assert_eq!(value, expected, "{provider}");
                }
            }
            assert_eq!(
                work.get("description").is_none(),
                provider == "github-preferred",
                "{provider}"
            );
            assert_eq!(
                work.get("containerTitle").is_some(),
                matches!(provider, "crossref" | "github-preferred"),
                "{provider}"
            );
        }
        let body = response("crossref", "[[2021]]", "[]").replace("River notebook", "<i></i>");
        assert_eq!(
            cited("crossref", &body).err().as_deref(),
            Some("test: citation metadata has no title")
        );
        Ok(())
    }

    #[test]
    fn notes_a_date_that_cff_output_omits() -> Result<(), String> {
        let note = "CITATION.cff omits the release date because it is not a YYYY-MM-DD date.";
        for (provider, date, full) in [
            ("datacite", "2021", false),
            ("datacite-dates", r#""2021-03""#, false),
            ("datacite-dates", r#""2021-03-07""#, true),
            ("datacite-dates", r#""2021-03-07T01:02:03Z""#, true),
            ("github", "2021", false),
            ("github", "2021-03-07", true),
        ] {
            let body = response(provider, date, named(provider));
            let source =
                format!("https://raw.githubusercontent.com/example/river/{SHA}/CITATION.cff");
            let (name, id) = if provider == "github" {
                (provider, "example/river")
            } else {
                ("datacite", "10.1234/river")
            };
            let cite = |format| cite(name, id, &source, body.as_bytes(), format);
            let result = cite("cff")?;
            let text = result["citation"]["text"].as_str().unwrap_or_default();
            assert_eq!(text.contains("date-released:"), full, "{provider} {date}");
            let expected = if full { json!([]) } else { json!([note]) };
            assert_eq!(result["notes"], expected, "{provider} {date}");
            // CodeMeta takes a partial date, so nothing is lost there.
            let result = cite("codemeta")?;
            let text = result["citation"]["text"].as_str().unwrap_or_default();
            assert!(
                text.contains(r#""datePublished": "2021"#),
                "{provider} {date}"
            );
            assert_eq!(result["notes"], json!([]), "{provider} {date}");
        }
        Ok(())
    }

    #[test]
    fn reads_the_kind_of_a_github_codemeta_file_from_its_type() -> Result<(), String> {
        for (kind, expected) in [
            (r#""SoftwareSourceCode""#, Some("software")),
            (r#""SoftwareApplication""#, Some("software")),
            (r#""schema:SoftwareApplication""#, Some("software")),
            (
                r#""https://schema.org/SoftwareApplication""#,
                Some("software"),
            ),
            (r#"["SoftwareApplication"]"#, Some("software")),
            (
                r#"["CreativeWork","SoftwareApplication"]"#,
                Some("software"),
            ),
            (
                r#"["SoftwareSourceCode","SoftwareApplication"]"#,
                Some("software"),
            ),
            (r#"["Dataset","SoftwareSourceCode"]"#, Some("dataset")),
            (r#""schema:Dataset""#, Some("dataset")),
            (r#""softwareapplication""#, None),
            (r#""ScholarlyArticle""#, None),
            ("[]", None),
            ("null", None),
        ] {
            let body = response("github-codemeta", "2021", named("github-codemeta")).replacen(
                r#""SoftwareSourceCode""#,
                kind,
                1,
            );
            let source =
                format!("https://raw.githubusercontent.com/example/river/{SHA}/codemeta.json");
            let result = cite(
                "github",
                "example/river",
                &source,
                body.as_bytes(),
                "bibtex",
            );
            let found = result
                .as_ref()
                .ok()
                .and_then(|value| value["work"]["kind"].as_str());
            assert_eq!(found, expected, "{kind}: {result:?}");
        }
        Ok(())
    }
}
