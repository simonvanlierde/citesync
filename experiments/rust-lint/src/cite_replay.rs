//! Resolve citations over HTTPS or from a verified capture.

mod http;
pub(crate) mod identifiers;
mod report;

use crate::citation_export::{CitationExport, provider};
use base64::Engine as _;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use identifiers::Query;
use indexmap::IndexMap;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt::{self, Write as _};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::path::Path;
use std::time::Duration;

const HELP: &str = "Usage: citesync-rust cite IDENTIFIER [--preferred] [--replay PATH] [--format bibtex|ris|csl-json] [--json]\nResolve a DOI, arXiv ID, public GitHub URL or OpenAlex work ID. Supply --replay to read a capture offline.\n--json supports offline DataCite dataset reports in CSL-JSON for supported metadata.";
const LIMIT: usize = 4_000_000;
const CAPTURE_LIMIT: usize = 54_000_000;
const CROSSREF: &str = "https://api.crossref.org/works/";
const DATACITE: &str = "https://api.datacite.org/dois/";

/// Render one verified record from a provider or a local Python-compatible capture.
pub fn run(args: &[OsString], out: &mut impl Write) -> io::Result<u8> {
    if args == ["--help"] || args == ["-h"] {
        writeln!(out, "{HELP}")?;
        return Ok(0);
    }
    let mut args = args.iter();
    let (mut replay, mut format, mut query) = (None, None, None);
    let mut preferred = false;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--replay") if replay.is_none() => {
                let Some(path) = args.next() else {
                    return error(2, "--replay requires a path");
                };
                replay = Some(Path::new(path));
            }
            Some("--format") if format.is_none() => {
                let Some(name) = args.next().and_then(|arg| arg.to_str()) else {
                    return error(2, "--format requires a citation format");
                };
                format = Some(name);
            }
            Some(text) if text.starts_with("--format=") && format.is_none() => {
                format = text.strip_prefix("--format=");
            }
            Some(text) if text.starts_with("--replay=") && replay.is_none() => {
                replay = text.strip_prefix("--replay=").map(Path::new);
            }
            Some("--preferred") => preferred = true,
            Some("--json") => json = true,
            Some(text)
                if matches!(
                    text.split('=').next(),
                    Some("--json" | "--capture" | "--save-responses" | "--openalex")
                ) =>
            {
                return error(
                    3,
                    "use the Python citesync command for citation reports, capture or evidence options",
                );
            }
            Some(text) if !text.starts_with('-') && query.is_none() => {
                let Some(value) = Query::parse(text) else {
                    return error(
                        2,
                        "use a DOI, an arXiv ID or URL, a public GitHub repository URL, or an OpenAlex work ID",
                    );
                };
                query = Some(value);
            }
            _ => return error(2, HELP),
        }
    }

    let Some(query) = query else {
        return error(2, HELP);
    };
    if preferred && !matches!(query, Query::GitHub(_)) {
        return error(2, "--preferred requires a GitHub repository URL");
    }
    let format = format.unwrap_or("bibtex");
    if json {
        return match (replay, query, format, preferred) {
            (Some(source), Query::Doi(doi), "csl-json", false) if doi.is_ascii() => {
                report::run(source, &doi, out)
            }
            _ => error(3, report::FALLBACK),
        };
    }
    if matches!(format, "cff" | "codemeta") {
        return error(
            3,
            "use the Python citesync command for CFF or CodeMeta citation output",
        );
    }
    if !matches!(format, "bibtex" | "ris" | "csl-json") {
        return error(2, HELP);
    }
    let resolved = if let Some(source) = replay {
        Replay::load(source).and_then(|replay| {
            resolve(
                &mut |url| replay.get(url).map(|body| body.map(<[u8]>::to_vec)),
                &query,
                format,
                preferred,
            )
        })
    } else {
        let agent = http::agent(Duration::from_secs(15));
        resolve(
            &mut |url| http::fetch(&agent, url),
            &query,
            format,
            preferred,
        )
    };
    let citation = match resolved {
        Ok(citation) => citation,
        Err(message) => return error(3, &message),
    };
    out.write_all(citation.text.as_bytes())?;
    out.flush()?;
    for note in citation.notes {
        let _ = writeln!(io::stderr(), "{note}");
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
    responses: Vec<ResponseObject>,
}

