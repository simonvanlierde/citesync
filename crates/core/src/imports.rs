//! Read R, Maven, Julia, Composer and Quarto package files into the shape their mapping rows name,
//! never running package code. The rows say where a term sits; this module converts syntax and
//! values, so that the shared reader takes them as they are.

use crate::crosswalk;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// Package files a project reads only when one is named as the source, as 0.10.0 did.
pub(super) const NAMED_ONLY: &[&str] = &[
    "DESCRIPTION",
    "Project.toml",
    "JuliaProject.toml",
    "composer.json",
    "pom.xml",
];

/// Why a value was left out of the import, by the term it would have filled.
type Notes = Vec<(&'static str, &'static str)>;

/// The values an R DESCRIPTION holds that a citation can't use, for lint to report.
pub(super) fn omitted(text: &str) -> Notes {
    dcf_record(text).map_or_else(|_| Vec::new(), |(_, notes)| notes)
}

pub(super) fn r_description(text: &str) -> Result<Value, String> {
    dcf_record(text).map(|(record, _)| record)
}

static R_PACKAGE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9.]*[A-Za-z0-9]$").ok());
static R_FIELD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z][A-Za-z0-9@.-]*):\s*(.*)$").ok());
static R_GNU: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^(A?GPL|LGPL)(?:\s*\(\s*(>=|==)\s*(\d+(?:\.\d+)?)\s*\)|-(\d+(?:\.\d+)?))$").ok()
});

fn dcf(text: &str) -> Result<Map<String, Value>, String> {
    let field = R_FIELD.as_ref().ok_or("invalid field pattern")?;
    let mut fields = Map::new();
    let mut key = String::new();
    let mut ended = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            ended = !fields.is_empty();
        } else if ended {
            return Err("DESCRIPTION must contain a single DCF record".into());
        } else if line.starts_with(char::is_whitespace) {
            let Some(Value::String(value)) = fields.get_mut(&key) else {
                return Err("DESCRIPTION continuation has no field".into());
            };
            value.push(' ');
            value.push_str(line.trim());
        } else {
            let found = field
                .captures(line)
                .filter(|found| !fields.contains_key(&found[1]))
                .ok_or("DESCRIPTION needs unique Field: value lines")?;
            key = found[1].to_owned();
            fields.insert(key.clone(), found[2].trim().into());
        }
    }
    Ok(fields)
}

fn dcf_record(text: &str) -> Result<(Value, Notes), String> {
    let mut fields = dcf(text)?;
    let mut notes = Notes::new();
    let get = |fields: &Map<String, Value>, key: &str| {
        fields
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let encoding = get(&fields, "Encoding").to_ascii_lowercase();
    if !matches!(encoding.as_str(), "" | "utf-8" | "utf8" | "ascii") {
        return Err("save DESCRIPTION as UTF-8 and update Encoding".into());
    }
    let package = get(&fields, "Package");
    if !R_PACKAGE
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(&package))
    {
        return Err("DESCRIPTION needs a valid Package field".into());
    }
    // The name row's comment: R's citation tools write `Package: Title`.
    let title = get(&fields, "Title");
    if !title.is_empty() {
        fields.insert("Package".into(), format!("{package}: {title}").into());
    }
    let date = get(&fields, "Date");
    if !date.is_empty() && !iso_date(&date) {
        fields.remove("Date");
        notes.push((
            "datePublished",
            "Use an ISO date (YYYY-MM-DD); the R Date value was omitted.",
        ));
    }
    if fields.contains_key("Authors@R") {
        let call = Parser::parse(&get(&fields, "Authors@R"))?;
        let people = r_people(&call, &mut notes)?;
        fields.insert("Authors@R".into(), people.into());
    } else if fields.contains_key("Author") || fields.contains_key("Maintainer") {
        notes.push((
            "author",
            "Author and Maintainer prose is not parsed; supply literal Authors@R with explicit roles.",
        ));
    }
    let licence = get(&fields, "License");
    fields.remove("License");
    if !licence.is_empty() {
        if let Some(expression) = r_licence(&licence) {
            fields.insert("License".into(), expression.into());
        } else {
            notes.push((
                "license",
                "The licence needs review: use an explicit SPDX expression; external licence files are not read.",
            ));
        }
    }
    let urls = get(&fields, "URL");
    let repository = code_host_link(&format!("{urls} {}", get(&fields, "BugReports")));
    fields.remove("URL");
    fields.remove("BugReports");
    if let Some(repository) = repository {
        fields.insert("URL".into(), repository.into());
    } else if !urls.is_empty() {
        notes.push((
            "codeRepository",
            "URL holds no repository on a known code host; review the repository field.",
        ));
    }
    Ok((Value::Object(fields), notes))
}

