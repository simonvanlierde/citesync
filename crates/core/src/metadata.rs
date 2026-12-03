use crate::{Finding, crosswalk, project::text};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;
use yaml_edit::{AnchorRegistry, YamlFile, YamlNode};

const CFF: &str = "cff-1.2.0";
const CM3: &str = "https://w3id.org/codemeta/3.0";
const CM4: &str = "https://w3id.org/codemeta/4.0";
const SCALARS: &[&str] = &[
    "name",
    "version",
    "description",
    "license",
    "codeRepository",
    "datePublished",
    "identifier",
];
const ROLES: &[&str] = &["author", "contributor"];

#[derive(Debug, Default)]
pub(super) struct Metadata {
    scalars: BTreeMap<&'static str, String>,
    keywords: Option<Vec<String>>,
    people: BTreeMap<&'static str, Vec<Person>>,
}

#[derive(Debug)]
struct Person {
    given: Option<String>,
    family: Option<String>,
    name: Option<String>,
    orcid: Option<String>,
    kind: Option<String>,
}

fn normalized(value: &str) -> String {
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

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn format(path: &str) -> Option<&'static str> {
    match basename(path) {
        "CITATION.cff" | "citation.cff" => Some(CFF),
        "codemeta.json" => Some("codemeta"),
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
    let anchors = AnchorRegistry::from_document(&document);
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

fn cm_format(doc: &Value) -> Result<&'static str, String> {
    let context = doc.get("@context").ok_or("missing CodeMeta context")?;
    match context.as_str().map(|value| value.trim_end_matches('/')) {
        Some(CM3 | "https://w3id.org/codemeta/3.1" | "https://w3id.org/codemeta/3.1.0") => {
            Ok("codemeta")
        }
        Some(CM4) => Ok("codemeta-4"),
        Some("https://doi.org/10.5063/schema/codemeta-2.0" | "https://w3id.org/codemeta/2.0") => {
            Ok("codemeta-2")
        }
        _ => Err("unsupported CodeMeta context".into()),
    }
}

fn toml_doc(raw: &str) -> Result<Value, String> {
    let doc: toml::Table = toml::from_str(raw).map_err(|e| e.to_string())?;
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
    for term in SCALARS.iter().chain(["author", "keywords"].iter()) {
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
    let Some(value) = field(doc, format, term)?.first().copied() else {
        return Ok(None);
    };
    if (format == "zenodo" || format == "pep621") && term == "license" && value.is_object() {
        return words(
            value
                .get(if format == "zenodo" { "id" } else { "text" })
                .unwrap_or(&Value::Null),
        );
    }
    if format == "npm" && term == "codeRepository" && value.is_object() {
        return words(value.get("url").unwrap_or(&Value::Null));
    }
    words(value).map_err(|error| format!("{term}: {error}"))
}

fn person_value(
    person: &Value,
    format: &str,
    role: &str,
    suffix: &str,
) -> Result<Option<String>, String> {
    let Some(path) = crosswalk::slot(format, &format!("{role}.{suffix}"))? else {
        return Ok(None);
    };
    let list = crosswalk::path(format, role)?;
    let Some(leaf) = path
        .strip_prefix(list)
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return Ok(None);
    };
    words(person.get(leaf).unwrap_or(&Value::Null))
}

fn orcid(raw: &str) -> Result<String, String> {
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
        Ok(id)
    } else {
        Err("invalid ORCID".into())
    }
}

