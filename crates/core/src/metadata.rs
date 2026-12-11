use crate::{Finding, Rule, crosswalk, project::text};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;
use yaml_edit::{AnchorRegistry, Document, YamlFile, YamlNode};

pub(super) const CFF: &str = "cff-1.2.0";
pub(super) const CM3: &str = "https://w3id.org/codemeta/3.0";
pub(super) const CM4: &str = "https://w3id.org/codemeta/4.0";
const SCALARS: &[(&str, Rule)] = &[
    ("name", Rule::NameMismatch),
    ("version", Rule::VersionMismatch),
    ("description", Rule::DescriptionMismatch),
    ("license", Rule::LicenseMismatch),
    ("codeRepository", Rule::RepositoryMismatch),
    ("datePublished", Rule::DateMismatch),
    ("identifier", Rule::DoiMismatch),
    ("swhid", Rule::SwhidMismatch),
];
const EXTRA: &[&str] = &[
    "resourceType",
    "url",
    "publisher",
    "containerTitle",
    "volume",
    "issue",
    "arxivId",
    "primaryCategory",
];
const ROLES: &[(&str, Rule)] = &[
    ("author", Rule::AuthorMismatch),
    ("contributor", Rule::ContributorMismatch),
];

#[derive(Debug, Default)]
pub(super) struct Metadata {
    pub(super) preferred: Option<Box<Self>>,
    pub(super) bibliography: BTreeMap<&'static str, String>,
    pub(super) format: &'static str,
    pub(super) scalars: BTreeMap<&'static str, String>,
    pub(super) keywords: Option<Vec<String>>,
    pub(super) people: BTreeMap<&'static str, Vec<Person>>,
    /// Per role, the ORCID slot values that are not an ORCID iD, so are not read as one.
    pub(super) omitted: BTreeMap<&'static str, Vec<String>>,
}

#[derive(Debug)]
pub(super) struct Person {
    pub(super) given: Option<String>,
    pub(super) family: Option<String>,
    pub(super) name: Option<String>,
    pub(super) orcid: Option<String>,
    pub(super) kind: Option<String>,
}

pub(super) fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect()
}

fn words(value: &Value) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let raw = value.as_str().ok_or("expected a string")?;
    let result = normalized(raw);
    Ok((!result.is_empty()).then_some(result))
}

/// Native CLI paths reach here unchanged, so a Windows path names its file after a backslash.
fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn format(path: &str) -> Option<&'static str> {
    match basename(path) {
        "CITATION.cff" | "citation.cff" => Some(CFF),
        "codemeta.json" | "dataset.codemeta.json" => Some("codemeta"),
        "arxiv.json" => Some("arxiv"),
        "PKG-INFO" | "METADATA" => Some("pkg-info"),
        ".zenodo.json" => Some("zenodo"),
        "Cargo.toml" => Some("cargo"),
        "pyproject.toml" => Some("pep621"),
        "package.json" => Some("npm"),
        _ => None,
    }
}

pub(super) fn is_supported(path: &str) -> bool {
    format(path).is_some()
}

pub(super) fn read_only_path(path: &str) -> bool {
    matches!(
        basename(path).to_ascii_lowercase().as_str(),
        "cargo.toml"
            | "pyproject.toml"
            | "package.json"
            | "project.toml"
            | "juliaproject.toml"
            | "description"
            | "pom.xml"
            | "pkg-info"
            | "metadata"
            | "typst.toml"
            | "_extension.yml"
            | "_extension.yaml"
            | "composer.json"
            | "ro-crate-metadata.json"
            | "croissant.json"
    )
}