fn iso_date(value: &str) -> bool {
    value.len() == 10 && crate::citation_export::date_parts(value).is_some_and(|d| d.len() == 3)
}

/// The first link to a repository on a code host, with a bug tracker's `/issues` cut off.
fn code_host_link(links: &str) -> Option<String> {
    links
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .find_map(|link| {
            let rest = link
                .strip_prefix("https://")
                .or_else(|| link.strip_prefix("http://"))?;
            let (host, full) = rest.split_once('/')?;
            if !matches!(
                host,
                "github.com"
                    | "gitlab.com"
                    | "codeberg.org"
                    | "bitbucket.org"
                    | "r-forge.r-project.org"
            ) {
                return None;
            }
            let path = full.split(['?', '#']).next()?.trim_end_matches('/');
            let cut = path
                .strip_suffix("/-/issues")
                .or_else(|| path.strip_suffix("/issues"))
                .unwrap_or(path);
            cut.contains('/')
                .then(|| link[..link.len() - full.len() + cut.len()].to_owned())
        })
}

/// An R `License` field as an SPDX expression, or `None` when a part is not an SPDX licence.
fn r_licence(value: &str) -> Option<String> {
    let parts: Option<Vec<_>> = value
        .split('|')
        .map(|part| {
            let part = match part.trim() {
                "BSD_2_clause" => "BSD-2-Clause".to_owned(),
                "BSD_3_clause" => "BSD-3-Clause".to_owned(),
                other => R_GNU.as_ref()?.captures(other).map_or_else(
                    || other.to_owned(),
                    |found| {
                        let mut version = found
                            .get(3)
                            .or_else(|| found.get(4))
                            .map_or("", |v| v.as_str())
                            .to_owned();
                        if !version.contains('.') {
                            version.push_str(".0");
                        }
                        let later = found.get(2).is_some_and(|op| op.as_str() == ">=");
                        let suffix = if later { "or-later" } else { "only" };
                        format!("{}-{version}-{suffix}", &found[1])
                    },
                ),
            };
            spdx_id(&part)
        })
        .collect();
    parts.map(|parts| parts.join(" OR "))
}

fn spdx_id(text: &str) -> Option<&'static str> {
    spdx::identifiers::LICENSES
        .iter()
        .find(|id| id.name.eq_ignore_ascii_case(text))
        .map(|id| id.name)
}

/// A literal R value: a string, `NULL`, or a `person()` or `c()` call. Nothing is evaluated.
enum R {
    Text(String),
    Null,
    Call(bool, Vec<(Option<String>, R)>),
}

const R_GRAMMAR: &str = "Authors@R supports only bounded, literal person() and c() calls";

struct Parser<'a>(&'a str);

impl<'a> Parser<'a> {
    fn parse(text: &'a str) -> Result<R, String> {
        let mut parser = Parser(text);
        let result = parser.value(0)?;
        if !parser.0.trim().is_empty() || !matches!(result, R::Call(..)) {
            return Err(R_GRAMMAR.into());
        }
        Ok(result)
    }

    fn eat(&mut self, token: char) -> bool {
        let rest = self.0.trim_start().strip_prefix(token);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn word(&mut self) -> &'a str {
        let text = self.0.trim_start();
        let end = text
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'))
            .unwrap_or(text.len());
        let (word, rest) = text.split_at(end);
        self.0 = rest;
        word
    }

