//! Offline DOI citation replay.

use crate::citation_export::{citation_key, date_parts, family_comma_given};
use crate::crosswalk::{path, resolve};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

const HELP: &str = "Usage: citesync-rust cite DOI --replay DIR --format csl-json\nReplay saved Crossref or DataCite DOI responses without the network.";
const LIMIT: usize = 4_000_000;
const CROSSREF: &str = "https://api.crossref.org/works/";
const DATACITE: &str = "https://api.datacite.org/dois/";

/// Render one verified record from a local Python-compatible capture.
pub fn run(args: &[OsString], out: &mut impl Write) -> io::Result<u8> {
    if args == ["--help"] {
        writeln!(out, "{HELP}")?;
        return Ok(0);
    }
    let mut args = args.iter();
    let (mut replay, mut format, mut doi) = (None, None, None);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--replay") if replay.is_none() => replay = args.next().map(Path::new),
            Some("--format") if format.is_none() => format = args.next().and_then(|s| s.to_str()),
            Some(text) if !text.starts_with('-') && doi.is_none() => {
                let Some(value) = normalise_doi(text) else {
                    return error(2, "cite replay only supports a DOI");
                };
                doi = Some(value);
            }
            _ => return error(2, HELP),
        }
    }

    let (Some(directory), Some(doi), Some("csl-json")) = (replay, doi, format) else {
        return error(2, HELP);
    };
    let (citation, invalid_date) = match replay_doi(directory, &doi) {
        Ok(citation) => citation,
        Err(message) => return error(3, &message),
    };
    serde_json::to_writer_pretty(&mut *out, &[citation])?;
    writeln!(out)?;
    out.flush()?;
    if invalid_date {
        let _ = writeln!(
            io::stderr(),
            "BibTeX, CSL-JSON, APA, DataCite, RIS and EndNote: release date omitted because it is not a YYYY, YYYY-MM or YYYY-MM-DD date."
        );
    }
    Ok(0)
}

fn error(code: u8, message: &str) -> io::Result<u8> {
    let _ = writeln!(io::stderr(), "citesync-rust: {message}");
    Ok(code)
}

#[derive(Deserialize)]
struct Capture {
    schema_version: u32,
    mapping_sha256: String,
    responses: Vec<Response>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    provider: String,
    url: String,
    status: u16,
    retrieved_at: String,
    sha256: String,
    file: String,
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read(directory: &Path, name: &str) -> Result<Vec<u8>, String> {
    let path = directory.join(name);
    let read = || -> io::Result<Vec<u8>> {
        let expected = fs::symlink_metadata(&path)?;
        if !expected.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        }
        let stream = options.open(&path)?;
        let opened = stream.metadata()?;
        if !opened.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (opened.dev(), opened.ino()) != (expected.dev(), expected.ino()) {
                return Err(io::Error::other(
                    "the capture file changed while opening it",
                ));
            }
        }
        let mut bytes = Vec::new();
        stream.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes =
        read().map_err(|_| format!("{name}: expected a regular file in the citation capture"))?;
    if bytes.len() > LIMIT {
        return Err(format!("{name}: citation response exceeds 4 MB"));
    }
    Ok(bytes)
}