#[derive(Deserialize)]
struct PortableCapture {
    #[serde(deserialize_with = "object")]
    manifest: Capture,
    files: HashMap<String, Box<RawValue>>,
}

#[derive(Deserialize)]
struct CaptureReport {
    #[serde(default, deserialize_with = "present_capture")]
    capture: Option<PortableCapture>,
}

fn present_capture<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<PortableCapture>, D::Error> {
    object(deserializer).map(Some)
}

fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(Object(PhantomData))
}

fn parse_capture<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, String> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let invalid = |_| "cannot read citation capture".to_owned();
    let capture = object(&mut deserializer).map_err(invalid)?;
    deserializer.end().map_err(invalid)?;
    Ok(capture)
}

fn capture_utf8(mut bytes: Vec<u8>) -> Result<Vec<u8>, &'static str> {
    let (input, width, little) = match bytes.as_slice() {
        [0xff, 0xfe, 0, 0, rest @ ..] => (rest, 4, true),
        [0, 0, 0xfe, 0xff, rest @ ..] => (rest, 4, false),
        [0xff, 0xfe, rest @ ..] => (rest, 2, true),
        [0xfe, 0xff, rest @ ..] => (rest, 2, false),
        [0xef, 0xbb, 0xbf, ..] => {
            bytes.drain(..3);
            return Ok(bytes);
        }
        [_, 0, 0, 0, ..] => (bytes.as_slice(), 4, true),
        [0, 0, ..] => (bytes.as_slice(), 4, false),
        [0, _, ..] => (bytes.as_slice(), 2, false),
        [_, 0, ..] => (bytes.as_slice(), 2, true),
        _ => return Ok(bytes),
    };
    let invalid = "cannot read citation capture";
    if !input.len().is_multiple_of(width) {
        return Err(invalid);
    }
    let utf8 = if width == 2 {
        let decode = if little {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        char::decode_utf16(input.as_chunks::<2>().0.iter().copied().map(decode))
            .collect::<Result<String, _>>()
            .map_err(|_| invalid)?
    } else {
        let decode = if little {
            u32::from_le_bytes
        } else {
            u32::from_be_bytes
        };
        input
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(decode)
            .map(char::from_u32)
            .collect::<Option<String>>()
            .ok_or(invalid)?
    };
    Ok(utf8.into_bytes())
}

#[derive(Deserialize)]
#[serde(transparent)]
struct ResponseObject(#[serde(deserialize_with = "object")] Response);

#[derive(Deserialize, Serialize)]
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

fn read(path: &Path, limit: usize, too_big: &str) -> Result<Vec<u8>, String> {
    let read = || -> io::Result<Option<Vec<u8>>> {
        let expected = fs::symlink_metadata(path)?;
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
        let stream = options.open(path)?;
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
        if opened.len() > limit as u64 {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        stream.take(limit as u64 + 1).read_to_end(&mut bytes)?;
        Ok((bytes.len() <= limit).then_some(bytes))
    };
    let name = || {
        path.file_name()
            .map(Path::new)
            .map(|name| crate::lint_output::printable(&crate::lint_output::shown(name), false))
            .unwrap_or_else(|| "capture".into())
    };
    read()
        .map_err(|_| {
            format!(
                "{}: expected a regular file in the citation capture",
                name()
            )
        })?
        .ok_or_else(|| format!("{}: {too_big}", name()))
}

fn read_portable(path: &Path) -> Result<PortableCapture, String> {
    let bytes = capture_utf8(read(path, CAPTURE_LIMIT, "citation capture exceeds 54 MB")?)?;
    let report: CaptureReport = parse_capture(&bytes)?;
    report.capture.map_or_else(|| parse_capture(&bytes), Ok)
}

fn decode_response(files: &HashMap<String, Box<RawValue>>, name: &str) -> Result<Vec<u8>, String> {
    let raw = files.get(name).ok_or("cannot read citation capture")?;
    let invalid = || format!("{name}: expected a base64 citation response up to 4 MB");
    let encoded: String = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
    if encoded.len() > 4 * LIMIT.div_ceil(3) {
        return Err(invalid());
    }
    let decoder = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
    );
    let body = decoder
        .decode(encoded)
        .map_err(|_| "cannot read citation capture")?;
    if body.len() > LIMIT {
        return Err(format!("{name}: citation response exceeds 4 MB"));
    }
    Ok(body)
}

fn endpoint_provider(url: &str) -> Option<&'static str> {
    let host = url.strip_prefix("https://")?.split(['/', '?']).next()?;
    if url.contains('#') {
        return None;
    }
    Some(match host {
        "api.crossref.org" => "crossref",
        "api.datacite.org" => "datacite",
        "export.arxiv.org" => "arxiv",
        "api.github.com" | "raw.githubusercontent.com" => "github",
        "api.openalex.org" => "openalex",
        _ => return None,
    })
}

