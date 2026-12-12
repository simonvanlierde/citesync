//! Render citations from one normalized authority.

use crate::{
    crosswalk::path,
    metadata::Metadata,
    normalization::{family_before, is_group_name, split_name},
};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::{Value, json};
use std::fmt::Write as _;
use unicode_normalization::UnicodeNormalization;

mod datacite;
mod profile;

#[derive(Debug, Serialize)]
pub struct CitationExport {
    pub text: String,
    pub notes: Vec<String>,
}

struct Person {
    name: String,
    given: String,
    family: String,
    organization: bool,
    orcid: Option<String>,
}

struct Record {
    title: String,
    version: String,
    authors: Vec<Person>,
    contributors: Vec<Person>,
    doi: String,
    swhid: String,
    repo: String,
    license: String,
    description: String,
    keywords: Vec<String>,
    date: Option<Vec<u32>>,
    date_source: String,
    publisher: String,
    publisher_unusable: bool,
}

impl Record {
    /// `split` reads a person kept as one string as given and family names, as `init` does for CFF:
    /// citation styles print the family name first. Hosted cite splits names itself and passes false.
    fn from_metadata(source: &Metadata, split: bool) -> Self {
        let scalar = |term| source.scalars.get(term).cloned().unwrap_or_default();
        let people = |role| {
            source
                .people
                .get(role)
                .into_iter()
                .flatten()
                .map(|author| {
                    let organization = author.kind.as_deref() == Some("Organization");
                    let (given, family) = match (&author.given, &author.family, &author.name) {
                        (None, None, Some(name))
                            if split && !organization && !is_group_name(name) =>
                        {
                            split_name(name)
                        }
                        // Family first ("Hua Luogeng" with given name "Luogeng"): the record keeps
                        // no family name, but a citation needs one, as `init` guesses for CFF.
                        (Some(given), None, Some(name))
                            if split && !organization && !is_group_name(name) =>
                        {
                            (
                                given.clone(),
                                family_before(name, given).unwrap_or_default(),
                            )
                        }
                        (given, family, _) => (
                            given.clone().unwrap_or_default(),
                            family.clone().unwrap_or_default(),
                        ),
                    };
                    let name = author.name.clone().unwrap_or_else(|| {
                        [given.as_str(), family.as_str()]
                            .into_iter()
                            .filter(|part| !part.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ")
                    });
                    Person {
                        name,
                        given,
                        family,
                        organization,
                        orcid: author.orcid.clone().filter(|id| !id.contains("://")),
                    }
                })
                .collect()
        };
        let date_source = scalar("datePublished");
        Self {
            title: scalar("name"),
            version: scalar("version"),
            authors: people("author"),
            contributors: people("contributor"),
            doi: scalar("identifier"),
            swhid: scalar("swhid"),
            repo: scalar("codeRepository"),
            license: scalar("license"),
            description: scalar("description"),
            keywords: source.keywords.clone().unwrap_or_default(),
            date: date_parts(&date_source),
            date_source,
            publisher: source
                .bibliography
                .get("publisher")
                .cloned()
                .unwrap_or_default(),
            publisher_unusable: false,
        }
    }

    fn year(&self) -> String {
        self.date
            .as_deref()
            .and_then(|date| date.first())
            .map(u32::to_string)
            .unwrap_or_default()
    }
}

pub(super) fn render(source: &Metadata, format: &str) -> Result<CitationExport, String> {
    render_citation(source, format, true)
}

pub(super) fn render_hosted(source: &Metadata, format: &str) -> Result<CitationExport, String> {
    render_citation(source, format, false)
}

/// `local` exports need authors and split one-string names; hosted cite does neither.
fn render_citation(source: &Metadata, format: &str, local: bool) -> Result<CitationExport, String> {
    let mut notes = Vec::new();
    let (source, kind) = match source.preferred.as_deref() {
        Some(preferred) if matches!(format, "bibtex" | "ris" | "csl-json") => {
            if let Some(kind) = citation_kind(preferred) {
                (preferred, kind)
            } else {
                // 0.10.0 cited the main record for these too.
                let kind = preferred.bibliography.get("resourceType");
                notes.push(format!(
                    "The citation uses the main record: citesync has no citation for preferred citation type {:?}.",
                    kind.map_or("", String::as_str)
                ));
                (
                    source,
                    citation_kind(source).unwrap_or(CitationKind::Software),
                )
            }
        }
        _ => (
            source,
            citation_kind(source).unwrap_or(CitationKind::Software),
        ),
    };
    let get = |term| source.bibliography.get(term).cloned().unwrap_or_default();
    let record = Record::from_metadata(source, local);
    if record.title.is_empty() || (local && record.authors.is_empty()) {
        return Err("citation export requires a source name and authors".into());
    }
    let arxiv = if source.format == "arxiv" {
        arxiv_id(&get("arxivId")).ok_or("arXiv citation needs a valid mapped ID")?
    } else {
        String::new()
    };
    let bibliography = Bibliography {
        url: if arxiv.is_empty() {
            get("url")
        } else {
            format!("https://arxiv.org/abs/{arxiv}")
        },
        container: get("containerTitle"),
        volume: get("volume"),
        issue: get("issue"),
        pages: get("pagination"),
        arxiv,
        category: get("primaryCategory"),
    };
    let dataset = kind == CitationKind::Dataset;
    let text = match format {
        "bibtex" => bibtex_work(&record, kind, &bibliography),
        "ris" => ris_work(&record, kind, &bibliography),
        "csl-json" => csl_work(&record, kind, &bibliography),
        "apa" => apa(&record, dataset),
        "endnote" => endnote(&record, dataset),
        "datacite" => datacite::render(&record, dataset),
        "jsonld" => jsonld(&record, dataset),
        _ => Err(format!("unsupported citation format {format:?}")),
    }?;
    if record.date.is_none() && !record.date_source.is_empty() && format != "jsonld" {
        notes.push("The citation omits the release date because it is not a YYYY, YYYY-MM or YYYY-MM-DD date.".into());
    }
    Ok(CitationExport { text, notes })
}

/// The citation kind of a record, or None for a preferred citation of a type no format models.
fn citation_kind(source: &Metadata) -> Option<CitationKind> {
    let kind = source.bibliography.get("resourceType").map(String::as_str);
    Some(match kind.unwrap_or_default() {
        // `data` is the CFF reference type for a dataset.
        "Dataset" | "dataset" | "data" => CitationKind::Dataset,
        "article" | "journal-article" | "ScholarlyArticle" => CitationKind::Article,
        "conference-paper" | "conference" | "proceedings-article" => CitationKind::Conference,
        _ if source.format == "arxiv" => CitationKind::Preprint,
        "preprint" => CitationKind::Preprint,
        _ if source.format == "cff-preferred" => return None,
        _ => CitationKind::Software,
    })
}

fn unsafe_character(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn clean(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || unsafe_character(c))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Normalize a DOI without decoding percent escapes in a bare identifier.
pub fn doi(input: &str) -> Option<String> {
    let input = input.trim();
    let bare = if let Some(tail) = prefix(input, "doi:") {
        decode_url(tail.trim())?
    } else {
        let host = strip_prefixes(input, &["https://", "http://"]);
        let host = strip_prefixes(host, &["www."]);
        let host = strip_prefixes(host, &["dx."]);
        if let Some(tail) = prefix(host, "doi.org/") {
            decode_url(before_query(tail))?
        } else {
            input.into()
        }
    };
    let bare = bare.trim();
    let (registrant, suffix) = bare.strip_prefix("10.")?.split_once('/')?;
    // The registrant may have dot-separated subdivisions, such as 10.1000.10 (DOI Handbook 2.2.2).
    (registrant
        .split('.')
        .next()
        .is_some_and(|code| (4..=9).contains(&code.len()))
        && registrant
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        && (1..=300).contains(&suffix.chars().count())
        && !suffix
            .chars()
            .any(|ch| ch.is_whitespace() || unsafe_character(ch)))
    .then(|| bare.into())
}

fn decode_url(input: &str) -> Option<String> {
    let mut bytes = input.bytes();
    let mut result = Vec::new();
    while let Some(byte) = bytes.next() {
        let mut look = bytes.clone();
        let digit = |byte: u8| char::from(byte).to_digit(16).map(|d| d as u8);
        if byte == b'%'
            && let Some(a) = look.next().and_then(digit)
            && let Some(b) = look.next().and_then(digit)
        {
            bytes = look;
            result.push(a * 16 + b);
        } else {
            result.push(byte);
        }
    }
    String::from_utf8(result).ok()
}

pub(super) fn swhid(value: &str) -> Option<String> {
    let value = value.trim();
    let mut bits = value.strip_prefix("swh:1:")?.splitn(2, ':');
    let kind = bits.next()?;
    let mut parts = bits.next()?.split(';');
    let hash = parts.next()?;
    (matches!(kind, "cnt" | "dir" | "rev" | "rel" | "snp")
        && hash.len() == 40
        && hash.bytes().all(|c| c.is_ascii_hexdigit())
        && parts.all(|part| {
            !part.is_empty()
                && !part
                    .chars()
                    .any(|c| c.is_whitespace() || unsafe_character(c))
        }))
    .then(|| value.into())
}

pub(super) fn date_parts(text: &str) -> Option<Vec<u32>> {
    let date = text
        .get(..10)
        .filter(|_| text.as_bytes().get(10) == Some(&b'T'))
        .unwrap_or(text);
    let mut parts = Vec::new();
    for (index, part) in date.split('-').enumerate() {
        if index > 2
            || part.len() != if index == 0 { 4 } else { 2 }
            || !part.bytes().all(|ch| ch.is_ascii_digit())
        {
            return None;
        }
        parts.push(part.parse::<u32>().ok()?);
    }
    let year = *parts.first()?;
    let month = parts.get(1).copied().unwrap_or(1);
    let day = parts.get(2).copied().unwrap_or(1);
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => return None,
    };
    (year != 0 && (1..=max).contains(&day)).then_some(parts)
}

fn tex(text: &str) -> String {
    let mut escaped = String::new();
    for ch in clean(text).chars() {
        match ch {
            '\\' => escaped.push_str("\\textbackslash{}"),
            '~' => escaped.push_str("\\textasciitilde{}"),
            '^' => escaped.push_str("\\textasciicircum{}"),
            '{' | '}' | '&' | '%' | '$' | '#' | '_' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

pub(super) fn citation_key(title: &str) -> String {
    let mut truncated = title.split(':').next().unwrap_or(title);
    for marker in [" - ", " \u{2013} ", " \u{2014} "] {
        truncated = truncated.split(marker).next().unwrap_or(truncated);
    }
    // NFKD does not split these letters, so retain their ASCII approximations.
    let mut ascii = String::new();
    for ch in truncated.to_lowercase().chars() {
        ascii.push_str(match ch {
            'ł' => "l",
            'ø' => "o",
            'đ' => "d",
            'ħ' => "h",
            '\u{0131}' => "i",
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            'þ' => "th",
            _ => {
                ascii.push(ch);
                continue;
            }
        });
    }
    let ascii: String = ascii.nfkd().filter(char::is_ascii).collect();
    let words = ascii
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if words.is_empty() {
        "software".into()
    } else {
        words.join("-")
    }
}

fn brace_safe(value: &str) -> String {
    clean(value).replace('{', "%7B").replace('}', "%7D")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CitationKind {
    Software,
    Dataset,
    Article,
    Conference,
    Preprint,
}

#[derive(Default)]
struct Bibliography {
    url: String,
    container: String,
    volume: String,
    issue: String,
    pages: String,
    arxiv: String,
    category: String,
}

fn bibtex_work(
    record: &Record,
    kind: CitationKind,
    bibliography: &Bibliography,
) -> Result<String, String> {
    let authors = record
        .authors
        .iter()
        .map(|person| {
            if person.organization || person.family.is_empty() {
                format!("{{{}}}", tex(&person.name))
            } else if person.given.is_empty() {
                format!("{{{}}}", tex(&person.family))
            } else {
                format!("{{{}}}, {{{}}}", tex(&person.family), tex(&person.given))
            }
        })
        .collect::<Vec<_>>()
        .join(" and ");
    let date = record
        .date
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|part| format!("{part:02}"))
        .collect::<Vec<_>>()
        .join("-");
    let year = record.year();
    let mut fields = IndexMap::new();
    for (term, value) in [
        ("name", format!("{{{}}}", tex(&record.title))),
        ("author", authors),
        ("version", tex(&record.version)),
        ("datePublished", date),
        ("identifier", brace_safe(&record.doi)),
        ("swhid", brace_safe(&record.swhid)),
        ("codeRepository", brace_safe(&record.repo)),
        ("license", tex(&record.license)),
        ("description", tex(&record.description)),
        ("keywords", tex(&record.keywords.join(", "))),
        (
            "publisher",
            if kind != CitationKind::Software {
                tex(&record.publisher)
            } else {
                String::new()
            },
        ),
    ] {
        if !value.is_empty() {
            for field in path("bibtex", term)?.split(" | ") {
                fields.entry(field).or_insert_with(|| {
                    if field == "year" {
                        year.clone()
                    } else {
                        value.clone()
                    }
                });
            }
        }
    }
    let profile = profile::profile()?;
    let conference = kind == CitationKind::Conference;
    for (field, value) in [
        (
            profile.bibtex.container_title.selected(conference),
            bibliography.container.clone(),
        ),
        (&profile.bibtex.slots.volume, bibliography.volume.clone()),
        (&profile.bibtex.slots.issue, bibliography.issue.clone()),
        (
            &profile.bibtex.slots.pagination,
            profile.bibtex_pages(&bibliography.pages),
        ),
    ] {
        if !value.is_empty() {
            fields.insert(field.as_str(), tex(&value));
        }
    }
    if !bibliography.url.is_empty()
        && !fields.contains_key("url")
        && let Some(slot) = path("bibtex", "codeRepository")?
            .split(" | ")
            .find(|slot| *slot == "url")
    {
        fields.insert(slot, brace_safe(&bibliography.url));
    }
    if !bibliography.arxiv.is_empty() {
        let arxiv = &profile.bibtex.arxiv_preprint;
        fields.insert(
            arxiv.slots.arxiv_id.as_str(),
            brace_safe(&bibliography.arxiv),
        );
        fields.insert(arxiv.fixed.name.as_str(), tex(&arxiv.fixed.value));
        if !bibliography.category.is_empty() {
            fields.insert(
                arxiv.slots.primary_category.as_str(),
                tex(&bibliography.category),
            );
        }
    }
    let kind = match kind {
        CitationKind::Software => "software",
        CitationKind::Dataset => "dataset",
        CitationKind::Article => "article",
        CitationKind::Conference => "inproceedings",
        CitationKind::Preprint => "misc",
    };
    let mut output = format!("@{kind}{{{},\n", citation_key(&record.title));
    for (field, value) in fields {
        let _ = writeln!(output, "  {field} = {{{value}}},");
    }
    output.push_str("}\n");
    Ok(output)
}

fn ris_work(
    record: &Record,
    kind: CitationKind,
    bibliography: &Bibliography,
) -> Result<String, String> {
    let entry = match kind {
        CitationKind::Software => "COMP",
        CitationKind::Dataset => "DATA",
        CitationKind::Article => "JOUR",
        CitationKind::Conference => "CPAPER",
        CitationKind::Preprint => "UNPB",
    };
    tagged(
        record,
        "ris",
        entry,
        bibliography,
        kind == CitationKind::Conference,
    )
}

fn endnote(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("endnote does not support citation kind 'dataset'".into());
    }
    tagged(
        record,
        "endnote",
        "Computer Program",
        &Bibliography::default(),
        false,
    )
}

fn tagged(
    record: &Record,
    format: &str,
    kind: &str,
    bibliography: &Bibliography,
    conference: bool,
) -> Result<String, String> {
    let mut output = String::new();
    let mut add = |term, value: &str| -> Result<(), String> {
        let value = clean(value);
        if !value.is_empty() {
            let path = path(format, term)?;
            let tag = path
                .split(" | ")
                .next()
                .unwrap_or(path)
                .split(" + ")
                .next()
                .unwrap_or(path);
            let tag = tag.strip_suffix("[]").unwrap_or(tag);
            if format == "ris" {
                let _ = writeln!(output, "{tag}  - {value}");
            } else {
                let tag = tag.strip_prefix('_').unwrap_or(tag);
                let _ = writeln!(output, "%{tag} {value}");
            }
        }
        Ok(())
    };
    add("resourceType", kind)?;
    add("name", &record.title)?;
    add("version", &record.version)?;
    for author in &record.authors {
        if author.organization || author.given.is_empty() || author.family.is_empty() {
            add("author", &author.name)?;
        } else {
            add("author", &format!("{}, {}", author.family, author.given))?;
        }
    }
    add("identifier", &record.doi)?;
    add(
        "codeRepository",
        if record.repo.is_empty() {
            &bibliography.url
        } else {
            &record.repo
        },
    )?;
    add("description", &record.description)?;
    for keyword in &record.keywords {
        add("keywords", keyword)?;
    }
    add("datePublished", &record.year())?;
    add("publisher", &record.publisher)?;
    if format == "ris" {
        let profile = profile::profile()?;
        let (start, end) = profile.page_range(&bibliography.pages);
        for (tag, text) in [
            (
                profile.ris.container_title.selected(conference),
                bibliography.container.as_str(),
            ),
            (&profile.ris.slots.volume, &bibliography.volume),
            (&profile.ris.slots.issue, &bibliography.issue),
            (&profile.ris.pagination.start, start),
            (&profile.ris.pagination.end, end),
        ] {
            if !text.is_empty() {
                let _ = writeln!(output, "{tag}  - {}", clean(text));
            }
        }
        output.push_str("ER  -\n");
    }
    Ok(output)
}

fn csl_work(
    record: &Record,
    kind: CitationKind,
    bibliography: &Bibliography,
) -> Result<String, String> {
    let authors: Vec<_> = record
        .authors
        .iter()
        .map(|author| {
            if author.organization || author.family.is_empty() {
                json!({ "literal": author.name })
            } else if author.given.is_empty() {
                json!({ "family": author.family })
            } else {
                json!({ "family": author.family, "given": author.given })
            }
        })
        .collect();
    let mut citation = json!({
        "id": citation_key(&record.title),
        "type": match kind {
            CitationKind::Software => "software",
            CitationKind::Dataset => "dataset",
            CitationKind::Article => "article-journal",
            CitationKind::Conference => "paper-conference",
            CitationKind::Preprint => "article",
        },
        "title": record.title,
        "author": authors,
    });
    for (field, value) in [
        ("DOI", &record.doi),
        (
            "URL",
            if record.repo.is_empty() {
                &bibliography.url
            } else {
                &record.repo
            },
        ),
        ("version", &record.version),
        ("container-title", &bibliography.container),
        ("volume", &bibliography.volume),
        ("issue", &bibliography.issue),
        ("page", &bibliography.pages),
    ] {
        if !value.is_empty() {
            citation[field] = json!(value);
        }
    }
    if kind != CitationKind::Software && !record.publisher.is_empty() {
        citation["publisher"] = json!(record.publisher);
    }
    if kind == CitationKind::Preprint {
        citation["genre"] = json!("Preprint");
        if !bibliography.arxiv.is_empty() {
            citation["archive"] = json!("arXiv");
            citation["archive_location"] = json!(bibliography.arxiv);
        }
    }
    if let Some(date) = &record.date {
        citation["issued"] = json!({ "date-parts": [date] });
    }
    serde_json::to_string_pretty(&[citation])
        .map(|text| text + "\n")
        .map_err(|error| error.to_string())
}

fn jsonld(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("jsonld does not support citation kind 'dataset'".into());
    }
    let mut node = serde_json::Map::new();
    node.insert("@context".into(), "https://schema.org".into());
    node.insert("@type".into(), "SoftwareSourceCode".into());
    for (term, text) in [
        ("name", record.title.as_str()),
        ("description", &record.description),
        ("version", &record.version),
        ("codeRepository", &record.repo),
        ("datePublished", schema_date(&record.date_source)),
    ] {
        if !text.is_empty() {
            node.insert(schema_key(term)?.into(), text.into());
        }
    }
    if !record.doi.is_empty() {
        node.insert(
            schema_key("identifier")?.into(),
            format!("https://doi.org/{}", record.doi).into(),
        );
    }
    if let Some(license) = schema_license(&record.license) {
        node.insert(schema_key("license")?.into(), license);
    }
    if !record.keywords.is_empty() {
        node.insert(schema_key("keywords")?.into(), json!(record.keywords));
    }
    for (term, people) in [
        ("author", &record.authors),
        ("contributor", &record.contributors),
    ] {
        if !people.is_empty() {
            let people = people
                .iter()
                .map(|person| schema_person(term, person))
                .collect::<Result<Vec<_>, _>>()?;
            node.insert(schema_key(term)?.into(), people.into());
        }
    }

    // The output may be embedded in a script tag.
    let text = serde_json::to_string_pretty(&node).map_err(|error| error.to_string())?;
    Ok(text.replace('<', "\\u003c") + "\n")
}

fn schema_key(term: &str) -> Result<&'static str, String> {
    // CodeMeta's canonical names are the schema.org properties in this export.
    let slot = path("codemeta", term)?;
    let first = slot.split(" | ").next().unwrap_or(slot);
    Ok(first
        .rsplit('.')
        .next()
        .unwrap_or(first)
        .trim_end_matches("[]"))
}

fn schema_person(term: &str, person: &Person) -> Result<Value, String> {
    let mut data = serde_json::Map::new();
    if person.organization {
        data.insert("@type".into(), "Organization".into());
        data.insert(
            schema_key(&format!("{term}.name"))?.into(),
            person.name.as_str().into(),
        );
    } else {
        data.insert("@type".into(), "Person".into());
        if let Some(id) = &person.orcid {
            data.insert(
                schema_key(&format!("{term}.@id"))?.into(),
                format!("https://orcid.org/{id}").into(),
            );
        }
        for (field, text) in [
            ("givenName", &person.given),
            ("familyName", &person.family),
            ("name", &person.name),
        ] {
            if !text.is_empty() {
                data.insert(
                    schema_key(&format!("{term}.{field}"))?.into(),
                    text.as_str().into(),
                );
            }
        }
    }
    Ok(data.into())
}

fn schema_date(value: &str) -> &str {
    if let Some((date, _)) = value.split_once('T')
        && date.len() == 10
        && date.bytes().enumerate().all(|(index, ch)| match index {
            4 | 7 => ch == b'-',
            _ => ch.is_ascii_digit(),
        })
    {
        return date;
    }
    value
}

pub(super) fn schema_license(value: &str) -> Option<Value> {
    if let Some(url) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        && !url.is_empty()
        && !url.chars().any(char::is_whitespace)
    {
        return Some(value.into());
    }
    let expression = value
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(value);
    let ids = expression.split(" OR ").collect::<IndexSet<_>>();
    if !ids.iter().all(|id| {
        !id.is_empty()
            && !id.eq_ignore_ascii_case("proprietary")
            && !id.to_ascii_lowercase().starts_with("licenseref-")
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte))
    }) {
        return None;
    }
    let urls = ids
        .into_iter()
        .map(|id| format!("https://spdx.org/licenses/{id}"));
    if urls.len() == 1 {
        urls.into_iter().next().map(Value::String)
    } else {
        Some(Value::Array(urls.map(Value::String).collect()))
    }
}

