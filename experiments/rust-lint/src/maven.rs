//! Read static POM fields without loading Maven, parent files, or external entities.

use crate::{Report, crosswalk, unreadable};
use roxmltree::{Document, Node, TextPos};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

const FORMAT: &str = "maven";
const DTD: &str = "Maven POMs must not contain a document type declaration";

#[derive(Default)]
struct Slot {
    many: bool,
    children: BTreeMap<&'static str, Slot>,
}

static SLOTS: LazyLock<Result<Slot, String>> = LazyLock::new(|| {
    let mut root = Slot::default();
    for path in crosswalk::mapped_paths(FORMAT)? {
        for path in path.split(" | ").flat_map(|alt| alt.split(" + ")) {
            let mut slot = &mut root;
            for name in path.split('.') {
                let (name, many) = name
                    .strip_suffix("[]")
                    .map_or((name, false), |key| (key, true));
                if name.is_empty() || name.contains(['[', ']']) {
                    return Err(format!("unsupported Maven mapping path {path:?}"));
                }
                slot = slot.children.entry(name).or_default();
                slot.many = many;
            }
        }
    }
    Ok(root)
});

#[derive(Debug)]
pub(super) struct Error {
    message: String,
    position: Option<TextPos>,
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self {
            message,
            position: None,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

impl Error {
    pub(super) fn report<'a>(self, file: &'a str) -> Report<'a> {
        let mut report = unreadable(file, self.message);
        if let (Some(position), Some(finding)) = (self.position, report.findings.first_mut()) {
            finding.line = Some(position.row as usize);
            finding.column = Some(position.col as usize);
        }
        report
    }
}

fn parse_error(error: roxmltree::Error, text: &str) -> Error {
    use roxmltree::Error::*;

    let position = error.pos();
    let message = match error {
        DtdDetected => return DTD.to_owned().into(),
        NoRootNode | UnclosedRootNode => {
            let row = text.bytes().filter(|byte| *byte == b'\n').count() + 1;
            let col = text.rsplit('\n').next().unwrap_or_default().chars().count() + 1;
            return Error {
                message: "no element found".into(),
                position: Some(TextPos::new(row as u32, col as u32)),
            };
        }
        UnexpectedCloseTag(..) => {
            return Error {
                message: "mismatched tag".into(),
                position: Some(TextPos::new(position.row, position.col + 2)),
            };
        }
        UnknownNamespace(..) => "unbound prefix",
        UnknownEntityReference(..) => "undefined entity",
        DuplicatedAttribute(..) => "duplicate attribute",
        NonXmlChar(..) | InvalidAttributeValue(..) => "not well-formed (invalid token)",
        _ => {
            return Error {
                message: error.to_string(),
                position: Some(position),
            };
        }
    };
    Error {
        message: message.into(),
        position: Some(position),
    }
}

pub(super) fn parse(text: &str) -> Result<Value, Error> {
    project(text).map(|(data, _)| data)
}

pub(super) fn literal(text: &str) -> bool {
    !text.contains("${")
}

pub(super) fn licence(data: &Value, path: &str) -> Result<Option<String>, String> {
    let values = crosswalk::resolve(data, path)?;
    let urls = values.into_iter().filter_map(Value::as_str).filter(|text| {
        literal(text)
            && !text.chars().any(char::is_whitespace)
            && text.split_once("://").is_some_and(|(scheme, rest)| {
                matches!(
                    scheme.to_ascii_lowercase().as_str(),
                    "http" | "https" | "ftp" | "sftp"
                ) && rest
                    .split(['/', '?', '#'])
                    .next()
                    .is_some_and(licence_authority)
            })
    });
    let text = urls
        .filter_map(crate::sync::licence_text)
        .collect::<Vec<_>>()
        .join(" OR ");
    Ok((!text.is_empty()).then_some(text))
}