struct Replay {
    mapping_sha256: String,
    responses: IndexMap<String, (Response, Vec<u8>)>,
}

impl Replay {
    fn load(source: &Path) -> Result<Self, String> {
        let read_response =
            |file: &str| read(&source.join(file), LIMIT, "citation response exceeds 4 MB");
        let (manifest, files) = if source.is_dir() {
            let manifest = parse_capture(&capture_utf8(read_response("responses.json")?)?)?;
            (manifest, None)
        } else {
            let capture = read_portable(source)?;
            (capture.manifest, Some(capture.files))
        };
        let mapping = include_bytes!("../../../src/citesync/mapping-local.json");
        if manifest.schema_version != 1 || manifest.mapping_sha256 != sha256(mapping) {
            return Err("citation capture uses a different schema or mapping".into());
        }
        if manifest.responses.len() > 10 {
            return Err("citation capture has an invalid response list".into());
        }
        let mut responses = IndexMap::new();
        for (index, ResponseObject(held)) in manifest.responses.into_iter().enumerate() {
            let position = index + 1;
            let file = format!("response-{position}.bin");
            let timestamp = held
                .retrieved_at
                .parse::<toml::value::Datetime>()
                .map_err(|_| "cannot read citation capture")?;
            if timestamp.date.is_none_or(|date| date.year == 0)
                || timestamp.time.is_none_or(|time| time.second == Some(60))
                || held.retrieved_at.ends_with('z')
            {
                return Err("cannot read citation capture".into());
            }
            if !matches!(
                timestamp.offset,
                Some(toml::value::Offset::Z | toml::value::Offset::Custom { minutes: 0 })
            ) || endpoint_provider(&held.url) != Some(&held.provider)
                || held.file != file
                || !matches!(held.status, 200 | 404)
                || responses.contains_key(&held.url)
            {
                return Err(format!(
                    "citation capture has an invalid response at position {position}"
                ));
            }
            let body = if let Some(files) = &files {
                decode_response(files, &file)?
            } else {
                read_response(&file)?
            };
            if sha256(&body) != held.sha256 {
                return Err(format!("citation capture checksum differs for {file}"));
            }
            responses.insert(held.url.clone(), (held, body));
        }
        Ok(Self {
            mapping_sha256: manifest.mapping_sha256,
            responses,
        })
    }

    fn get(&self, url: &str) -> Result<Option<&[u8]>, String> {
        let provider = endpoint_provider(url).ok_or("unsupported citation metadata endpoint")?;
        self.responses
            .get(url)
            .map(|(response, body)| (response.status == 200).then_some(body.as_slice()))
            .ok_or_else(|| format!("citation capture lacks a response for {provider}"))
    }
}