fn replay_doi(directory: &Path, doi: &str) -> Result<(Value, bool), String> {
    let manifest: Capture = serde_json::from_slice(&read(directory, "responses.json")?)
        .map_err(|_| "cannot read citation capture")?;
    let mapping = include_bytes!("../../../src/citesync/mapping-local.json");
    if manifest.schema_version != 1 || manifest.mapping_sha256 != sha256(mapping) {
        return Err("citation capture uses a different schema or mapping".into());
    }
    let quoted = quote(doi);
    let response = |held: &Response, provider, url, file| {
        let timestamp = held
            .retrieved_at
            .parse::<toml::value::Datetime>()
            .map_err(|_| "cannot read citation capture")?;
        if timestamp.date.is_none_or(|date| date.year == 0)
            || timestamp.time.is_none_or(|time| time.second == Some(60))
            || held.retrieved_at.ends_with('z')
        {
            return Err("cannot read citation capture".to_owned());
        }
        if !matches!(
            timestamp.offset,
            Some(toml::value::Offset::Z | toml::value::Offset::Custom { minutes: 0 })
        ) {
            let position = if provider == "crossref" { 1 } else { 2 };
            return Err(format!(
                "citation capture has an invalid response at position {position}"
            ));
        }
        if held.provider != provider || held.file != file || !matches!(held.status, 200 | 404) {
            return Err(format!(
                "citation capture has an invalid {provider} response"
            ));
        }
        if held.url != url {
            return Err(format!("citation capture lacks a response for {provider}"));
        }
        let body = read(directory, file)?;
        if sha256(&body) != held.sha256 {
            return Err(format!("citation capture checksum differs for {file}"));
        }
        Ok(body)
    };
    let (provider, body) = match manifest.responses.as_slice() {
        [first] if first.status == 200 => (
            "crossref",
            response(
                first,
                "crossref",
                format!("{CROSSREF}{quoted}"),
                "response-1.bin",
            )?,
        ),
        [first, second] if first.status == 404 => {
            response(
                first,
                "crossref",
                format!("{CROSSREF}{quoted}"),
                "response-1.bin",
            )?;
            let body = response(
                second,
                "datacite",
                format!("{DATACITE}{quoted}"),
                "response-2.bin",
            )?;
            if second.status == 404 {
                return Err("no record at Crossref or DataCite".into());
            }
            ("datacite", body)
        }
        _ => {
            return Err(
                "expected a Crossref response, followed by DataCite only on HTTP 404".into(),
            );
        }
    };
    let body: Value =
        serde_json::from_slice(&body).map_err(|_| format!("{provider}: invalid JSON metadata"))?;
    let data = if provider == "crossref" {
        body.get("message")
    } else {
        body.get("data").and_then(|data| data.get("attributes"))
    }
    .filter(|item| item.is_object())
    .ok_or_else(|| format!("{provider}: expected a metadata object"))?;
    render(provider, data, doi)
}

fn normalise_doi(text: &str) -> Option<String> {
    let text = text.trim();
    let bare = match text.strip_prefix("https://doi.org/") {
        Some(url_tail) => percent_decode(url_tail.split(['?', '#']).next()?)?,
        None => text.to_owned(),
    };
    let (prefix, suffix) = bare.split_once('/')?;
    let registrant = prefix.strip_prefix("10.")?;
    ((4..=9).contains(&registrant.len())
        && registrant.bytes().all(|ch| ch.is_ascii_digit())
        && (1..=300).contains(&suffix.len())
        && suffix.bytes().all(|ch| ch.is_ascii_graphic()))
    .then_some(bare)
}

fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut decoded = Vec::new();
    while let Some(ch) = bytes.next() {
        decoded.push(if ch == b'%' {
            let digit = |byte: u8| char::from(byte).to_digit(16).map(|d| d as u8);
            digit(bytes.next()?)? * 16 + digit(bytes.next()?)?
        } else {
            ch
        });
    }
    String::from_utf8(decoded).ok()
}

