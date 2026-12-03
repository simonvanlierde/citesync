//! Read the mapped scalar fields without reconstructing the extension manifest.

use crate::{Report, cff_lint, crosswalk, unreadable};
use serde_json::{Map, Value};
use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use yaml_edit::validator::{Validator, ValidatorConfig};
use yaml_edit::{AnchorRegistry, AsYaml, Document, Mapping, Sequence, SyntaxKind, YamlNode};

const FORMAT: &str = "quarto";
type Positions = HashMap<&'static str, (usize, usize)>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn edit_version(text: &str, key: &str, old: &str, desired: &str) -> Option<String> {
    let value = crate::versions::encode_semver(desired).ok()?;
    let (bom, body) = text
        .strip_prefix('\u{feff}')
        .map_or(("", text), |body| ("\u{feff}", body));
    let crlf = body.contains("\r\n");
    // The Python writer normalizes mixed line endings and adds a missing final newline.
    if !body.ends_with('\n')
        || body.matches('\r').count() != body.matches("\r\n").count()
        || (crlf && body.matches('\n').count() != body.matches("\r\n").count())
    {
        return None;
    }
    let lf = cff_lint::normal_yaml(body);
    let doc = crate::writer::parse_cff(&lf).ok()?;
    let node = doc.get(key)?;
    let scalar = node.as_scalar()?;
    let raw = scalar.value();
    let raw = raw.trim_end_matches([' ', '\t']);
    let start = scalar.byte_range().start as usize;
    let prefix = lf.get(..start)?.rsplit('\n').next()?;
    if prefix.strip_suffix(": ") != Some(key)
        || crate::versions::encode_semver(old).ok().as_deref() != Some(old)
        || ![old, &format!("'{old}'"), &format!("\"{old}\"")].contains(&raw)
    {
        return None;
    }
    let edited =
        crate::writer::splice_cff_scalar(&lf, &[crate::writer::CffStep::Key(key)], &value).ok()?;
    let edited = if crlf {
        edited.replace('\n', "\r\n")
    } else {
        edited
    };
    Some(format!("{bom}{edited}"))
}

pub(crate) fn parse<'a>(file: &'a str, text: &str) -> Result<Value, Report<'a>> {
    read(file, text).map(|(value, _)| value)
}

pub(crate) fn read<'a>(file: &'a str, text: &str) -> Result<(Value, Positions), Report<'a>> {
    let text = cff_lint::normal_yaml(text);
    // CiteSync keys compare by string spelling, not YAML's inferred numeric or boolean type.
    let validator = Validator::with_config(ValidatorConfig {
        check_duplicate_keys: false,
        ..ValidatorConfig::default()
    });
    let doc = cff_lint::parse_mapping(file, &text, false, &validator)?;
    let mapping = doc
        .as_mapping()
        .ok_or_else(|| unreadable(file, "the top level is not a mapping"))?;
    let anchors = Anchors {
        doc: &doc,
        registry: OnceCell::new(),
    };
    validate_keys(file, &text, mapping.clone(), &anchors)?;
    let mut output = Map::new();
    let mut positions = HashMap::new();
    for term in ["name", "version", "author"] {
        let path = crosswalk::path(FORMAT, term).map_err(|error| unreadable(file, error))?;
        let Some((key, node)) = mapping.iter().find_map(|(key, value)| {
            let key = anchors.resolve(key)?;
            (scalar(&key, true).as_deref() == Some(path)).then_some((key, value))
        }) else {
            continue;
        };
        let point = yaml_edit::byte_offset_to_line_column(&text, original_start(&key));
        positions.insert(term, (point.line, point.column));
        let Some(node) = anchors.resolve(node) else {
            return Err(unreadable(file, "cannot resolve the mapped YAML value"));
        };
        if term == "author" && sequence(&node).is_some() {
            return Err(unreadable(
                file,
                "unexpected shape (author holds a list, but this file takes one author)",
            ));
        }
        if let Some(value) = scalar(&node, false) {
            output.insert(path.to_owned(), Value::String(value));
        }
    }
    Ok((Value::Object(output), positions))
}

struct Anchors<'a> {
    doc: &'a Document,
    registry: OnceCell<AnchorRegistry>,
}

impl Anchors<'_> {
    fn resolve(&self, node: YamlNode) -> Option<YamlNode> {
        if let YamlNode::Alias(alias) = &node {
            self.registry
                .get_or_init(|| AnchorRegistry::from_document(self.doc))
                .resolve_alias(alias)
                .ok()
        } else {
            Some(node)
        }
    }
}

fn original_start(node: &YamlNode) -> usize {
    let start = node.byte_range().start as usize;
    node.as_node()
        .and_then(|node| node.parent())
        .filter(|parent| matches!(parent.kind(), SyntaxKind::KEY | SyntaxKind::VALUE))
        .and_then(|wrapper| {
            wrapper
                .children_with_tokens()
                .filter_map(|item| item.into_token())
                .find(|token| matches!(token.kind(), SyntaxKind::ANCHOR | SyntaxKind::TAG))
        })
        .map_or(start, |marker| {
            start.min(marker.text_range().start().into())
        })
}