fn apa(record: &Record, dataset: bool) -> Result<String, String> {
    if dataset {
        return Err("apa does not support citation kind 'dataset'".into());
    }
    let names = record
        .authors
        .iter()
        .map(|author| {
            if author.organization || author.family.is_empty() {
                return author.name.clone();
            }
            let initials = author
                .given
                .split_whitespace()
                .map(|word| {
                    word.split('-')
                        .filter_map(|part| part.chars().next())
                        .map(|first| format!("{}.", first.to_uppercase()))
                        .collect::<Vec<_>>()
                        .join("-")
                })
                .collect::<Vec<_>>()
                .join(" ");
            if initials.is_empty() {
                author.family.clone()
            } else {
                format!("{}, {initials}", author.family)
            }
        })
        .collect::<Vec<_>>();
    let authors = match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [others @ .., last] if names.len() > 20 => {
            format!("{}, . . . {last}", others[..19].join(", "))
        }
        [others @ .., last] => format!("{}, & {last}", others.join(", ")),
    };
    let year = record.year();
    let year = if year.is_empty() { "n.d." } else { &year };
    let version = if record.version.is_empty() {
        String::new()
    } else {
        format!(" (Version {})", record.version)
    };
    let work = format!("{}{version} [Computer software].", record.title);
    let mut text = if authors.is_empty() {
        format!("{work} ({year}).")
    } else {
        let period = if authors.ends_with('.') { "" } else { "." };
        format!("{authors}{period} ({year}). {work}")
    };
    if !record.doi.is_empty() {
        let _ = write!(text, " https://doi.org/{}", record.doi);
    } else if !record.repo.is_empty() {
        let _ = write!(text, " {}", record.repo);
    }
    // One line of plain text: drop controls and bidi overrides as the tagged formats do.
    Ok(clean(&text) + "\n")
}

