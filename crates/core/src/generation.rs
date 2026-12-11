use crate::{
    archive::archive_base64,
    citation_export,
    crosswalk::path,
    generation_templates::{TemplatePerson, TemplateRecord, render as templates},
    metadata::{self, Metadata},
    render::{Renderer, document as render_document, full_date, json_bytes},
};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const FORM_FIELDS: &[(&str, &str)] = &[
    ("title", "name"),
    ("description", "description"),
    ("version", "version"),
    ("license", "license"),
    ("repository", "codeRepository"),
];

pub fn export(path: &str, bytes: &[u8], format: &str) -> Result<String, String> {
    export_with_workspace(path, bytes, format, None)
}

pub fn export_with_workspace(
    path: &str,
    bytes: &[u8],
    format: &str,
    workspace: Option<&[u8]>,
) -> Result<String, String> {
    let source = metadata::read(path, bytes, None, workspace)?;
    let result = match format {
        "cff" | "zenodo" | "codemeta" | "codemeta-3.0" | "codemeta-4.0" => {
            string(Renderer::parse(format)?.render(&source)?)?
        }
        _ => citation_export::render(&source, format)?.text,
    };
    Ok(result)
}

pub fn generate(path: &str, bytes: &[u8], archive: bool) -> Result<Value, String> {
    generate_with_names(path, bytes, archive, &[])
}

pub fn generate_with_names(
    path: &str,
    bytes: &[u8],
    archive: bool,
    names: &[NameCorrection],
) -> Result<Value, String> {
    let (document, source, review) = reviewed_document(path, bytes, names)?;
    let authors = source
        .people
        .get("author")
        .ok_or("generation requires source authors")?;
    if authors.is_empty() || !source.scalars.contains_key("name") {
        return Err("generation requires a source name and authors".into());
    }
    let dataset = source
        .bibliography
        .get("resourceType")
        .is_some_and(|kind| matches!(kind.as_str(), "Dataset" | "dataset"));
    let mut files = IndexMap::new();
    let mut notes = Vec::new();
    for (name, renderer) in [
        ("CITATION.cff", Renderer::Cff),
        ("codemeta.json", Renderer::Codemeta3),
        (".zenodo.json", Renderer::Zenodo),
    ] {
        let authored = name == "codemeta.json" && source.format.starts_with("codemeta")
            || name == "CITATION.cff" && source.format == metadata::CFF;
        if authored {
            let text = if name == "codemeta.json" && !names.is_empty() {
                string(json_bytes(&document)?)?
            } else {
                string(bytes.to_vec())?
            };
            files.insert(name.into(), text);
        } else {
            match renderer.render(&source) {
                Ok(rendered) => {
                    if name != "codemeta.json"
                        && source
                            .scalars
                            .get("datePublished")
                            .is_some_and(|date| full_date(date).is_none())
                    {
                        notes.push(format!(
                            "{name} omits the release date because it is not a YYYY-MM-DD date."
                        ));
                    }
                    files.insert(name.into(), string(rendered)?);
                }
                // Zenodo takes one licence ID, so a dual-licensed crate would otherwise get no bundle.
                Err(error) if name == ".zenodo.json" => {
                    notes.push(format!("{name} not generated: {error}"));
                }
                Err(error) => return Err(error),
            }
        }
    }
    for (format, filename) in [
        ("bibtex", "citation.bib"),
        ("csl-json", "citation.csl.json"),
        ("apa", "citation.apa.txt"),
        ("jsonld", "schema.jsonld"),
        ("datacite", "citation.datacite.xml"),
        ("ris", "citation.ris"),
        ("endnote", "citation.enw"),
    ] {
        match citation_export::render(&source, format) {
            Ok(output) => {
                for note in output.notes {
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
                files.insert(filename.into(), output.text);
            }
            Err(error)
                if format == "datacite"
                    || dataset && matches!(format, "apa" | "endnote" | "jsonld") =>
            {
                notes.push(format!("{filename} not generated: {error}"));
            }
            Err(error) => return Err(error),
        }
    }
    let (templates, template_notes) = package_templates(&source);
    let mut result = json!({
        "files": files, "review": review, "notes": notes,
        "findings": [],
        "templates": templates, "template_notes": template_notes,
    });
    if archive {
        result["zip"] = archive_base64(&files)?.into();
    }
    Ok(result)
}

#[derive(Deserialize)]
pub struct NameCorrection {
    pub given: String,
    pub family: String,
}

#[derive(Serialize)]
struct ReviewName {
    index: usize,
    original: String,
    given: String,
    family: String,
}

fn reviewed_document(
    path: &str,
    bytes: &[u8],
    names: &[NameCorrection],
) -> Result<(Value, Metadata, Vec<ReviewName>), String> {
    let (mut document, format) = metadata::document(path, bytes, None, None)?;
    let mut record = metadata::record(&document, format)?;
    let authors = record
        .people
        .get_mut("author")
        .map_or(&mut [][..], Vec::as_mut_slice);
    let review: Vec<_> = authors
        .iter()
        .enumerate()
        .filter_map(|(index, person)| {
            let original = person
                .name
                .as_deref()
                .filter(|_| person.given.is_none() && person.family.is_none())?;
            let organization = person.kind.as_deref() == Some("Organization");
            if crate::normalization::keeps_whole(original, organization) {
                return None;
            }
            let (given, family) = crate::normalization::split_name(original);
            Some(ReviewName {
                index,
                original: original.into(),
                given,
                family,
            })
        })
        .collect();
    if names.is_empty() {
        return Ok((document, record, review));
    }
    if names.len() != review.len() {
        return Err("The authors changed. Open Author names and review them again.".into());
    }
    for (name, correction) in review.iter().zip(names) {
        let author = &mut authors[name.index];
        author.given = corrected_part(&correction.given);
        author.family = corrected_part(&correction.family);
        if author.given.is_none() && author.family.is_none() {
            return Err("Enter a name for each reviewed author.".into());
        }
        author.name = None;
    }
    if format.starts_with("codemeta") {
        let (role, slots) = author_slots(format)?;
        let stored = document.get_mut(role).ok_or("Missing authored names.")?;
        let nodes = match stored {
            Value::Array(nodes) => nodes.as_mut_slice(),
            node => std::slice::from_mut(node),
        };
        let mut people = nodes
            .iter_mut()
            .filter(|node| !is_role(node, &slots))
            .enumerate();
        for name in &review {
            let (_, node) = people
                .find(|(index, _)| *index == name.index)
                .ok_or("Missing authored name.")?;
            let node = node
                .as_object_mut()
                .ok_or("An authored name must be an object.")?;
            let author = &authors[name.index];
            node.shift_remove(slots.name);
            for (key, part) in [(slots.given, &author.given), (slots.family, &author.family)] {
                if let Some(part) = part {
                    node.insert(key.into(), part.as_str().into());
                }
            }
        }
        crate::project::text(&json_bytes(&document)?)?;
    }
    Ok((document, record, review))
}

fn corrected_part(raw: &str) -> Option<String> {
    let text = metadata::normalized(raw);
    (!text.is_empty()).then_some(text)
}

fn is_role(node: &Value, slots: &AuthorSlots) -> bool {
    metadata::jsonld_keyword(node, slots.kind)
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.trim() == "Role")
}