fn quote(value: &str) -> String {
    let mut escaped = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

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

fn cleaned(value: &str) -> String {
    value
        .split(|c: char| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(cleaned)
        .filter(|s| !s.is_empty())
}

fn authors(provider: &str, data: &Value) -> Result<Vec<Value>, String> {
    let parent = path(provider, "author")?;
    let relative = |term| {
        path(provider, term)?
            .strip_prefix(parent)
            .and_then(|tail| tail.strip_prefix('.'))
            .ok_or_else(|| format!("unpaired {provider} mapping for {term}"))
    };
    let (family_slot, given_slot, name_slot) = (
        relative("author.familyName")?,
        relative("author.givenName")?,
        relative("author.name")?,
    );
    let kind = (provider == "datacite")
        .then(|| relative("author.resourceType"))
        .transpose()?;
    let mut authors = Vec::new();
    for person in resolve(data, parent)? {
        let mut family = text(first(person, family_slot)?);
        let mut given = text(first(person, given_slot)?);
        let name = text(first(person, name_slot)?);
        let kind = kind
            .map(|slot| first(person, slot))
            .transpose()?
            .flatten()
            .and_then(Value::as_str);
        if kind == Some("Personal")
            && given.is_none()
            && family.is_none()
            && let Some(name) = name.as_deref()
            && name.contains(',')
        {
            let (last, first) = family_comma_given(name);
            if !first.is_empty() {
                given = Some(first);
                family = (!last.is_empty()).then_some(last);
            }
        }
        if kind == Some("Organizational") {
            let literal = [given, family]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            if !literal.is_empty() || name.is_some() {
                authors.push(json!({"literal": if literal.is_empty() { name.unwrap_or_default() } else { literal }}));
            }
        } else if let Some(family) = family {
            let mut field = Map::from_iter([("family".to_owned(), json!(family))]);
            if let Some(given) = given {
                field.insert("given".into(), json!(given));
            }
            authors.push(Value::Object(field));
        } else if let Some(name) = given.or(name) {
            authors.push(json!({ "literal": name }));
        }
    }
    Ok(authors)
}

fn scalar_text(value: Option<&Value>) -> Option<String> {
    text(value).or_else(|| value.and_then(Value::as_number).map(ToString::to_string))
}

fn citation_type(raw: Option<&Value>) -> Option<&'static str> {
    fn kind(raw: &Value) -> Option<&'static str> {
        match raw.as_str()?.rsplit('/').next()? {
            "Software" | "SoftwareSourceCode" | "software" => Some("software"),
            "Dataset" | "dataset" => Some("dataset"),
            "JournalArticle" | "ScholarlyArticle" | "journal-article" | "article" => {
                Some("article-journal")
            }
            "ConferencePaper" | "proceedings-article" | "conference-paper" => {
                Some("paper-conference")
            }
            "Preprint" | "posted-content" | "preprint" => Some("manuscript"),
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

fn render(provider: &str, data: &Value, requested: &str) -> Result<(Value, bool), String> {
    let field = |term| mapped(provider, data, term);
    let doi = field("identifier")?
        .and_then(Value::as_str)
        .and_then(normalise_doi)
        .filter(|doi| doi.eq_ignore_ascii_case(requested))
        .ok_or_else(|| format!("{provider}: returned DOI does not match the request"))?;
    let title = text(field("name")?)
        .ok_or_else(|| format!("{provider}: citation metadata has no title"))?;
    let kind = citation_type(field("resourceType")?).ok_or_else(|| {
        format!("{provider}: citation metadata does not identify a supported resource type")
    })?;
    let mut citation = json!({
        "id": citation_key(&title),
        "type": kind,
        "title": title,
        "author": authors(provider, data)?,
        "DOI": doi,
    });
    for (term, key) in [
        ("url", "URL"),
        ("version", "version"),
        ("containerTitle", "container-title"),
        ("volume", "volume"),
        ("issue", "issue"),
        ("pagination", "page"),
    ] {
        let raw = field(term)?;
        let value = if matches!(term, "version" | "volume" | "issue") {
            scalar_text(raw)
        } else {
            text(raw)
        };
        if let Some(value) = value {
            citation[key] = json!(value);
        }
    }
    if kind != "software"
        && let Some(publisher) = scalar_text(field("publisher")?)
    {
        citation["publisher"] = json!(publisher);
    }
    if kind == "manuscript" {
        citation["genre"] = json!("Preprint");
    }
    let date = field("datePublished")?.and_then(publication_date);
    let parts = date.as_deref().and_then(date_parts);
    let invalid_date = date.is_some() && parts.is_none();
    if let Some(date) = parts {
        citation["issued"] = json!({ "date-parts": [date] });
    }
    Ok((citation, invalid_date))
}
