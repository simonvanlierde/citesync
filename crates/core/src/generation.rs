use crate::{
    archive::archive_base64,
    citation_export,
    crosswalk::path,
    generation_templates::{TemplatePerson, TemplateRecord, render as templates},
    metadata::{self, Metadata},
    render::{Renderer, document as render_document, json_bytes},
};
use indexmap::IndexMap;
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
    let source = metadata::read(path, bytes, None, None)?;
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
            files.insert(name.into(), string(bytes.to_vec())?);
        } else {
            match renderer.render(&source) {
                Ok(rendered) => {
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
    let review: Vec<_> = source
        .people
        .get("author")
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, person)| {
            if person.kind.as_deref() == Some("Organization") {
                return None;
            }
            let name = person
                .name
                .as_deref()
                .filter(|_| person.given.is_none() && person.family.is_none())?;
            let (given, family) = crate::normalization::split_name(name);
            Some(json!({"index": index, "original": name, "given": given, "family": family}))
        })
        .collect();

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

fn package_templates(source: &Metadata) -> (Map<String, Value>, Vec<String>) {
    let field = |term| source.scalars.get(term).map(String::as_str);
    let keywords: Vec<_> = source
        .keywords
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .collect();
    let authors: Vec<_> = source
        .people
        .get("author")
        .into_iter()
        .flatten()
        .map(|author| {
            let (given, family) = author
                .name
                .as_deref()
                .filter(|_| author.given.is_none() && author.family.is_none())
                .map_or_else(
                    || {
                        (
                            author.given.as_deref().unwrap_or_default(),
                            author.family.as_deref().unwrap_or_default(),
                        )
                    },
                    crate::normalization::split_name,
                );
            TemplatePerson {
                given,
                family,
                orcid: author.orcid.as_deref().filter(|id| !id.contains("://")),
            }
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
    let (raw, format) = metadata::document(file, bytes, None, None)?;
    let record = metadata::record(&raw, format)?;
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
        .filter(|node| {
            crate::metadata::jsonld_keyword(node, slots.kind).and_then(Value::as_str)
                != Some("Role")
        });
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
        authors.extend(
            old.iter()
                .filter(|node| {
                    crate::metadata::jsonld_keyword(node, slots.kind).and_then(Value::as_str)
                        == Some("Role")
                })
                .cloned(),
        );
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