fn package_templates(source: &Metadata) -> (Map<String, Value>, Vec<String>) {
    let field = |term| source.scalars.get(term).map(String::as_str);
    let keywords: Vec<_> = source
        .keywords
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .collect();
    let people = source.people.get("author").into_iter().flatten();
    let parts: Vec<_> = people
        .clone()
        .map(|author| {
            author
                .name
                .as_deref()
                .filter(|_| author.given.is_none() && author.family.is_none())
                .map_or_else(
                    || {
                        (
                            author.given.clone().unwrap_or_default(),
                            author.family.clone().unwrap_or_default(),
                        )
                    },
                    |name| {
                        let organization = author.kind.as_deref() == Some("Organization");
                        if crate::normalization::keeps_whole(name, organization) {
                            (String::new(), name.to_owned())
                        } else {
                            crate::normalization::split_name(name)
                        }
                    },
                )
        })
        .collect();
    let authors: Vec<_> = people
        .zip(&parts)
        .map(|(author, (given, family))| TemplatePerson {
            given,
            family,
            orcid: author.orcid.as_deref().filter(|id| !id.contains("://")),
        })
        .collect();
    templates(&TemplateRecord {
        name: field("name").unwrap_or_default(),
        version: field("version"),
        description: field("description"),
        license: field("license"),
        repository: field("codeRepository"),
        keywords: &keywords,
        authors: &authors,
    }).unwrap_or_else(|| (Map::new(), vec!["Package templates need a short title and structured names, licence, version and keywords.".into()]))
}

