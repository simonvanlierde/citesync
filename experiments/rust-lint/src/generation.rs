//! Citation-file generation for an explicit, structured software CodeMeta record.

use crate::{
    CATALOG, MAX_BYTES, citation_export, crosswalk, finding,
    generation_templates::{TemplatePerson, TemplateRecord, render},
    init_cff, lint,
    named_repo::{dotted_version, plain_yaml},
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const CODEMETA: &str = "codemeta";
const SOURCE: &str = "codemeta.json";
const CFF: &str = "CITATION.cff";
const ZENODO: &str = "zenodo";

struct Record<'a> {
    name: &'a str,
    description: Option<&'a str>,
    version: Option<&'a str>,
    license: Option<&'a str>,
    repository: Option<&'a str>,
    keywords: Vec<&'a str>,
    people: Vec<TemplatePerson<'a>>,
}

/// Generate the citation files, templates, review, notes and findings without reading a repository.
/// The caller may add a ZIP archive. `None` hands the whole request to
/// the reference engine when the input shape or options fall outside this slice.
pub fn generate_preview(payload: &Value) -> Option<Value> {
    let request = payload.as_object()?;
    if request
        .get("filename")
        .map_or(Some(SOURCE), Value::as_str)?
        != SOURCE
        || request.iter().any(|(key, value)| match key.as_str() {
            "filename" | "text" => false,
            "archive" => !value.is_boolean(),
            "draft" | "edit" => value.as_bool() != Some(false),
            _ => true,
        })
    {
        return None;
    }
    let text = request.get("text")?.as_str()?;
    if text.len() > MAX_BYTES {
        return None;
    }
    let data: Value = serde_json::from_str(text).ok()?;
    let record = read_record(text, &data)?;
    let cff = init_cff::init_cff(text).ok()?;
    if !cff.skipped.is_empty() {
        return None;
    }
    let zenodo = zenodo(&record)?;
    let mut files = json!({(CFF): cff.text, (SOURCE): text, ".zenodo.json": zenodo});
    let mut notes = Vec::new();
    // DataCite requires a DOI, a date and a publisher, which this slice never accepts.
    for (format, filename) in [
        ("csl-json", "citation.csl.json"),
        ("apa", "citation.apa.txt"),
        ("bibtex", "citation.bib"),
        ("jsonld", "schema.jsonld"),
        ("ris", "citation.ris"),
        ("endnote", "citation.enw"),
    ] {
        let rendered = citation_export::render_metadata(SOURCE, text, format).ok()?;
        for note in rendered.notes {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
        files[filename] = Value::String(rendered.text);
    }
    let mut present = vec!["name", "author"];
    for (term, value) in [
        ("description", record.description),
        ("version", record.version),
        ("license", record.license),
        ("codeRepository", record.repository),
        ("keywords", record.keywords.first().copied()),
    ] {
        if value.is_some() {
            present.push(term);
        }
    }
    let (templates, template_notes) = render(&TemplateRecord {
        name: record.name,
        version: record.version,
        description: record.description,
        license: record.license,
        repository: record.repository,
        keywords: &record.keywords,
        authors: &record.people,
    })?;
    Some(json!({
        "files": files,
        "review": [],
        "notes": notes,
        "findings": absent_findings(&present)?,
        "templates": templates,
        "template_notes": template_notes,
    }))
}

fn read_record<'a>(text: &str, data: &'a Value) -> Option<Record<'a>> {
    let object = data.as_object()?;
    if object.get("@context")?.as_str()? != "https://w3id.org/codemeta/4.0"
        || object.get("@type")?.as_str()? != "SoftwareSourceCode"
        || !lint(SOURCE, text.as_bytes()).findings.is_empty()
    {
        return None;
    }
    let author_path = crosswalk::path(CODEMETA, "author").ok()?;
    let authors_key = author_path.strip_suffix("[]")?;
    let authors = object.get(authors_key)?.as_array()?;
    let leaf = |term| {
        crosswalk::path(CODEMETA, term)
            .ok()?
            .strip_prefix(author_path)?
            .strip_prefix('.')
    };
    let kind_key = leaf("author.resourceType")?;
    let given_key = leaf("author.givenName")?;
    let family_key = leaf("author.familyName")?;
    let orcid_key = leaf("author.@id")?;
    let mut entries = object.len();
    let mut people = Vec::new();
    for author in authors {
        let person = author.as_object()?;
        entries += person.len();
        let orcid = if let Some(value) = person.get(orcid_key) {
            let bare = value.as_str()?.strip_prefix("https://orcid.org/")?;
            if crate::orcid(value).as_deref() != Some(bare) {
                return None;
            }
            Some(bare)
        } else {
            None
        };
        if person.len() != 3 + usize::from(orcid.is_some())
            || person.get(kind_key)?.as_str()? != "Person"
        {
            return None;
        }
        let given = canonical_text(person.get(given_key)?)?;
        let family = canonical_text(person.get(family_key)?)?;
        people.push(TemplatePerson {
            given,
            family,
            orcid,
        });
    }
    if people.is_empty() || object_entries(text) != entries {
        return None;
    }

    let slot = |term| crosswalk::path(CODEMETA, term).ok()?.split(" | ").next();
    let name = canonical_text(object.get(slot("name")?)?)?;
    let mut record = Record {
        name,
        description: None,
        version: None,
        license: None,
        repository: None,
        keywords: Vec::new(),
        people,
    };
    let mut seen_keywords = HashSet::new();
    for (key, value) in object {
        let key = key.as_str();
        match key {
            "@context" | "@type" => {}
            key if key == authors_key || key == slot("name")? => {}
            key if key == slot("description")? => record.description = Some(canonical_text(value)?),
            key if key == slot("version")? => {
                let version = value.as_str()?;
                if !dotted_version(version) || version.len() > 32 {
                    return None;
                }
                // Python can encode components larger than the Rust version parser can hold.
                crate::versions::encode_semver(version).ok()?;
                record.version = Some(version);
            }
            key if key == slot("license")? => record.license = Some(mit(value.as_str()?)?),
            key if key == slot("codeRepository")? => {
                record.repository = Some(https_repository(value.as_str()?)?);
            }
            key if key == slot("keywords")? => {
                for item in value.as_array()? {
                    let keyword = canonical_text(item)?;
                    if !keyword.is_ascii() || !seen_keywords.insert(keyword.to_ascii_lowercase()) {
                        return None;
                    }
                    record.keywords.push(keyword);
                }
                if record.keywords.is_empty() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(record)
}

fn mit(value: &str) -> Option<&str> {
    match value
        .strip_prefix("https://spdx.org/licenses/")
        .unwrap_or(value)
    {
        id @ "MIT" => Some(id),
        _ => None,
    }
}

fn https_repository(value: &str) -> Option<&str> {
    let (host, path) = value.strip_prefix("https://")?.split_once('/')?;
    if value.len() > 4096
        || !host.contains('.')
        || !host.split('.').all(|label| {
            label.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && label.ends_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        || path.ends_with(".git")
        || !path.split('/').all(|part| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
        })
    {
        return None;
    }
    Some(value)
}

fn canonical_text(value: &Value) -> Option<&str> {
    let text = value.as_str()?;
    (plain_yaml(text) && text.split_whitespace().collect::<Vec<_>>().join(" ") == text)
        .then_some(text)
}

fn object_entries(text: &str) -> usize {
    // Syntax and shape have already been checked. The colon count then detects any key
    // lost when serde collected the root or author objects into maps.
    let mut count = 0;
    let mut quoted = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && byte == b':' {
            count += 1;
        }
    }
    count
}

fn zenodo(record: &Record<'_>) -> Option<String> {
    let field = |term| crosswalk::path(ZENODO, term).ok();
    let author_path = field("author")?;
    let people_key = author_path.strip_suffix("[]")?;
    let full_name_key = field("author.familyName")?
        .strip_prefix(author_path)?
        .strip_prefix('.')?;
    let authors = record
        .people
        .iter()
        .map(|author| {
            let mut item = json!({(full_name_key): format!("{}, {}", author.family, author.given)});
            if let Some(orcid) = author.orcid {
                let key = field("author.@id")?
                    .strip_prefix(author_path)?
                    .strip_prefix('.')?;
                item[key] = orcid.into();
            }
            Some(item)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut data = Map::new();
    data.insert("upload_type".into(), json!("software"));
    data.insert(field("name")?.into(), json!(record.name));
    if let Some(description) = record.description {
        data.insert(field("description")?.into(), json!(description));
    }
    data.insert(people_key.into(), json!(authors));
    if let Some(version) = record.version {
        data.insert(field("version")?.into(), json!(version));
    }
    if let Some(license) = record.license {
        data.insert(
            field("license")?.into(),
            json!(license.to_ascii_lowercase()),
        );
    }
    if !record.keywords.is_empty() {
        let key = field("keywords")?.trim_end_matches("[]");
        data.insert(key.into(), json!(record.keywords));
    }
    if let Some(repository) = record.repository {
        let (key, selector) = field("codeRepository")?.split_once('[')?;
        let (relation, identifier) = selector.split_once("].")?;
        let (relation_key, relation_value) = relation.split_once('=')?;
        data.insert(
            key.into(),
            json!([{
                (identifier): repository,
                (relation_key): relation_value,
                "scheme": "url",
            }]),
        );
    }
    let mut text = serde_json::to_string_pretty(&data).ok()?;
    text.push('\n');
    Some(text)
}

fn absent_findings(present: &[&str]) -> Option<Vec<Value>> {
    let mut terms: Vec<_> = CATALOG
        .mismatch
        .keys()
        .filter(|term| !present.contains(&term.as_str()))
        .collect();
    terms.sort_unstable();
    terms
        .into_iter()
        .map(|term| {
            let mut item = serde_json::to_value(finding(
                "",
                Some(term.clone()),
                "not-checked",
                "no file holds a value".into(),
            ))
            .ok()?;
            item["file"] = Value::Null;
            Some(item)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"{"@context":"https://w3id.org/codemeta/4.0","@type":"SoftwareSourceCode","name":"Clock study","author":[{"@type":"Person","givenName":"Jordan","familyName":"Example"}]}"#;

    #[test]
    fn generation_preserves_input_and_reports_absent_terms() {
        let input = format!("{}\r\n", TEXT.replace(",\"", ",\r\n\""));
        let result = generate_preview(&json!({"filename": SOURCE, "text": input}))
            .expect("simple structured CodeMeta");
        let files = result["files"].as_object().expect("citation files");
        assert_eq!(files.get(SOURCE), Some(&json!(input)));
        assert_eq!(files.len(), 9);
        assert!(
            files[CFF]
                .as_str()
                .expect("CFF")
                .contains("title: Clock study\n")
        );
        assert_eq!(
            files[".zenodo.json"],
            "{\n  \"upload_type\": \"software\",\n  \"title\": \"Clock study\",\n  \"creators\": [\n    {\n      \"name\": \"Example, Jordan\"\n    }\n  ]\n}\n",
        );
        assert_eq!(result["review"], json!([]));
        assert_eq!(result["notes"], json!([]));
        assert_eq!(result["findings"][0]["term"], "codeRepository");
        assert_eq!(result["findings"][0]["file"], Value::Null);
        assert_eq!(result["findings"][8]["term"], "version");
    }

    #[test]
    fn generation_does_not_conflate_duplicate_keys_or_optional_modes() {
        for text in [
            TEXT.replace("\"name\":", "\"name\":\"Old clock\",\"name\":"),
            TEXT.replace(
                "\"givenName\":",
                "\"given\\u004eame\":\"Jules\",\"givenName\":",
            ),
        ] {
            assert!(generate_preview(&json!({"filename": SOURCE, "text": text})).is_none());
        }
        for option in ["edit", "draft", "names", "details"] {
            assert!(
                generate_preview(&json!({"filename": SOURCE, "text": TEXT, (option): true}))
                    .is_none()
            );
        }
    }
}
