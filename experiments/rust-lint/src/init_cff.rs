use crate::{MAX_BYTES, crosswalk, orcid, version_of};
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::HashSet;
use yaml_edit::ScalarValue;

const CODEMETA: &str = "codemeta";
const CFF: &str = "cff-1.2.0";

/// A new citation file and the source fields omitted because CFF cannot represent them here.
pub struct CffInit {
    pub text: String,
    pub skipped: IndexMap<&'static str, String>,
}

/// Generate a CFF 1.2.0 software citation from one explicitly selected CodeMeta input.
/// This does not read other files or guess how to split an author's name.
pub fn init_cff(source: &str) -> Result<CffInit, String> {
    if source.len() > MAX_BYTES {
        return Err("use a metadata file smaller than 1 MB".into());
    }
    let source: Value = serde_json::from_str(source).map_err(|error| error.to_string())?;
    check_context(&source)?;

    let name = mapped(&source, "name")?
        .and_then(clean_text)
        .ok_or("CodeMeta has no title, and CITATION.cff needs one")?;
    let mut text = String::from(
        "cff-version: 1.2.0\nmessage: If you use this software, please cite it as below.\n",
    );
    emit(&mut text, target("resourceType")?, "software");
    emit(&mut text, target("name")?, &name);
    if let Some(description) = mapped(&source, "description")?.and_then(clean_text) {
        emit(&mut text, target("description")?, &description);
    }
    if let Some(version) = mapped(&source, "version")?.and_then(version_text) {
        emit(&mut text, target("version")?, &version);
    }

    let mut skipped = IndexMap::new();
    if let Some(value) = mapped(&source, "datePublished")?.and_then(version_text) {
        if let Some(day) = iso_day(&value) {
            text.push_str(&format!("{}: {day}\n", target("datePublished")?));
        } else {
            skipped.insert("datePublished", format!("{value} is not a YYYY-MM-DD date"));
        }
    }

    write_authors(&mut text, &source, &mut skipped)?;

    let ids = identifiers(mapped(&source, "identifier")?);
    if let Some(doi) = ids.iter().find_map(|value| bare_doi(value)) {
        emit(&mut text, target("identifier")?, &doi);
    }
    if let Some(repository) = mapped(&source, "codeRepository")?
        .and_then(Value::as_str)
        .and_then(repository)
    {
        emit(&mut text, target("codeRepository")?, &repository);
    }
    if let Some(license) = mapped(&source, "license")? {
        write_license(&mut text, license, &mut skipped)?;
    }
    if let Some(keywords) = mapped(&source, "keywords")? {
        write_keywords(&mut text, keywords)?;
    }
    if let Some(swhid) = ids.iter().find_map(|value| swhid_core(value)) {
        let path = crosswalk::path(CFF, "swhid")?;
        let (outer, path) = path
            .split_once('[')
            .ok_or("unsupported CFF identifier path")?;
        let (selector, leaf) = path
            .split_once("].")
            .ok_or("unsupported CFF identifier path")?;
        let (key, kind) = selector
            .split_once('=')
            .ok_or("unsupported CFF identifier selector")?;
        text.push_str(&format!(
            "{outer}:\n  - {key}: {}\n    {leaf}: {}\n",
            yaml(kind),
            yaml(&swhid)
        ));
    }
    Ok(CffInit { text, skipped })
}

fn check_context(source: &Value) -> Result<(), String> {
    let context = source
        .get("@context")
        .ok_or("CodeMeta source has no context")?;
    let items = context
        .as_array()
        .map_or_else(|| std::slice::from_ref(context), Vec::as_slice);
    let active = items
        .iter()
        .rposition(Value::is_null)
        .map_or(items, |index| &items[index + 1..]);
    if !matches!(
        active.iter().find_map(version_of),
        Some("2.0" | "3.0" | "3.1" | "4.0")
    ) {
        return Err("init needs a supported CodeMeta 2.0, 3.0, 3.1 or 4.0 context".into());
    }
    if let Some(kind) = mapped(source, "resourceType")? {
        let types = kind
            .as_array()
            .map_or_else(|| std::slice::from_ref(kind), Vec::as_slice);
        if types.iter().any(|kind| {
            matches!(
                kind.as_str(),
                Some(
                    "Dataset"
                        | "schema:Dataset"
                        | "http://schema.org/Dataset"
                        | "https://schema.org/Dataset"
                )
            )
        }) {
            return Err("init only generates software citations".into());
        }
    }
    Ok(())
}

fn mapped<'a>(source: &'a Value, term: &str) -> Result<Option<&'a Value>, String> {
    let path = crosswalk::path(CODEMETA, term)?;
    Ok(crosswalk::scalar_slot(source, path)?.and_then(|slot| crosswalk::scalar_at(source, slot)))
}