fn string(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub fn details(file: &str, bytes: &[u8]) -> Result<Value, String> {
    details_with_names(file, bytes, &[])
}

pub fn details_with_names(
    file: &str,
    bytes: &[u8],
    names: &[NameCorrection],
) -> Result<Value, String> {
    let (raw, record, _) = reviewed_document(file, bytes, names)?;
    let format = record.format;
    let (document, format) = if format.starts_with("codemeta") {
        (raw, format)
    } else {
        (
            render_document(&record, "codemeta", true)?.into(),
            "codemeta",
        )
    };
    let (role, slots) = author_slots(format)?;
    let stored = document
        .get(role)
        .into_iter()
        .flat_map(|node| {
            if let Some(nodes) = node.as_array() {
                nodes.iter().collect::<Vec<_>>()
            } else {
                vec![node]
            }
        })
        .filter(|node| !is_role(node, &slots));
    let authors: Vec<_> = record.people.get("author").into_iter().flatten().zip(stored)
        .map(|(person, original)| json!({
            "given": person.given.as_deref().filter(|_| person.family.is_some()).unwrap_or_default(),
            "family": person.family.as_deref().or(person.name.as_deref()).or(person.given.as_deref()).unwrap_or_default(),
            "organization": person.kind.as_deref() == Some("Organization"),
            "metadata": original,
        })).collect();
    let mut details = Map::new();
    for &(key, term) in FORM_FIELDS {
        details.insert(
            key.into(),
            record.scalars.get(term).cloned().unwrap_or_default().into(),
        );
    }
    details.insert("authors".into(), authors.into());
    details.insert("document".into(), document);
    Ok(details.into())
}

pub fn draft(details: &Value) -> Result<Vec<u8>, String> {
    let mut doc = match details.get("document") {
        Some(Value::Object(document)) => document.clone(),
        None => Map::new(),
        _ => return Err("form document must be a metadata object".into()),
    };
    doc.entry("@context")
        .or_insert_with(|| metadata::CM3.into());
    let format = metadata::cm_format(&Value::Object(doc.clone()))?;
    doc.entry(path(format, "resourceType")?)
        .or_insert_with(|| "SoftwareSourceCode".into());
    for &(key, term) in FORM_FIELDS {
        let aliases = path(format, term)?.split(" | ").collect::<Vec<_>>();
        let current = aliases
            .iter()
            .find(|field| doc.contains_key(**field))
            .copied()
            .unwrap_or(aliases[0]);
        for field in aliases {
            doc.shift_remove(field);
        }
        if let Some(value) = form_text(details, key)? {
            doc.insert(current.into(), value.into());
        }
    }
    let (role, slots) = author_slots(format)?;
    let raw_authors = details
        .get("authors")
        .and_then(Value::as_array)
        .ok_or("form authors must be a list")?;
    let mut authors = Vec::new();
    for author in raw_authors {
        let mut metadata = author
            .get("metadata")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let given = form_text(author, "given")?;
        let family = form_text(author, "family")?;
        if given.is_none() && family.is_none() {
            continue;
        }
        let org = author
            .get("organization")
            .and_then(Value::as_bool)
            .unwrap_or_default();
        if !org
            && given.is_none()
            && metadata.contains_key(slots.given) != metadata.contains_key(slots.family)
            && [slots.given, slots.family, slots.name]
                .iter()
                .any(|key| metadata.get(*key).and_then(Value::as_str) == family)
        {
            authors.push(metadata.into());
            continue;
        }
        for field in [slots.given, slots.family, slots.name, slots.kind] {
            metadata.shift_remove(field);
            if let Some(alias) = field.strip_prefix('@') {
                metadata.shift_remove(alias);
            }
        }
        metadata.insert(
            slots.kind.into(),
            if org { "Organization" } else { "Person" }.into(),
        );
        for (field, value) in [
            (slots.given, if org { None } else { given }),
            (if org { slots.name } else { slots.family }, family),
        ] {
            if let Some(value) = value {
                metadata.insert(field.into(), value.into());
            }
        }
        authors.push(metadata.into());
    }
    if let Some(old) = doc.get(role).and_then(Value::as_array) {
        authors.extend(old.iter().filter(|node| is_role(node, &slots)).cloned());
    }
    doc.insert(role.into(), Value::Array(authors));
    let bytes = json_bytes(&doc)?;
    crate::project::text(&bytes)?;
    Ok(bytes)
}

struct AuthorSlots {
    given: &'static str,
    family: &'static str,
    name: &'static str,
    kind: &'static str,
}

fn author_slots(format: &str) -> Result<(&'static str, AuthorSlots), String> {
    // Older contexts omit newer agent slots. They use the same schema.org properties.
    let format = if format == "codemeta-2" {
        "codemeta"
    } else {
        format
    };
    let role = path(format, "author")?;
    let leaf = |suffix| {
        path(format, suffix)?
            .strip_prefix(role)
            .and_then(|path| path.strip_prefix('.'))
            .ok_or_else(|| "invalid author slot".to_owned())
    };
    let slots = AuthorSlots {
        given: leaf("author.givenName")?,
        family: leaf("author.familyName")?,
        name: leaf("author.name")?,
        kind: leaf("author.resourceType")?,
    };
    Ok((
        role.strip_suffix("[]").ok_or("invalid author list slot")?,
        slots,
    ))
}

fn form_text<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    let Some(value) = value.get(key) else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .ok_or_else(|| format!("{key}: expected text"))?
        .trim();
    Ok((!text.is_empty()).then_some(text))
}