fn yaml_value(
    node: YamlNode,
    anchors: &AnchorRegistry,
    budget: &mut usize,
    depth: usize,
) -> Result<Value, String> {
    if depth > 64 || *budget == 0 {
        return Err("CFF structure exceeds the read limit".into());
    }
    *budget -= 1;
    match node {
        YamlNode::Scalar(value) => Ok(if value.is_null() {
            Value::Null
        } else {
            value.as_string().into()
        }),
        YamlNode::Mapping(mapping) => {
            let mut result = Map::new();
            for (key, value) in mapping.iter() {
                let YamlNode::Scalar(key) = key else {
                    return Err("expected a scalar CFF key".into());
                };
                let key = key.as_string();
                if result
                    .insert(key.clone(), yaml_value(value, anchors, budget, depth + 1)?)
                    .is_some()
                {
                    return Err(format!("duplicate CFF key {key:?}"));
                }
            }
            Ok(result.into())
        }
        YamlNode::Sequence(sequence) => sequence
            .values()
            .map(|value| yaml_value(value, anchors, budget, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        YamlNode::Alias(alias) => yaml_value(
            anchors.resolve_alias(&alias).map_err(|e| e.to_string())?,
            anchors,
            budget,
            depth + 1,
        ),
        _ => Err("unsupported CFF value".into()),
    }
}

fn cff(raw: &str) -> Result<Value, String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let parsed = YamlFile::parse(&normalized);
    if let Some(error) = parsed.positioned_errors().first() {
        return Err(error.to_string());
    }
    let file = parsed.tree();
    let mut docs = file.documents();
    let document = docs.next().ok_or("expected one CFF document")?;
    if docs.next().is_some() {
        return Err("expected one CFF document".into());
    }
    cff_value(&document)
}

/// Read a CFF record from a document the caller already parsed and checked, as lint does.
pub(super) fn cff_record(document: &Document) -> Result<Metadata, String> {
    record(&cff_value(document)?, CFF)
}

fn cff_value(document: &Document) -> Result<Value, String> {
    let anchors = AnchorRegistry::from_document(document);
    let mapping = document.as_mapping().ok_or("expected a CFF mapping")?;
    let value = yaml_value(YamlNode::Mapping(mapping), &anchors, &mut 80_000, 0)?;
    if value.get("cff-version").and_then(Value::as_str) != Some("1.2.0") {
        return Err("expected cff-version 1.2.0".into());
    }
    Ok(value)
}

fn json_doc(raw: &str) -> Result<Value, String> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    if !doc.is_object() {
        return Err("expected a JSON object".into());
    }
    Ok(doc)
}

pub(super) fn cm_format(doc: &Value) -> Result<&'static str, String> {
    let context = doc.get("@context").ok_or("missing CodeMeta context")?;
    match crate::hosted_lint::codemeta_versions(context).next() {
        Some("2.0") => Ok("codemeta-2"),
        Some("3.0" | "3.1") => Ok("codemeta"),
        Some("4.0") => Ok("codemeta-4"),
        _ => Err("unsupported CodeMeta context".into()),
    }
}

pub(super) fn has_codemeta4(doc: &Value) -> bool {
    doc.get("@context").is_some_and(|context| {
        crate::hosted_lint::codemeta_versions(context).any(|version| version == "4.0")
    })
}

/// A manifest of no released package: a virtual Cargo workspace, a pyproject.toml without
/// `[build-system]` or `[project]`, or a private package.json. Only an explicit source reads one.
pub(super) fn is_unreleased_manifest(path: &str, bytes: &[u8]) -> bool {
    let toml = || text(bytes).and_then(toml_doc);
    match format(path) {
        Some("cargo") => toml().is_ok_and(|value| {
            value.get("workspace").is_some_and(Value::is_object) && value.get("package").is_none()
        }),
        Some("pep621") => toml().is_ok_and(|value| {
            value.get("build-system").is_none() || value.get("project").is_none()
        }),
        Some("npm") => text(bytes)
            .and_then(json_doc)
            .is_ok_and(|value| value.get("private") == Some(&Value::Bool(true))),
        _ => false,
    }
}