pub(crate) fn parse_values(text: &str) -> Result<Value, String> {
    parse("", text).map_err(|report| {
        report.findings.into_iter().next().map_or_else(
            || "cannot read Quarto metadata".into(),
            |finding| finding.message,
        )
    })
}

pub(crate) fn lint<'a>(file: &'a str, text: &str) -> Report<'a> {
    parse(file, text).err().unwrap_or_else(|| Report {
        file,
        findings: vec![],
    })
}

fn scalar(node: &YamlNode, key: bool) -> Option<String> {
    match node {
        YamlNode::Scalar(value) if key || !value.is_null() => Some(value.as_string()),
        YamlNode::TaggedNode(value) if key || value.resolved_tag().as_deref() != Some("!!null") => {
            value.as_string()
        }
        _ => None,
    }
}

fn sequence(node: &YamlNode) -> Option<Sequence> {
    match node {
        YamlNode::Sequence(values) => Some(values.clone()),
        YamlNode::TaggedNode(tagged) => tagged.as_sequence(),
        _ => None,
    }
}

#[derive(Eq, Hash, PartialEq)]
enum Key {
    Scalar(String),
    Sequence(Vec<Option<String>>),
}

fn hashable_key(node: &YamlNode, anchors: &Anchors<'_>) -> Option<Key> {
    if let Some(text) = scalar(node, true) {
        return Some(Key::Scalar(text));
    }
    let parts = sequence(node)?
        .values()
        .map(|part| match anchors.resolve(part)? {
            node @ YamlNode::Scalar(_) => Some(scalar(&node, false)),
            ref node @ YamlNode::TaggedNode(ref tagged) if tagged.value().is_some() => {
                Some(scalar(node, false))
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Key::Sequence(parts))
}

fn validate_keys<'a>(
    file: &'a str,
    text: &str,
    root: Mapping,
    anchors: &Anchors<'_>,
) -> Result<(), Report<'a>> {
    let mut pending = VecDeque::from([YamlNode::Mapping(root)]);
    while let Some(node) = pending.pop_front() {
        let map = match &node {
            YamlNode::Mapping(map) => Some(map.clone()),
            YamlNode::TaggedNode(tagged) => tagged.as_mapping(),
            _ => None,
        };
        if let Some(map) = map {
            let mut keys = HashMap::new();
            for (key, value) in map.iter() {
                let key = anchors
                    .resolve(key)
                    .ok_or_else(|| unreadable(file, "cannot resolve the YAML key"))?;
                let located = |message| {
                    let point = yaml_edit::byte_offset_to_line_column(text, original_start(&key));
                    cff_lint::located(file, message, point.line, point.column)
                };
                let identity = hashable_key(&key, anchors)
                    .ok_or_else(|| located("found unhashable key".into()))?;
                if let Some(original) = keys.get(&identity) {
                    let display = |node: &YamlNode| {
                        scalar(node, false).unwrap_or_else(|| cff_lint::repr(node, 0))
                    };
                    return Err(located(format!(
                        "found duplicate key \"{}\" with value \"{}\" (original value: \"{}\")",
                        display(&key),
                        display(&value),
                        display(original),
                    )));
                }
                keys.insert(identity, value.clone());
                pending.push_back(value);
            }
        }
        if let Some(sequence) = sequence(&node) {
            pending.extend(sequence.values());
        }
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn edits_only_the_existing_version_token() -> Result<(), String> {
        let key = crosswalk::path(FORMAT, "version")?;
        for newline in ["\n", "\r\n"] {
            for quote in ["", "'", "\""] {
                let old = format!(
                    "\u{feff}# Release{newline}{key}: {quote}2.0.0{quote}  # Kept{newline}"
                );
                let new = old.replace("2.0.0", "1.2.3-rc.1");
                assert_eq!(edit_version(&old, key, "2.0.0", "1.2.3rc1"), Some(new));
            }
        }
        Ok(())
    }

    #[test]
    fn refuses_versions_outside_the_safe_scalar_layout() -> Result<(), String> {
        let key = crosswalk::path(FORMAT, "version")?;
        for (text, old, desired) in [
            (format!("{key}: &release 2.0.0\n"), "2.0.0", "1.2.3"),
            (format!("{key}:  2.0.0\n"), "2.0.0", "1.2.3"),
            (format!("{key}: 2.0.0"), "2.0.0", "1.2.3"),
            (format!("{key}: 2.0.0\r\n# Mixed end\n"), "2.0.0", "1.2.3"),
            (format!("{key}: 2.0.0\r# Bare return\n"), "2.0.0", "1.2.3"),
            (format!("{key}: v2.0.0\n"), "v2.0.0", "1.2.3"),
            (format!("{key}: \"\\x32.0.0\"\n"), "2.0.0", "1.2.3"),
            (format!("{key}: 2.0.0\n"), "2.0.0", "1.2.3.post0"),
        ] {
            assert_eq!(edit_version(&text, key, old, desired), None, "{text:?}");
        }
        Ok(())
    }
}