fn read_people(doc: &Value, format: &str, role: &str) -> Result<Option<Vec<Person>>, String> {
    let nodes = field(doc, format, role)?;
    if nodes.is_empty() {
        return Ok(None);
    }
    let people = nodes
        .into_iter()
        .map(|node| {
            let value = |suffix| person_value(node, format, role, suffix);
            let given = value("givenName")?;
            let family = value("familyName")?;
            let raw_id = value("@id")?;
            let id = raw_id.as_deref().map(orcid).transpose();
            // CodeMeta permits person identifiers other than ORCID.
            let orcid = if format.starts_with("codemeta")
                && raw_id.as_deref().is_some_and(|id| {
                    id.contains("://") && !id.to_ascii_lowercase().contains("orcid.org/")
                }) {
                raw_id
            } else {
                id?
            };
            let single_name = matches!(format, "zenodo" | "npm" | "pep621" | "cargo");
            let (given, family, name) = if single_name {
                let name = match node.as_str() {
                    Some(raw) => Some(normalized(raw.split(['<', '(']).next().unwrap_or(raw))),
                    None => given.or(family),
                };
                (None, None, name)
            } else {
                (given, family, value("name")?)
            };
            if given.is_none() && family.is_none() && name.as_deref().is_none_or(str::is_empty) {
                return Err(format!("{role}: expected a name"));
            }
            Ok(Person {
                given,
                family,
                name,
                orcid,
                kind: value("resourceType")?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Some(people))
}

pub(super) fn read(
    path: &str,
    bytes: &[u8],
    explicit: Option<&str>,
    workspace: Option<&[u8]>,
) -> Result<Metadata, String> {
    let mut format = explicit
        .or_else(|| format(path))
        .ok_or("unsupported metadata format")?;
    let raw = text(bytes)?;
    let doc = match format {
        CFF => cff(raw)?,
        "cargo" => cargo(toml_doc(raw)?, workspace)?,
        "pep621" => {
            let mut doc = toml_doc(raw)?;
            let project = doc
                .get_mut("project")
                .and_then(Value::as_object_mut)
                .ok_or("expected a PEP 621 [project] table")?;
            if let Some(Value::Array(dynamic)) = project.get("dynamic") {
                for key in dynamic.clone() {
                    let key = key.as_str().ok_or("expected a dynamic field name")?;
                    if project.contains_key(key) {
                        return Err(format!("field {key:?} is both static and dynamic"));
                    }
                }
            }
            doc
        }
        _ => json_doc(raw)?,
    };
    if format.starts_with("codemeta") {
        format = cm_format(&doc)?;
    }
    let mut result = Metadata::default();
    for &term in SCALARS {
        if let Some(value) = scalar(&doc, format, term)? {
            result.scalars.insert(term, value);
        }
    }
    if let Some(value) = field(&doc, format, "keywords")?.first() {
        let values = value.as_array().ok_or("keywords: expected a list")?;
        result.keywords = Some(
            values
                .iter()
                .map(words)
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .flatten()
                .collect(),
        );
    }
    for &role in ROLES {
        if let Some(people) = read_people(&doc, format, role)? {
            result.people.insert(role, people);
        }
    }
    Ok(result)
}

impl Person {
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

impl Metadata {
    pub(super) fn compare(&self, source: &str, target: &str, peer: &Self) -> Vec<Finding> {
        let mut findings = Vec::new();
        let mismatch = |term| {
            Finding::new(
                target,
                "authored-mismatch",
                Some(term),
                format!("{term} differs from {source}"),
            )
        };
        for &term in SCALARS {
            if let (Some(left), Some(right)) = (self.scalars.get(term), peer.scalars.get(term))
                && !(left == right || term == "license" && left.eq_ignore_ascii_case(right))
            {
                findings.push(mismatch(term));
            }
        }
        if let (Some(left), Some(right)) = (&self.keywords, &peer.keywords)
            && left.iter().collect::<BTreeSet<_>>() != right.iter().collect::<BTreeSet<_>>()
        {
            findings.push(mismatch("keywords"));
        }
        for &role in ROLES {
            if let (Some(left), Some(right)) = (self.people.get(role), peer.people.get(role))
                && (left.len() != right.len() || !left.iter().zip(right).all(|(a, b)| a.agrees(b)))
            {
                findings.push(mismatch(role));
            }
        }
        findings
    }
}

pub(super) enum Renderer {
    Codemeta3,
    Codemeta4,
}

impl Renderer {
    pub(super) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "codemeta-3.0" => Ok(Self::Codemeta3),
            "codemeta-4.0" => Ok(Self::Codemeta4),
            _ => Err(format!("unsupported managed renderer {value:?}")),
        }
    }

    pub(super) fn requires_migration(&self, bytes: &[u8]) -> bool {
        matches!(self, Self::Codemeta3)
            && text(bytes)
                .ok()
                .and_then(|raw| json_doc(raw).ok())
                .is_some_and(|doc| cm_format(&doc) == Ok("codemeta-4"))
    }

    pub(super) fn render(&self, source: &Metadata) -> Result<Vec<u8>, String> {
        let (context, format) = match self {
            Self::Codemeta3 => (CM3, "codemeta"),
            Self::Codemeta4 => (CM4, "codemeta-4"),
        };
        if !source.scalars.contains_key("name") || !source.people.contains_key("author") {
            return Err("CodeMeta requires a source name and authors".into());
        }
        let mut doc = json!({"@context": context});
        let root = doc.as_object_mut().ok_or("invalid renderer root")?;
        root.insert(
            crosswalk::path(format, "resourceType")?.into(),
            "SoftwareSourceCode".into(),
        );
        for (&term, value) in &source.scalars {
            let slot = crosswalk::path(format, term)?
                .split(" | ")
                .next()
                .ok_or("missing primary scalar slot")?;
            if slot.contains(['.', '[', ']']) {
                return Err(format!("unsupported write slot for {term}"));
            }
            root.insert(slot.into(), value.as_str().into());
        }
        if let Some(keywords) = &source.keywords {
            root.insert(crosswalk::path(format, "keywords")?.into(), json!(keywords));
        }
        for (&role, people) in &source.people {
            let path = crosswalk::path(format, role)?;
            let list = path
                .strip_suffix("[]")
                .ok_or("expected a mapped role list")?;
            let mut rendered = Vec::new();
            for person in people {
                let mut value = Map::new();
                let mut put = |suffix: &str, text: &str| -> Result<(), String> {
                    let slot = crosswalk::path(format, &format!("{role}.{suffix}"))?;
                    let key = slot
                        .strip_prefix(path)
                        .and_then(|rest| rest.strip_prefix('.'))
                        .ok_or("expected a mapped person slot")?;
                    value.insert(key.into(), text.into());
                    Ok(())
                };
                put("resourceType", person.kind.as_deref().unwrap_or("Person"))?;
                for (suffix, text) in [
                    ("givenName", &person.given),
                    ("familyName", &person.family),
                    ("name", &person.name),
                ] {
                    if let Some(text) = text {
                        put(suffix, text)?;
                    }
                }
                if let Some(id) = &person.orcid {
                    let url = if id.contains("://") {
                        id.clone()
                    } else {
                        format!("https://orcid.org/{id}")
                    };
                    put("@id", &url)?;
                }
                rendered.push(value);
            }
            root.insert(list.into(), json!(rendered));
        }
        let mut bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        let verified = read("codemeta.json", &bytes, Some(format), None)?;
        if !source.compare("authority", "output", &verified).is_empty() {
            return Err("rendered output does not agree with the authority".into());
        }
        Ok(bytes)
    }
}