fn toml_doc(raw: &str) -> Result<Value, String> {
    let doc: toml::Table = toml::from_str(raw).map_err(|e| crate::project::toml_error(&e))?;
    serde_json::to_value(doc).map_err(|e| e.to_string())
}

fn cargo(mut doc: Value, workspace: Option<&[u8]>) -> Result<Value, String> {
    let supplied = workspace.map(|bytes| toml_doc(text(bytes)?)).transpose()?;
    let shared = supplied
        .as_ref()
        .unwrap_or(&doc)
        .pointer("/workspace/package")
        .cloned();
    let package = doc
        .get_mut("package")
        .and_then(Value::as_object_mut)
        .ok_or("expected a Cargo [package] table")?;
    for term in SCALARS
        .iter()
        .map(|(term, _)| term)
        .chain(&["author", "keywords"])
    {
        let Some(slot) = crosswalk::slot("cargo", term)? else {
            continue;
        };
        let key = slot
            .strip_prefix("package.")
            .ok_or("expected a mapped Cargo package slot")?
            .trim_end_matches("[]");
        if package
            .get(key)
            .is_some_and(|value| value.get("workspace").and_then(Value::as_bool) == Some(true))
        {
            let inherited = shared
                .as_ref()
                .and_then(|table| table.get(key))
                .ok_or_else(|| format!("cannot resolve inherited Cargo field {key:?}"))?;
            package.insert(key.into(), inherited.clone());
        }
    }
    Ok(doc)
}

fn field<'a>(doc: &'a Value, format: &str, term: &str) -> Result<Vec<&'a Value>, String> {
    crosswalk::slot(format, term)?
        .map_or_else(|| Ok(Vec::new()), |slot| crosswalk::resolve(doc, slot))
}

fn scalar(doc: &Value, format: &str, term: &str) -> Result<Option<String>, String> {
    let path = crosswalk::slot(format, term)?;
    let Some(path) = path else {
        return Ok(None);
    };
    for alternative in path.split(" | ") {
        for value in crosswalk::resolve(doc, alternative)? {
            let result = match term {
                "license" => license(value),
                "identifier" | "swhid" => identifier(value, term),
                "resourceType" if value.is_array() => value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(Value::as_str)
                    .map(str::to_owned),
                "datePublished" | "volume" | "issue" if value.is_number() => {
                    Some(value.to_string())
                }
                // The renderer escapes plain text for Zenodo's HTML description.
                "description" if format == "zenodo" => words(value)?.map(|text| {
                    text.replace("&lt;", "<")
                        .replace("&gt;", ">")
                        .replace("&amp;", "&")
                }),
                "codeRepository" => words(value.get("url").unwrap_or(value))?
                    .map(|value| crate::normalization::repository_decode(&value, format)),
                _ => words(value).map_err(|error| format!("{term}: {error}"))?,
            };
            if result.is_some() {
                return Ok(result);
            }
        }
    }
    Ok(None)
}

fn license(value: &Value) -> Option<String> {
    if let Some(values) = value.as_array() {
        let items: Vec<_> = values.iter().filter_map(license).collect();
        return (!items.is_empty()).then(|| items.join(" OR "));
    }
    let raw = value.as_str().or_else(|| {
        ["id", "@id", "text"]
            .iter()
            .find_map(|key| value.get(key).and_then(Value::as_str))
    })?;
    let normalized = normalized(raw);
    let id = normalized
        .strip_prefix("https://spdx.org/licenses/")
        .or_else(|| normalized.strip_prefix("http://spdx.org/licenses/"))
        .unwrap_or(&normalized)
        .trim_end_matches(".html");
    (!id.is_empty()).then(|| id.to_owned())
}