    fn string(&mut self, quote: char) -> Result<String, String> {
        let mut result = String::new();
        let mut chars = self.0.chars();
        while let Some(ch) = chars.next() {
            if ch == quote {
                self.0 = chars.as_str();
                return Ok(result);
            }
            result.push(match ch {
                '\\' => match chars.next().ok_or(R_GRAMMAR)? {
                    'n' => '\n',
                    't' => '\t',
                    'u' => {
                        let braced = chars.as_str().starts_with('{');
                        if braced {
                            chars.next();
                        }
                        let hex: String = if braced {
                            chars.by_ref().take_while(|ch| *ch != '}').collect()
                        } else {
                            chars.by_ref().take(4).collect()
                        };
                        u32::from_str_radix(&hex, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .ok_or(R_GRAMMAR)?
                    }
                    other @ ('\\' | '"' | '\'') => other,
                    _ => return Err(R_GRAMMAR.into()),
                },
                other => other,
            });
        }
        Err(R_GRAMMAR.into())
    }

    fn value(&mut self, depth: usize) -> Result<R, String> {
        if depth > 16 {
            return Err(R_GRAMMAR.into());
        }
        for quote in ['"', '\''] {
            if self.eat(quote) {
                return self.string(quote).map(R::Text);
            }
        }
        let name = self.word();
        if name == "NULL" {
            return Ok(R::Null);
        }
        if !matches!(name, "person" | "c") || !self.eat('(') {
            return Err(R_GRAMMAR.into());
        }
        let mut arguments = Vec::new();
        while !self.eat(')') {
            let start = self.0;
            let word = self.word();
            let key = (!word.is_empty() && self.eat('=')).then(|| word.to_owned());
            if key.is_none() {
                self.0 = start;
            }
            arguments.push((key, self.value(depth + 1)?));
            if !self.eat(',') {
                if !self.eat(')') {
                    return Err(R_GRAMMAR.into());
                }
                break;
            }
        }
        Ok(R::Call(name == "person", arguments))
    }
}

fn r_strings(value: Option<&R>) -> Result<Vec<String>, String> {
    let wrong = || "Authors@R person fields must be strings, c(strings), or NULL".to_owned();
    Ok(match value {
        None | Some(R::Null) => Vec::new(),
        Some(R::Text(text)) => Some(text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .into_iter()
            .collect(),
        Some(R::Call(false, items)) => {
            let mut all = Vec::new();
            for (key, item) in items {
                if key.is_some() {
                    return Err(wrong());
                }
                all.extend(r_strings(Some(item))?);
            }
            all
        }
        Some(R::Call(true, _)) => return Err(wrong()),
    })
}

fn r_people(call: &R, notes: &mut Notes) -> Result<Vec<Value>, String> {
    let R::Call(is_person, arguments) = call else {
        return Err("Authors@R c() must contain literal person() calls".into());
    };
    if !is_person {
        let mut people = Vec::new();
        for (key, child) in arguments {
            if key.is_some() {
                return Err("Authors@R c() must contain literal person() calls".into());
            }
            people.extend(r_people(child, notes)?);
        }
        return Ok(people);
    }
    let mut fields = std::collections::HashMap::new();
    let mut positional = ["given", "family"].into_iter();
    for (key, value) in arguments {
        let key = key
            .as_deref()
            .or_else(|| positional.next())
            .unwrap_or_default();
        if !matches!(key, "given" | "family" | "email" | "role" | "comment")
            || fields.insert(key, value).is_some()
        {
            return Err("Authors@R needs unique named person fields after given and family".into());
        }
    }
    let part = |key| r_strings(fields.get(key).copied()).map(|words| words.join(" "));
    let (given, family) = (part("given")?, part("family")?);
    if given.is_empty() && family.is_empty() {
        return Err("Authors@R person needs a name".into());
    }
    let mut person = Map::new();
    for (key, value) in [("given", given), ("family", family)] {
        if !value.is_empty() {
            person.insert(key.into(), value.into());
        }
    }
    match fields.get("comment") {
        Some(R::Call(false, items)) => {
            let mut comment = Map::new();
            for (key, value) in items {
                let (Some(key), R::Text(value)) = (key, value) else {
                    return Err("Authors@R comment supports c(ORCID = \"...\")".into());
                };
                if comment.insert(key.clone(), value.as_str().into()).is_some() {
                    return Err("Authors@R repeats a comment name".into());
                }
            }
            person.insert("comment".into(), comment.into());
        }
        other => {
            r_strings(other.copied())?;
        }
    }
    r_strings(fields.get("email").copied())?;
    let mut roles = r_strings(fields.get("role").copied())?;
    if roles.iter().any(|role| role == "aut") {
        // An author who also contributed is one author, not a contributor too.
        roles.retain(|role| role != "ctb");
    } else if !roles.iter().any(|role| role == "ctb") {
        notes.push((
            "author",
            "A person without the R aut or ctb role was omitted; maintainer status alone is not authorship.",
        ));
    }
    person.insert("role".into(), json!(roles));
    Ok(vec![person.into()])
}

/// The elements the Maven rows name, as JSON. A step the rows write as `key[]` is a list.
/// DOCTYPE declarations, and so custom entities, are refused.
pub(super) fn maven(text: &str) -> Result<Value, String> {
    let document = roxmltree::Document::parse(text).map_err(|error| match error {
        roxmltree::Error::DtdDetected => {
            "Maven POMs must not contain a document type declaration".to_owned()
        }
        error => error.to_string(),
    })?;
    let root = document.root_element();
    if root.tag_name().name() != "project"
        || !matches!(
            root.tag_name().namespace(),
            None | Some("http://maven.apache.org/POM/4.0.0" | "http://maven.apache.org/POM/4.1.0")
        )
    {
        return Err("expected a Maven project element".into());
    }
    let mut paths = Vec::new();
    for term in [
        "name",
        "version",
        "description",
        "license",
        "codeRepository",
        "author",
        "contributor",
    ] {
        if let Some(path) = crosswalk::slot("maven", term)? {
            paths.extend(path.split(" | ").map(|path| path.split('.').collect()));
        }
    }
    let mut doc = element(root, &paths);
    // A version of `${revision}` is not the parent's version: an interpolated value takes its
    // row's fallbacks with it. citesync does not do Maven's model interpolation.
    for term in ["name", "version"] {
        if let Some(path) = crosswalk::slot("maven", term)? {
            let held = crosswalk::resolve(&doc, path)?;
            if held.first().is_some_and(|value| interpolated(value)) {
                for alternative in path.split(" | ") {
                    let key = alternative.split('.').next().unwrap_or(alternative);
                    if let Some(map) = doc.as_object_mut() {
                        map.remove(key);
                    }
                }
            }
        }
    }
    drop_interpolated(&mut doc);
    if let Some(list) = slot_mut(&mut doc, "maven", "license")? {
        let ids: Vec<Value> = list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(maven_licence)
            .map(Value::from)
            .collect();
        // One entry holding every id: the shared reader joins a list as alternatives.
        *list = json!([ids]);
    }
    Ok(doc)
}

fn interpolated(value: &Value) -> bool {
    value.as_str().is_some_and(|text| text.contains("${"))
}

fn drop_interpolated(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, value| !interpolated(value));
            map.values_mut().for_each(drop_interpolated);
        }
        Value::Array(items) => {
            items.retain(|value| !interpolated(value));
            items.iter_mut().for_each(drop_interpolated);
        }
        _ => (),
    }
}