fn before_query(text: &str) -> &str {
    text.split(['?', '#']).next().unwrap_or(text)
}
fn prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}
fn strip_prefixes<'a>(text: &'a str, prefixes: &[&str]) -> &'a str {
    prefixes
        .iter()
        .find_map(|value| prefix(text, value))
        .unwrap_or(text)
}

pub fn arxiv_id(text: &str) -> Option<String> {
    let text = text.trim();
    let value = if let Some(tail) = prefix(text, "arxiv:") {
        tail.trim_start()
    } else if let Some(tail) = prefix(text, "https://").or_else(|| prefix(text, "http://")) {
        let host = strip_prefixes(tail, &["www."]);
        prefix(host, "arxiv.org/abs/").or_else(|| prefix(host, "arxiv.org/pdf/"))?
    } else {
        text
    };
    let value = before_query(value);
    let value = value.strip_suffix(".pdf").unwrap_or(value);
    if value.len() > 100 {
        return None;
    }
    let (id, _) = arxiv_parts(value);
    let digits = |part: &str, len| part.len() == len && part.bytes().all(|ch| ch.is_ascii_digit());
    let valid = if let Some((subject, number)) = id.split_once('/') {
        subject.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && subject
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'-'))
            && digits(number, 7)
    } else {
        id.split_once('.').is_some_and(|(month, number)| {
            digits(month, 4) && (digits(number, 4) || digits(number, 5))
        })
    };
    valid.then(|| value.into())
}

pub fn arxiv_parts(id: &str) -> (&str, &str) {
    id.rmatch_indices(['v', 'V'])
        .next()
        .and_then(|(index, _)| {
            let suffix = id.get(index + 1..)?;
            (suffix.starts_with(|ch| ('1'..='9').contains(&ch))
                && suffix.bytes().all(|ch| ch.is_ascii_digit()))
            .then(|| id.split_at(index))
        })
        .unwrap_or((id, ""))
}