fn target(term: &str) -> Result<&'static str, String> {
    crosswalk::path(CFF, term)?
        .split(" | ")
        .next()
        .filter(|key| !key.contains(['.', '[', ']', '+']))
        .ok_or_else(|| format!("{term}: expected a single CFF key"))
}

fn author_path(format: &str) -> Result<&'static str, String> {
    crosswalk::path(format, "author")?
        .strip_suffix("[]")
        .filter(|key| !key.contains(['.', '[', ']', '+', '|']))
        .ok_or_else(|| format!("{format}: expected a mapped author list"))
}

fn author_field(format: &str, list: &str, term: &str) -> Result<&'static str, String> {
    let field = crosswalk::path(format, term)?
        .strip_prefix(list)
        .and_then(|path| path.strip_prefix("[]."))
        .filter(|key| !key.contains(['.', '[', ']', '+', '|']));
    field.ok_or_else(|| format!("{format}: {term} is not a mapped author field"))
}

fn write_authors(
    text: &mut String,
    source: &Value,
    skipped: &mut IndexMap<&'static str, String>,
) -> Result<(), String> {
    let source_list = author_path(CODEMETA)?;
    let target_list = author_path(CFF)?;
    let entries = source
        .get(source_list)
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty())
        .ok_or("CodeMeta has no authors, and CITATION.cff needs at least one")?;
    let fields = ["author.givenName", "author.familyName", "author.@id"];
    let [get_given, get_family, get_orcid] =
        fields.map(|term| author_field(CODEMETA, source_list, term));
    let [out_given, out_family, out_orcid] =
        fields.map(|term| author_field(CFF, target_list, term));
    let (get_given, get_family, get_orcid) = (get_given?, get_family?, get_orcid?);
    let (out_given, out_family, out_orcid) = (out_given?, out_family?, out_orcid?);
    let kind = author_field(CODEMETA, source_list, "author.resourceType")?;
    let mut authors = String::new();
    for (index, person) in entries.iter().enumerate() {
        let author_type = person
            .get(kind)
            .or_else(|| person.get("type"))
            .and_then(Value::as_str);
        if author_type == Some("Role") {
            skipped.insert(
                "roles",
                "the format has no field for CodeMeta contribution roles; codemeta.json keeps them"
                    .into(),
            );
            continue;
        }
        if !matches!(author_type, None | Some("Person")) {
            return Err(format!(
                "author {}: init only supports person entries",
                index + 1
            ));
        }
        let family = person
            .get(get_family)
            .and_then(clean_text)
            .ok_or_else(|| format!("author {}: supply an explicit family name", index + 1))?;
        let given = person.get(get_given).and_then(clean_text);
        if let Some(given) = given {
            authors.push_str(&format!(
                "  - {out_given}: {}\n    {out_family}: {}\n",
                yaml(&given),
                yaml(&family)
            ));
        } else {
            authors.push_str(&format!("  - {out_family}: {}\n", yaml(&family)));
        }
        if let Some(id) = person
            .get(get_orcid)
            .and_then(orcid)
            .or_else(|| person.get("id").and_then(orcid))
        {
            authors.push_str(&format!("    {out_orcid}: https://orcid.org/{id}\n"));
        }
    }
    if authors.is_empty() {
        return Err("CodeMeta has no person authors, and CITATION.cff needs at least one".into());
    }
    text.push_str(&format!("{target_list}:\n{authors}"));
    Ok(())
}

fn yaml(text: &str) -> String {
    ScalarValue::string(text).to_yaml_string()
}

fn emit(out: &mut String, key: &str, value: &str) {
    out.push_str(&format!("{key}: {}\n", yaml(value)));
}

fn clean_text(value: &Value) -> Option<String> {
    let text = value
        .as_str()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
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
    let day = text.get(..10)?;
    if !(text.len() == 10 || text.as_bytes().get(10) == Some(&b'T')) {
        return None;
    }
    let bytes = day.as_bytes();
    if bytes.iter().enumerate().any(|(i, b)| {
        if i == 4 || i == 7 {
            *b != b'-'
        } else {
            !b.is_ascii_digit()
        }
    }) {
        return None;
    }
    let year: u32 = day[..4].parse().ok()?;
    let month: u32 = day[5..7].parse().ok()?;
    let number: u32 = day[8..].parse().ok()?;
    let last = match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    (year > 0 && (1..=last).contains(&number)).then_some(day)
}

fn identifiers(value: Option<&Value>) -> Vec<&str> {
    let Some(value) = value else { return vec![] };
    let items = value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    let mut identifiers = Vec::new();
    for item in items {
        if let Some(string) = item.as_str() {
            identifiers.push(string.trim());
        } else if let Some(object) = item.as_object() {
            identifiers.extend(
                ["value", "url"]
                    .iter()
                    .filter_map(|key| object.get(*key)?.as_str())
                    .map(str::trim),
            );
        }
    }
    identifiers
}