/// The value at a row's path of plain keys, a trailing `[]` aside.
fn slot_mut<'a>(
    doc: &'a mut Value,
    format: &str,
    term: &str,
) -> Result<Option<&'a mut Value>, String> {
    Ok(crosswalk::slot(format, term)?.and_then(|path| {
        path.trim_end_matches("[]")
            .split('.')
            .try_fold(doc, |node, key| node.get_mut(key))
    }))
}

/// Composer writes licence ids, `or` and `and` in either case, and a UTC time may follow the release date.
pub(super) fn composer(mut doc: Value) -> Result<Value, String> {
    if let Some(Value::String(licence)) = slot_mut(&mut doc, "composer", "license")? {
        *licence = licence
            .split(' ')
            .map(|word| {
                let id = word.trim_matches(['(', ')']);
                match id.to_ascii_lowercase().as_str() {
                    "or" | "and" => word.to_ascii_uppercase(),
                    _ => spdx_id(id).map_or_else(|| word.into(), |known| word.replace(id, known)),
                }
            })
            .collect::<Vec<String>>()
            .join(" ");
    }
    if let Some(Value::String(time)) = slot_mut(&mut doc, "composer", "datePublished")?
        && let Some(date) = time.split([' ', 'T']).next()
    {
        *time = date.to_owned();
    }
    Ok(doc)
}