type Lookup<'a> = dyn FnMut(&str) -> Result<Option<Vec<u8>>, String> + 'a;

fn resolve(
    get: &mut Lookup<'_>,
    query: &Query,
    format: &str,
    preferred: bool,
) -> Result<CitationExport, String> {
    match query {
        Query::Doi(doi) => resolve_doi(get, doi, format),
        Query::Arxiv(id) => resolve_arxiv(get, id, format),
        Query::OpenAlex(id) => resolve_openalex(get, id, format),
        Query::GitHub(repo) => resolve_github(get, repo, format, preferred),
    }
}

fn resolve_openalex(
    get: &mut Lookup<'_>,
    id: &str,
    format: &str,
) -> Result<CitationExport, String> {
    let body = required(get, &format!("https://api.openalex.org/works/{id}"))?;
    let record = json_body(body, "OpenAlex returned invalid JSON")?;
    let record = record
        .as_object()
        .ok_or("OpenAlex response is not an object")?;
    let identity = match record.get("id") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => identifiers::openalex(value),
        _ => return Err("OpenAlex work.id is not text or null".into()),
    };
    if identity != Some(id) {
        return Err(format!("OpenAlex returned another work or no ID for {id}"));
    }
    if let Some(doi) = record
        .get("doi")
        .and_then(Value::as_str)
        .and_then(identifiers::doi)
    {
        return resolve_doi(get, &doi, format);
    }
    if let Some(arxiv) = record
        .get("primary_location")
        .and_then(|location| location.get("landing_page_url"))
        .and_then(Value::as_str)
        .and_then(identifiers::arxiv)
    {
        return resolve_arxiv(get, &arxiv, format);
    }
    Err(format!(
        "OpenAlex {id}: no DOI or arXiv identifier to resolve"
    ))
}

fn resolve_arxiv(get: &mut Lookup<'_>, id: &str, format: &str) -> Result<CitationExport, String> {
    let source = format!("https://export.arxiv.org/api/query?id_list={}", quote(id));
    let bytes = required(get, &source)?;
    let xml = std::str::from_utf8(&bytes).map_err(|_| "arXiv: invalid Atom response")?;
    if xml.contains("<!DOCTYPE") || xml.contains("<!ENTITY") {
        return Err("arXiv: unexpected XML declaration".into());
    }
    let atom = roxmltree::Document::parse(xml).map_err(|_| "arXiv: invalid Atom response")?;
    let (wanted_id, wanted_version) = identifiers::arxiv_parts(id);
    for entry in atom
        .root_element()
        .children()
        .filter(|node| node.has_tag_name(("http://www.w3.org/2005/Atom", "entry")))
    {
        let data = atom_object(entry, true);
        let Some(canonical) = provider::arxiv_id(&data)? else {
            continue;
        };
        let (found_id, version) = identifiers::arxiv_parts(&canonical);
        if !found_id.eq_ignore_ascii_case(wanted_id)
            || (!wanted_version.is_empty() && !version.eq_ignore_ascii_case(wanted_version))
        {
            continue;
        }
        let datacite = format!("{DATACITE}{}", quote(&format!("10.48550/arXiv.{found_id}")));
        let names = get(&datacite)
            .ok()
            .flatten()
            .and_then(|bytes| json_body(bytes, "invalid DataCite JSON").ok());
        let structured = names
            .as_ref()
            .and_then(|data| data.get("data")?.get("attributes"));
        return provider::render_arxiv(&data, &source, &canonical, version, structured, format);
    }
    Err(format!(
        "arXiv {id:?}: no matching record for the requested identifier and version"
    ))
}