pub(super) fn license_alternatives(text: &str) -> Option<Vec<&'static str>> {
    if let Some(id) = spdx::identifiers::LICENSES
        .iter()
        .find(|id| id.name.eq_ignore_ascii_case(text))
    {
        return Some(vec![id.name]);
    }
    use spdx::expression::{ExprNode, Operator};
    let expression = spdx::Expression::parse_mode(
        text,
        spdx::ParseMode {
            allow_deprecated: true,
            ..spdx::ParseMode::STRICT
        },
    )
    .ok()?;
    if expression
        .iter()
        .any(|node| matches!(node, ExprNode::Op(Operator::And)))
    {
        return None;
    }
    expression
        .requirements()
        .map(|term| match &term.req {
            spdx::LicenseReq {
                license:
                    spdx::LicenseItem::Spdx {
                        id,
                        or_later: false,
                    },
                addition: None,
            } => Some(id.name),
            _ => None,
        })
        .collect()
}

fn identifier(value: &Value, term: &str) -> Option<String> {
    if let Some(items) = value.as_array() {
        return items.iter().find_map(|item| identifier(item, term));
    }
    let raw = value
        .as_str()
        .or_else(|| value.get("value").and_then(Value::as_str))?;
    if term == "swhid" {
        crate::citation_export::swhid(raw)
    } else {
        crate::citation_export::doi(raw)
    }
}

fn person_slot(format: &str, role: &str, suffix: &str) -> Result<Option<&'static str>, String> {
    let Some(path) = crosswalk::slot(format, &format!("{role}.{suffix}"))? else {
        return Ok(None);
    };
    let list = crosswalk::path(format, role)?;
    Ok(path
        .strip_prefix(list)
        .and_then(|rest| rest.strip_prefix('.')))
}

fn person_value(
    person: &Value,
    format: &str,
    role: &str,
    suffix: &str,
) -> Result<Option<String>, String> {
    let Some(leaf) = person_slot(format, role, suffix)? else {
        return Ok(None);
    };
    let value = if format.starts_with("codemeta") {
        jsonld_keyword(person, leaf)
    } else {
        person.get(leaf)
    };
    words(value.unwrap_or(&Value::Null))
}

pub(super) fn jsonld_keyword<'a>(object: &'a Value, key: &str) -> Option<&'a Value> {
    object.get(key).or_else(|| {
        matches!(key, "@id" | "@type")
            .then(|| key.trim_start_matches('@'))
            .and_then(|alias| object.get(alias))
    })
}

fn orcid(raw: &str) -> Option<String> {
    let raw = raw.to_ascii_lowercase();
    let raw = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(&raw);
    let raw = raw.strip_prefix("www.").unwrap_or(raw);
    let id = raw
        .strip_prefix("orcid.org/")
        .unwrap_or(raw)
        .trim_end_matches('/')
        .to_ascii_uppercase();
    if id.len() == 19
        && id.bytes().enumerate().all(|(i, b)| match i {
            4 | 9 | 14 => b == b'-',
            18 => b.is_ascii_digit() || b == b'X',
            _ => b.is_ascii_digit(),
        })
    {
        Some(id)
    } else {
        None
    }
}

pub(super) fn provider_orcid(
    person: &Value,
    format: &str,
    role: &str,
) -> Result<Option<String>, String> {
    let Some(leaf) = person_slot(format, role, "@id")? else {
        return Ok(None);
    };
    Ok(crosswalk::resolve(person, leaf)?
        .into_iter()
        .filter_map(Value::as_str)
        .filter_map(|raw| orcid(raw.trim()))
        .find(|id| {
            let total = id
                .bytes()
                .filter(u8::is_ascii_digit)
                .take(15)
                .fold(0, |total, digit| (total + usize::from(digit - b'0')) * 2);
            id.as_bytes().last() == b"0123456789X".get((12 - total % 11) % 11)
        }))
}