/// `_extension.yml` takes one author string.
pub(super) fn quarto(mut doc: Value) -> Result<Value, String> {
    match slot_mut(&mut doc, "quarto", "author")? {
        None | Some(Value::Null | Value::String(_)) => Ok(doc),
        Some(_) => Err("author: expected one name".into()),
    }
}

fn element(node: roxmltree::Node<'_, '_>, paths: &[Vec<&str>]) -> Value {
    let namespace = node.tag_name().namespace();
    let leaf = |node: roxmltree::Node<'_, '_>| -> Value {
        let text: String = node
            .children()
            .filter(roxmltree::Node::is_text)
            .filter_map(|child| child.text())
            .collect();
        text.trim().into()
    };
    let mut result = Map::new();
    for path in paths {
        let Some((step, _)) = path.split_first() else {
            continue;
        };
        let (key, many) = step
            .strip_suffix("[]")
            .map_or((*step, false), |key| (key, true));
        if result.contains_key(key) {
            continue;
        }
        let rest: Vec<Vec<&str>> = paths
            .iter()
            .filter(|path| path.first() == Some(step))
            .map(|path| path[1..].to_vec())
            .filter(|rest| !rest.is_empty())
            .collect();
        let children = node.children().filter(|child| {
            child.is_element()
                && child.tag_name().namespace() == namespace
                && child.tag_name().name() == key
        });
        let mut values = children.map(|child| {
            if !rest.is_empty() {
                element(child, &rest)
            } else if child.children().any(|node| node.is_element()) {
                // A whole entry, such as a licence: its own children by name.
                let namespace = child.tag_name().namespace();
                Value::Object(
                    child
                        .children()
                        .filter(|node| {
                            node.is_element() && node.tag_name().namespace() == namespace
                        })
                        .map(|node| (node.tag_name().name().to_owned(), leaf(node)))
                        .collect(),
                )
            } else {
                leaf(child)
            }
        });
        if many {
            let values: Vec<_> = values.collect();
            if !values.is_empty() {
                result.insert(key.into(), values.into());
            }
        } else if let Some(value) = values.next() {
            result.insert(key.into(), value);
        }
    }
    Value::Object(result)
}

/// A licence entry's SPDX id from its `name`, else its `url`, as the Maven licence row says.
fn maven_licence(entry: &Value) -> Option<&str> {
    let text = |key| entry.get(key).and_then(Value::as_str);
    text("name").and_then(spdx_id).or_else(|| {
        text("url").filter(|url| {
            url.split_once("://").is_some_and(|(scheme, rest)| {
                ["http", "https", "ftp", "sftp"]
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known))
                    && !rest.is_empty()
                    && !rest.starts_with('/')
                    && !url.contains("${")
                    && !url.contains(char::is_whitespace)
            })
        })
    })
}

/// Refuse the shapes of a Julia `authors` list that no row can read a person from, and cut the
/// email off a `Name <email>` entry.
pub(super) fn julia(mut doc: Value) -> Result<Value, String> {
    let Some(authors) = doc.get_mut("authors") else {
        return Ok(doc);
    };
    for author in authors
        .as_array_mut()
        .ok_or("authors must be an array of names or CFF person/entity tables")?
    {
        let held = |key| {
            author
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|value| !value.trim().is_empty())
        };
        let (name, given, family) = (held("name"), held("given-names"), held("family-names"));
        match author {
            Value::String(text) => {
                let name = text.split('<').next().unwrap_or_default().trim().to_owned();
                if name.is_empty() {
                    return Err("author needs a name".into());
                }
                *text = name;
            }
            Value::Object(_) if name && (given || family) => {
                return Err("author must be a CFF person or entity, not both".into());
            }
            Value::Object(_) if name || given || family => (),
            _ => return Err("author needs a name".into()),
        }
    }
    Ok(doc)
}
