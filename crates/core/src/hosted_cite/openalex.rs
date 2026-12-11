use crate::{arxiv_id, arxiv_parts, doi};
use serde_json::{Map, Value, json};

pub fn openalex_id(value: &str) -> Option<&str> {
    let bare = value.strip_prefix("https://openalex.org/").unwrap_or(value);
    let digits = bare.strip_prefix('W')?;
    ((1..=20).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(bare)
}

fn response(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > 4_000_000 {
        return Err("OpenAlex response exceeds 4 MB".into());
    }
    let raw = serde_json::from_slice(bytes).map_err(|_| "OpenAlex returned invalid JSON")?;
    object(&raw, "response")?;
    Ok(raw)
}

fn object<'a>(value: &'a Value, field: &str) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("OpenAlex {field} is not an object"))
}

fn array<'a>(value: Option<&'a Value>, field: &str) -> Result<&'a [Value], String> {
    value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("OpenAlex {field} is not a list"))
}

fn text<'a>(
    map: &'a Map<String, Value>,
    key: &str,
    field: &str,
) -> Result<Option<&'a str>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        _ => Err(format!("OpenAlex {field}.{key} is not text or null")),
    }
}

pub fn openalex_work(id: &str, bytes: &[u8]) -> Result<Value, String> {
    let raw = response(bytes)?;
    let fields = object(&raw, "work")?;
    if text(fields, "id", "work")?.and_then(openalex_id) != Some(id) {
        return Err(format!("OpenAlex returned another work or no ID for {id}"));
    }
    Ok(raw)
}

pub fn openalex_target(work: &Value) -> Result<Option<(&'static str, String)>, String> {
    let work = object(work, "work")?;
    if let Some(doi) = work.get("doi").and_then(Value::as_str).and_then(doi) {
        return Ok(Some(("doi", doi)));
    }
    Ok(work
        .get("primary_location")
        .and_then(|location| location.get("landing_page_url"))
        .and_then(Value::as_str)
        .and_then(arxiv_id)
        .map(|id| ("arxiv", id)))
}

fn authorship(item: &Value) -> Result<Value, String> {
    let authorship = object(item, "authorships entry")?;
    let (author_id, orcid) = match authorship.get("author") {
        None | Some(Value::Null) => (None, None),
        Some(value) => {
            let author = object(value, "authorships.author")?;
            (
                text(author, "id", "authorships.author")?,
                text(author, "orcid", "authorships.author")?,
            )
        }
    };
    let field = "authorships.contributor_roles";
    let roles = match authorship.get("contributor_roles") {
        None => Vec::new(),
        Some(roles) => array(Some(roles), field)?
            .iter()
            .map(|role| {
                let role = object(role, field)?;
                let id = text(role, "id", field)?
                    .filter(|id| !id.is_empty())
                    .ok_or("OpenAlex authorships.contributor_roles.id is missing")?;
                Ok::<_, String>(
                    json!({"id": id, "display_name": text(role, "display_name", field)?}),
                )
            })
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(json!({
        "author_id": author_id, "orcid": orcid,
        "raw_author_name": text(authorship, "raw_author_name", "authorships")?,
        "contributor_roles": roles,
    }))
}

pub fn openalex_evidence(
    id: &str,
    work: &Value,
    references: &[u8],
    selected: &Value,
) -> Result<Value, String> {
    let work = object(work, "work")?;
    let work_doi = text(work, "doi", "work")?;
    let location = match work.get("primary_location") {
        None | Some(Value::Null) => None,
        Some(value) => Some(text(
            object(value, "primary_location")?,
            "landing_page_url",
            "primary_location",
        )?),
    };
    let authorships = array(work.get("authorships"), "authorships")?
        .iter()
        .map(authorship)
        .collect::<Result<Vec<_>, _>>()?;
    let references = response(references)?;
    let references = array(references.get("references"), "references")?
        .iter()
        .map(|item| {
            let item = object(item, "references entry")?;
            Ok::<_, String>(json!({
                "raw_reference_string": text(item, "raw_reference_string", "references")?,
                "raw_doi": text(item, "raw_doi", "references")?,
                "work_id": text(item, "work_id", "references")?,
            }))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let doi_match = work_doi
        .and_then(doi)
        .zip(
            selected
                .pointer("/record/identifier")
                .and_then(Value::as_str)
                .and_then(doi),
        )
        .is_some_and(|(source, selected)| source.to_lowercase() == selected.to_lowercase());
    let arxiv_match = location
        .flatten()
        .and_then(arxiv_id)
        .zip(selected.pointer("/record/arxiv").and_then(Value::as_str))
        .is_some_and(|(source, selected)| {
            arxiv_parts(&source)
                .0
                .eq_ignore_ascii_case(arxiv_parts(selected).0)
        });
    if !doi_match && !arxiv_match {
        return Err("OpenAlex work does not match the citation's DOI or arXiv ID".into());
    }
    Ok(json!({
        "provider": "openalex", "work_id": id, "doi": work_doi,
        "primary_location": location.map(|url| json!({"landing_page_url": url})),
        "authorships": authorships, "references": references,
    }))
}