fn read_people(
    doc: &Value,
    format: &str,
    role: &'static str,
    omitted: &mut BTreeMap<&'static str, Vec<String>>,
) -> Result<Option<Vec<Person>>, String> {
    let Some(mapped) = crosswalk::slot(format, role)? else {
        return Ok(None);
    };
    let nodes = if let Some(leaf) = mapped.strip_suffix("[]").filter(|leaf| !leaf.contains(' ')) {
        let values = crosswalk::resolve(doc, leaf)?;
        match values.as_slice() {
            [] | [Value::Null] => return Ok(None),
            [Value::Array(items)] => items.iter().collect(),
            [value @ Value::Object(_)] if format.starts_with("codemeta") => vec![*value],
            _ => return Err(format!("{role}: expected a list of people")),
        }
    } else {
        let nodes = field(doc, format, role)?;
        // An absent field holds no people to compare; only an empty list says there are none.
        if nodes.is_empty() {
            return Ok(None);
        }
        nodes
    };
    if nodes.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let people = nodes
        .into_iter()
        .map(|node| {
            let value = |suffix| person_value(node, format, role, suffix);
            let given = value("givenName")?;
            let family = value("familyName")?;
            let kind = value("resourceType")?;
            if kind.as_deref() == Some("Role") {
                return Ok(None);
            }
            let orcid = if matches!(format, "crossref" | "datacite") {
                provider_orcid(node, format, role)?
            } else {
                // A value that is not an ORCID is not read as one, as lint accepts it. CodeMeta
                // keeps another IRI as the node identifier; a local one (`#marie`, `_:b0`)
                // names nothing outside its document.
                value("@id")?.and_then(|id| {
                    orcid(&id).or_else(|| {
                        // Only an orcid.org IRI is meant as an ORCID in CodeMeta's node `@id`.
                        if !format.starts_with("codemeta")
                            || id.to_ascii_lowercase().contains("orcid.org/")
                        {
                            omitted.entry(role).or_default().push(id.clone());
                        }
                        (format.starts_with("codemeta") && id.contains("://")).then_some(id)
                    })
                })
            };
            let single_name = matches!(format, "zenodo" | "npm" | "pep621" | "cargo" | "pkg-info");
            let (given, family, name) = if single_name {
                if node.is_null() && format == "npm" {
                    return Ok(None);
                }
                let name = match node.as_str() {
                    Some(raw) => Some(normalized(raw.split(['<', '(']).next().unwrap_or(raw))),
                    None => given.or(family),
                };
                if name.is_none() && format == "pep621" {
                    return Ok(None);
                }
                if format == "zenodo"
                    && let Some((given, family)) =
                        name.as_deref().and_then(crate::normalization::zenodo_name)
                {
                    (
                        Some(given).filter(|given| !given.is_empty()),
                        Some(family),
                        None,
                    )
                } else {
                    (None, None, name)
                }
            } else if format.starts_with("cff") {
                // CFF keeps a particle and a suffix apart; other formats hold them in the family name.
                let part = |key| node.get(key).and_then(Value::as_str).map(normalized);
                let parts: Vec<_> = [part("name-particle"), family, part("name-suffix")]
                    .into_iter()
                    .flatten()
                    .filter(|part| !part.is_empty())
                    .collect();
                let family = (!parts.is_empty()).then(|| parts.join(" "));
                (given, family, value("name")?)
            } else {
                let name = value("name")?;
                let (given, family) = match &name {
                    Some(name) if format.starts_with("codemeta") => {
                        crate::normalization::complete_name_parts(name, given, family)
                    }
                    _ => (given, family),
                };
                (given, family, name)
            };
            if given.is_none() && family.is_none() && name.as_deref().is_none_or(str::is_empty) {
                return Err(format!("{role}: expected a name"));
            }
            Ok(Some(Person {
                given,
                family,
                name,
                orcid,
                kind,
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let people: Vec<_> = people.into_iter().flatten().collect();
    Ok((!people.is_empty()).then_some(people))
}

pub(super) fn document(
    path: &str,
    bytes: &[u8],
    explicit: Option<&'static str>,
    workspace: Option<&[u8]>,
) -> Result<(Value, &'static str), String> {
    let mut format = explicit
        .or_else(|| format(path))
        .ok_or("unsupported metadata format")?;
    let raw = text(bytes)?;
    let doc = match format {
        CFF => cff(raw)?,
        "pkg-info" => crate::core_metadata::parse(raw)?,
        "cargo" => cargo(toml_doc(raw)?, workspace)?,
        "pep621" => {
            let mut doc = toml_doc(raw)?;
            let project = doc
                .get("project")
                .and_then(Value::as_object)
                .ok_or("expected a PEP 621 [project] table")?;
            if let Some(dynamic) = project.get("dynamic") {
                for key in dynamic
                    .as_array()
                    .ok_or("expected a list of dynamic field names")?
                {
                    let key = key.as_str().ok_or("expected a dynamic field name")?;
                    if project.contains_key(key) {
                        return Err(format!("field {key:?} is both static and dynamic"));
                    }
                }
            }
            pep621_urls(&mut doc)?;
            doc
        }
        _ => json_doc(raw)?,
    };
    if format.starts_with("codemeta") {
        format = cm_format(&doc)?;
    }
    Ok((doc, format))
}

/// Copy `[project.urls]` entries to the labels the pep621 rows name, comparing labels as
/// https://packaging.python.org/en/latest/specifications/well-known-project-urls/ does:
/// lower case without punctuation or whitespace. Aliases such as `sourcecode` and `github`
/// match once the row lists them, as the pkg-info row does.
fn pep621_urls(doc: &mut Value) -> Result<(), String> {
    let Some(urls) = doc
        .pointer_mut("/project/urls")
        .and_then(Value::as_object_mut)
    else {
        return Ok(());
    };
    let label = |text: &str| {
        text.chars()
            .filter(|ch| ch.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let mut found = Vec::new();
    if let Some(path) = crosswalk::slot("pep621", "codeRepository")? {
        for slot in path
            .split(" | ")
            .filter_map(|path| path.strip_prefix("project.urls."))
            .filter(|slot| !urls.contains_key(*slot))
        {
            if let Some(url) = urls
                .iter()
                .find(|(key, _)| label(key) == label(slot))
                .map(|(_, url)| url.clone())
            {
                found.push((slot, url));
            }
        }
    }
    for (slot, url) in found {
        urls.insert(slot.into(), url);
    }
    Ok(())
}

pub(super) fn read(
    path: &str,
    bytes: &[u8],
    explicit: Option<&'static str>,
    workspace: Option<&[u8]>,
) -> Result<Metadata, String> {
    let (doc, format) = document(path, bytes, explicit, workspace)?;
    record(&doc, format)
}

pub(super) fn record(doc: &Value, format: &'static str) -> Result<Metadata, String> {
    let mut result = Metadata {
        format,
        ..Metadata::default()
    };
    for &(term, _) in SCALARS {
        if let Some(value) = scalar(doc, format, term)? {
            result.scalars.insert(term, value);
        }
    }
    for &term in EXTRA {
        if let Some(value) = scalar(doc, format, term)? {
            result.bibliography.insert(term, value);
        }
    }
    if format == "cff-preferred" {
        let pages = field(doc, format, "pagination")?
            .into_iter()
            .map(|value| {
                if value.is_number() {
                    Ok(Some(value.to_string()))
                } else {
                    words(value)
                }
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("–");
        if !pages.is_empty() {
            result.bibliography.insert("pagination", pages);
        }
    }
    if format == CFF
        && let Some(preferred) = field(doc, format, "preferredCitation")?.first()
    {
        let mut preferred = record(preferred, "cff-preferred")?;
        for (role, values) in std::mem::take(&mut preferred.omitted) {
            result.omitted.entry(role).or_default().extend(values);
        }
        result.preferred = Some(Box::new(preferred));
    }
    if let Some(value) = field(doc, format, "keywords")?.first() {
        result.keywords = Some(if let Some(values) = value.as_array() {
            values
                .iter()
                .map(words)
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .flatten()
                .collect()
        } else if format.starts_with("codemeta")
            && let Some(value) = value.as_str()
        {
            value
                .split([',', '，', '、'])
                .map(normalized)
                .filter(|word| !word.is_empty())
                .collect()
        } else {
            return Err("keywords: expected a list".into());
        });
    }
    for &(role, _) in ROLES {
        if let Some(people) = read_people(doc, format, role, &mut result.omitted)? {
            result.people.insert(role, people);
        }
    }
    Ok(result)
}

impl Person {
    fn label(&self) -> String {
        let name = match (&self.name, &self.given, &self.family) {
            (Some(name), _, _) => name.clone(),
            (None, Some(given), Some(family)) => format!("{given} {family}"),
            (None, Some(part), None) | (None, None, Some(part)) => part.clone(),
            (None, None, None) => return self.orcid.clone().unwrap_or_else(|| "unnamed".into()),
        };
        // agrees() compares ORCIDs, so a mismatch can differ in the ORCID alone.
        match &self.orcid {
            Some(orcid) => format!("{name} ({orcid})"),
            None => name,
        }
    }

    fn names(&self) -> Vec<String> {
        if let Some(name) = &self.name {
            return vec![
                name.replace(',', " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase(),
            ];
        }
        match (&self.given, &self.family) {
            (Some(given), Some(family)) => vec![
                format!("{given} {family}").to_lowercase(),
                format!("{family} {given}").to_lowercase(),
            ],
            (Some(part), None) | (None, Some(part)) => vec![part.to_lowercase()],
            _ => Vec::new(),
        }
    }

    fn agrees(&self, peer: &Self) -> bool {
        if let (Some(a), Some(b)) = (&self.orcid, &peer.orcid)
            && a != b
        {
            return false;
        }
        if let (Some(a), Some(b)) = (&self.kind, &peer.kind)
            && a != b
        {
            return false;
        }
        if let (Some(a), Some(b), Some(c), Some(d)) =
            (&self.given, &self.family, &peer.given, &peer.family)
        {
            return a.to_lowercase() == c.to_lowercase() && b.to_lowercase() == d.to_lowercase();
        }
        let other = peer.names();
        self.names().iter().any(|name| other.contains(name))
    }
}

fn quoted(value: &str) -> String {
    format!("'{value}'")
}

fn listed(values: &[String]) -> String {
    let items: Vec<_> = values.iter().map(|value| quoted(value)).collect();
    format!("[{}]", items.join(", "))
}

impl Metadata {
    pub(super) fn compare(&self, source: &str, target: &str, peer: &Self) -> Vec<Finding> {
        let mut findings = Vec::new();
        let mismatch = |term, rule, expected: String, found: String| {
            Finding::new(
                target,
                rule,
                Some(term),
                format!("{term} differs from {source}: expected {expected}, found {found}"),
            )
        };
        let manifest = |format| matches!(format, "cargo" | "pep621" | "npm" | "pkg-info");
        for &(term, rule) in SCALARS {
            if matches!(term, "name" | "description")
                && (manifest(self.format) || manifest(peer.format))
            {
                continue;
            }
            if let (Some(left), Some(right)) = (self.scalars.get(term), peer.scalars.get(term))
                && !match term {
                    "version" => crate::versions::equivalent(left, right),
                    "license" => {
                        left.eq_ignore_ascii_case(right)
                            || license_alternatives(left)
                                .zip(license_alternatives(right))
                                .is_some_and(|(a, b)| a == b)
                    }
                    "identifier" => left.eq_ignore_ascii_case(right),
                    // A datetime agrees with its date, which is all CFF and Zenodo keep.
                    "datePublished" => match (
                        crate::citation_export::date_parts(left),
                        crate::citation_export::date_parts(right),
                    ) {
                        (Some(a), Some(b)) => a == b,
                        _ => left == right,
                    },
                    "swhid" => left
                        .split(';')
                        .next()
                        .zip(right.split(';').next())
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)),
                    _ => left == right,
                }
            {
                findings.push(mismatch(term, rule, quoted(left), quoted(right)));
            }
        }
        if let (Some(left), Some(right)) = (&self.keywords, &peer.keywords)
            && left.iter().collect::<BTreeSet<_>>() != right.iter().collect::<BTreeSet<_>>()
        {
            findings.push(mismatch(
                "keywords",
                Rule::KeywordsMismatch,
                listed(left),
                listed(right),
            ));
        }
        for &(role, rule) in ROLES {
            if let (Some(left), Some(right)) = (self.people.get(role), peer.people.get(role)) {
                let (left, right) =
                    if role == "author" && (self.format == "npm" || peer.format == "npm") {
                        (&left[..left.len().min(1)], &right[..right.len().min(1)])
                    } else {
                        (left.as_slice(), right.as_slice())
                    };
                if left.len() != right.len() || !left.iter().zip(right).all(|(a, b)| a.agrees(b)) {
                    let names = |people: &[Person]| {
                        listed(&people.iter().map(Person::label).collect::<Vec<_>>())
                    };
                    findings.push(mismatch(role, rule, names(left), names(right)));
                }
            }
        }
        findings
    }
}

pub(super) use crate::render::Renderer;

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn mismatch_messages_show_the_expected_and_found_values() -> Result<(), String> {
        let cff = |version: &str, keywords: &str, family: &str| {
            format!(
                "cff-version: 1.2.0\nmessage: Cite it.\ntitle: lensgrind\nversion: {version}\n\
                 keywords: [{keywords}]\nauthors:\n  - given-names: Marie\n    family-names: {family}\n"
            )
        };
        let source = read(
            "CITATION.cff",
            cff("1.2.0", "optics, cli", "Curie").as_bytes(),
            None,
            None,
        )?;
        let peer = read(
            "CITATION.cff",
            cff("1.1.0", "optics", "Hua").as_bytes(),
            None,
            None,
        )?;
        let messages: Vec<_> = source
            .compare("CITATION.cff", ".zenodo.json", &peer)
            .into_iter()
            .map(|finding| finding.message)
            .collect();
        assert_eq!(
            messages,
            [
                "version differs from CITATION.cff: expected '1.2.0', found '1.1.0'",
                "keywords differs from CITATION.cff: expected ['optics', 'cli'], found ['optics']",
                "author differs from CITATION.cff: expected ['Marie Curie'], found ['Marie Hua']",
            ]
        );
        Ok(())
    }

    #[test]
    fn person_mismatch_messages_show_a_differing_orcid() -> Result<(), String> {
        let cff = |orcid: &str| {
            format!(
                "cff-version: 1.2.0\nmessage: Cite it.\ntitle: lensgrind\nauthors:\n  - given-names: Marie\n    \
                 family-names: Curie\n    orcid: https://orcid.org/{orcid}\n"
            )
        };
        let source = read(
            "CITATION.cff",
            cff("0000-0002-1825-0097").as_bytes(),
            None,
            None,
        )?;
        let peer = read(
            "CITATION.cff",
            cff("0000-0001-5109-3700").as_bytes(),
            None,
            None,
        )?;
        let messages: Vec<_> = source
            .compare("CITATION.cff", ".zenodo.json", &peer)
            .into_iter()
            .map(|finding| finding.message)
            .collect();
        assert_eq!(
            messages,
            [
                "author differs from CITATION.cff: expected ['Marie Curie (0000-0002-1825-0097)'], \
                 found ['Marie Curie (0000-0001-5109-3700)']"
            ]
        );
        Ok(())
    }
}