fn bare_doi(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let mut doi = value.to_owned();
    for prefix in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
    ] {
        if lower.starts_with(prefix) {
            let tail = value[prefix.len()..].split(['?', '#']).next()?;
            doi = unquote(tail);
            break;
        }
    }
    if lower.starts_with("doi:") {
        doi = value["doi:".len()..].trim_start().to_owned();
    }
    let (owner, suffix) = doi.split_once('/')?;
    let owner = owner.strip_prefix("10.")?;
    (!owner.is_empty()
        && owner.bytes().all(|b| b.is_ascii_digit())
        && !suffix.is_empty()
        && !suffix
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control()))
    .then_some(doi)
}

fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |n: usize| char::from(*bytes.get(n)?).to_digit(16).map(|d| d as u8);
        if bytes[i] == b'%'
            && let (Some(a), Some(b)) = (hex(i + 1), hex(i + 2))
        {
            out.push((a << 4) + b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn swhid_core(value: &str) -> Option<String> {
    let mut parts = value.split(';');
    let core = parts.next()?;
    if parts.any(|part| part.is_empty() || part.chars().any(char::is_whitespace)) {
        return None;
    }
    let (kind, hash) = core.strip_prefix("swh:1:")?.split_once(':')?;
    (matches!(kind, "cnt" | "dir" | "rev" | "rel" | "snp")
        && hash.len() == 40
        && hash.bytes().all(|ch| ch.is_ascii_hexdigit()))
    .then(|| core.to_ascii_lowercase())
}

fn repository(value: &str) -> Option<String> {
    let value = value.trim();
    let mut url = value.strip_prefix("git+").unwrap_or(value);
    while url.ends_with('/') || url.ends_with(".git") {
        url = url
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .trim_end();
    }
    (matches!(url.split_once("://"), Some(("http" | "https", host)) if !host.is_empty())
        && !url.chars().any(|ch| ch.is_whitespace() || ch.is_control()))
    .then(|| url.to_owned())
}

fn write_license(
    out: &mut String,
    value: &Value,
    skipped: &mut IndexMap<&'static str, String>,
) -> Result<(), String> {
    let items = value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    let mut licenses = items
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty() && !text.starts_with('#'));
    let Some(license) = licenses.next() else {
        return Ok(());
    };
    let operator = |op: &str| {
        license
            .split_whitespace()
            .any(|word| word.eq_ignore_ascii_case(op))
    };
    if operator("and") || operator("with") {
        skipped.insert(
            "license",
            "a licence list can only say OR, not AND or WITH".into(),
        );
        return Ok(());
    }
    if operator("or") || licenses.next().is_some() {
        skipped.insert(
            "license",
            "a list: with no .zenodo.json, Zenodo reads one licence and refuses the release".into(),
        );
        return Ok(());
    }
    let lower = license.to_ascii_lowercase();
    for prefix in ["https://spdx.org/licenses/", "http://spdx.org/licenses/"] {
        if lower.starts_with(prefix) {
            let id = license[prefix.len()..].trim_end_matches('/');
            let lower = id.to_ascii_lowercase();
            let id = if lower.ends_with(".html") || lower.ends_with(".json") {
                &id[..id.len() - 5]
            } else {
                id
            };
            if !id.is_empty() && !id.contains('/') && !id.chars().any(char::is_whitespace) {
                emit(out, target("license")?, id);
                return Ok(());
            }
        }
    }
    if ["http://", "https://", "ftp://", "sftp://"]
        .iter()
        .any(|p| lower.starts_with(p))
        && !license.chars().any(char::is_whitespace)
    {
        let (_, url_key) = crosswalk::path(CFF, "license")?
            .split_once(" | ")
            .ok_or("no CFF licence URL key")?;
        emit(out, url_key, license);
    } else if !license.eq_ignore_ascii_case("proprietary")
        && license
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'+'))
    {
        emit(out, target("license")?, license);
    } else {
        skipped.insert("license", "cff-1.2.0 needs a specific licence".into());
    }
    Ok(())
}

fn write_keywords(out: &mut String, value: &Value) -> Result<(), String> {
    let words: Vec<_> = if let Some(words) = value.as_array() {
        words.iter().filter_map(Value::as_str).collect()
    } else {
        value
            .as_str()
            .into_iter()
            .flat_map(|text| text.split([',', '，', '、']))
            .collect()
    };
    let mut seen = HashSet::new();
    let mut list = String::new();
    for word in words {
        let word = word.split_whitespace().collect::<Vec<_>>().join(" ");
        if !word.is_empty() && seen.insert(word.to_lowercase()) {
            list.push_str(&format!("  - {}\n", yaml(&word)));
        }
    }
    if !list.is_empty() {
        out.push_str(&format!("{}:\n{list}", target("keywords")?));
    }
    Ok(())
}