fn licence_authority(authority: &str) -> bool {
    if !authority.is_ascii()
        && authority
            .chars()
            .filter(|ch| !matches!(ch, '@' | ':' | '#' | '?'))
            .nfkc()
            .any(|ch| matches!(ch, '/' | '?' | '#' | '@' | ':'))
    {
        return false;
    }
    let server = authority.rsplit('@').next().unwrap_or_default();
    let (host, port) = if let Some(server) = server.strip_prefix('[') {
        let Some((address, suffix)) = server.split_once(']') else {
            return false;
        };
        let allowed = if let Some(tail) = address.strip_prefix('v') {
            tail.split_once('.').is_some_and(|(version, endpoint)| {
                !version.is_empty()
                    && version.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && !endpoint.is_empty()
            })
        } else {
            address.parse::<std::net::Ipv6Addr>().is_ok()
        };
        if !allowed {
            return false;
        }
        let Some(port) = (if suffix.is_empty() {
            Some("")
        } else {
            suffix.strip_prefix(':')
        }) else {
            return false;
        };
        (address, port)
    } else {
        let (host, port) = server.split_once(':').unwrap_or((server, ""));
        if host.contains(['[', ']']) {
            return false;
        }
        (host, port)
    };
    !host.is_empty()
        && (port.is_empty()
            || (port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()))
}

pub(super) type Offsets = BTreeMap<Vec<&'static str>, usize>;

pub(super) fn project(text: &str) -> Result<(Value, Offsets), Error> {
    if text.len() > crate::MAX_BYTES {
        return Err("use a metadata file smaller than 1 MB".to_owned().into());
    }
    if text.starts_with('\u{feff}') {
        return Err(
            "starts with a byte order mark: save it as UTF-8 without one"
                .to_owned()
                .into(),
        );
    }
    let xml = Document::parse(text).map_err(|error| parse_error(error, text))?;
    let root = xml.root_element();
    if root.tag_name().name() != "project"
        || !matches!(
            root.tag_name().namespace(),
            None | Some("http://maven.apache.org/POM/4.0.0" | "http://maven.apache.org/POM/4.1.0")
        )
    {
        return Err("expected a Maven project element".to_owned().into());
    }
    let mut offsets = Offsets::new();
    let slots = SLOTS.as_ref().map_err(Clone::clone)?;
    let data = read(root, slots, &mut Vec::new(), &mut offsets);
    for term in ["author.givenName", "contributor.givenName"] {
        if crosswalk::resolve(&data, crosswalk::path(FORMAT, term)?)?
            .into_iter()
            .filter_map(Value::as_str)
            .any(|name| {
                name.chars()
                    .any(|ch| ch.is_control() && !ch.is_whitespace())
            })
        {
            return Err("Maven person name contains a control character"
                .to_owned()
                .into());
        }
    }
    Ok((data, offsets))
}

fn read(
    node: Node<'_, '_>,
    slot: &Slot,
    path: &mut Vec<&'static str>,
    offsets: &mut Offsets,
) -> Value {
    if slot.children.is_empty() {
        let text: String = node
            .children()
            .take_while(|child| !child.is_element())
            .filter(|child| child.is_text())
            .filter_map(|child| child.text())
            .collect();
        return Value::String(text.trim().to_owned());
    }
    let mut data = Map::new();
    for element in node.children().filter(Node::is_element) {
        if element.tag_name().namespace() != node.tag_name().namespace() {
            continue;
        }
        let Some((&name, slot)) = slot.children.get_key_value(element.tag_name().name()) else {
            continue;
        };
        path.push(name);
        offsets.entry(path.clone()).or_insert(element.range().start);
        if slot.many {
            let entry = data.entry(name).or_insert_with(|| Value::Array(Vec::new()));
            if let Some(items) = entry.as_array_mut() {
                items.push(read(element, slot, path, offsets));
            }
        } else if !data.contains_key(name) {
            data.insert(name.into(), read(element, slot, path, offsets));
        }
        path.pop();
    }
    Value::Object(data)
}