fn atom_object(entry: roxmltree::Node<'_, '_>, authors: bool) -> Value {
    let mut object = serde_json::Map::new();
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
        match key.as_str() {
            "author" if authors => {
                object
                    .entry(key)
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .into_iter()
                    .for_each(|items| items.push(atom_object(child, false)));
            }
            "category" | "link" => {
                object
                    .entry(key)
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .into_iter()
                    .for_each(|items| items.push(attributes()));
            }
            _ if child.attributes().len() > 0 => {
                object.entry(key).or_insert_with(attributes);
            }
            _ => {
                if let Some(text) = child.text() {
                    object
                        .entry(key)
                        .or_insert_with(|| Value::String(text.trim().into()));
                }
            }
        }
    }
    Value::Object(object)
}

fn resolve_github(
    get: &mut Lookup<'_>,
    path: &str,
    format: &str,
    preferred: bool,
) -> Result<CitationExport, String> {
    let url = format!("https://github.com/{path}");
    let commits = format!("https://api.github.com/repos/{path}/commits?per_page=1");
    let history = json_body(
        required(get, &commits)?,
        &format!("{commits}: invalid JSON metadata"),
    )?;
    let revision = history
        .get(0)
        .and_then(|item| item.get("sha"))
        .and_then(Value::as_str);
    let revision = revision
        .filter(|sha| {
            sha.len() == 40
                && sha
                    .bytes()
                    .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
        })
        .ok_or_else(|| format!("{url}: GitHub did not return a commit for the default branch"))?;
    for (name, metadata_format) in [("CITATION.cff", "cff-1.2.0"), ("codemeta.json", "codemeta")] {
        let source = format!("https://raw.githubusercontent.com/{path}/{revision}/{name}");
        let Some(body) = get(&source)? else { continue };
        let data = if metadata_format == "codemeta" {
            json_body(body, &format!("{source}: invalid JSON metadata"))?
        } else {
            let text = std::str::from_utf8(&body)
                .map_err(|_| format!("{source}: citation metadata is not UTF-8"))?;
            crate::repo_rules::parse_cff_data(text, true).map_err(|err| {
                format!(
                    "{source}: {err}; use the Python citesync command for unsupported CFF input"
                )
            })?
        };
        return provider::render_repository(
            &data,
            &source,
            &url,
            metadata_format,
            format,
            preferred,
        );
    }
    Err(format!(
        "{url} at {revision}: no root CITATION.cff or codemeta.json"
    ))
}

fn required(get: &mut Lookup<'_>, url: &str) -> Result<Vec<u8>, String> {
    let provider = endpoint_provider(url).ok_or("unsupported citation metadata endpoint")?;
    get(url)?.ok_or_else(|| format!("no record at {provider}"))
}

fn json_body(body: Vec<u8>, error: &str) -> Result<Value, String> {
    let body = capture_utf8(body).map_err(|_| error)?;
    serde_json::from_slice(&body).map_err(|_| error.into())
}

fn resolve_doi(get: &mut Lookup<'_>, doi: &str, format: &str) -> Result<CitationExport, String> {
    if !doi.is_ascii() {
        return Err("use the Python citesync command for a DOI with non-ASCII characters".into());
    }
    let (provider, source, data) = doi_metadata(get, doi)?;
    provider::render_doi(provider, &source, &data, doi, format)
}

fn doi_metadata(get: &mut Lookup<'_>, doi: &str) -> Result<(&'static str, String, Value), String> {
    let quoted = quote(doi);
    let crossref = format!("{CROSSREF}{quoted}");
    let datacite = format!("{DATACITE}{quoted}");
    let (provider, source, body) = if let Some(body) = get(&crossref)? {
        ("crossref", crossref, body)
    } else if let Some(body) = get(&datacite)? {
        ("datacite", datacite, body)
    } else {
        return Err(format!("DOI {doi:?}: no record at Crossref or DataCite"));
    };
    let mut body = json_body(body, &format!("{source}: invalid JSON metadata"))?;
    let data = if provider == "crossref" {
        body.get_mut("message")
    } else {
        body.get_mut("data")
            .and_then(|data| data.get_mut("attributes"))
    }
    .filter(|item| item.is_object())
    .ok_or_else(|| format!("{source}: expected a metadata object"))?;
    Ok((provider, source, data.take()))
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
