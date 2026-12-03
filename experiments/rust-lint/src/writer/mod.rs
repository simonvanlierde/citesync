mod cff;
pub(crate) use cff::{CffListItem, edit_cff_keywords, edit_cff_sequence, parse_one as parse_cff};
pub use cff::{CffSpliceError, CffStep, reorder_cff_sequence, splice_cff_scalar};

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, ser};
use std::fmt;
use std::io::{self, Write};
use std::ops::Range;

/// The source or replacement cannot be edited without losing information.
#[derive(Debug)]
pub enum SpliceError {
    Json(serde_json::Error),
    AmbiguousObject,
    IntegerOutOfRange,
    DepthLimit,
    InvalidSpan,
}

impl fmt::Display for SpliceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(out, "invalid JSON: {err}"),
            Self::AmbiguousObject => out.write_str("the edit would overwrite a duplicate JSON key"),
            Self::IntegerOutOfRange => {
                out.write_str("JSON integer is outside the exact integer range")
            }
            Self::DepthLimit => out.write_str("JSON nests too deeply"),
            Self::InvalidSpan => out.write_str("cannot locate the JSON value to edit"),
        }
    }
}

impl std::error::Error for SpliceError {}

impl From<serde_json::Error> for SpliceError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

/// Apply a semantic replacement to existing JSON, keeping the bytes outside edited values.
pub fn splice_json(text: &str, new: &Value) -> Result<String, SpliceError> {
    let old: Value = serde_json::from_str(text)?;
    check_depth(new, 0)?;
    let document = Cursor {
        text,
        offset: 0,
        exact_integers: true,
    }
    .node()?;
    let indent = text.split('\n').skip(1).find_map(|line| {
        let rest = line.trim_start_matches([' ', '\t']);
        if rest.len() < line.len() && !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            line.get(..line.len() - rest.len())
        } else {
            None
        }
    });
    let newline = if text.matches("\r\n").count() > text.matches('\n').count() / 2 {
        "\r\n"
    } else {
        "\n"
    };
    let mut edits = Vec::new();
    Planner {
        text,
        indent: indent.unwrap_or("  "),
        newline,
        edits: &mut edits,
    }
    .plan(&document, &old, new, true)?;

    let mut result = String::with_capacity(text.len());
    let mut offset = 0;
    for (range, replacement) in edits {
        result.push_str(
            text.get(offset..range.start)
                .ok_or(SpliceError::InvalidSpan)?,
        );
        result.push_str(&replacement);
        offset = range.end;
    }
    result.push_str(text.get(offset..).ok_or(SpliceError::InvalidSpan)?);
    Ok(result)
}

fn check_depth(value: &Value, depth: usize) -> Result<(), SpliceError> {
    match value {
        Value::Array(children) if depth < 127 => children
            .iter()
            .try_for_each(|child| check_depth(child, depth + 1)),
        Value::Object(children) if depth < 127 => children
            .values()
            .try_for_each(|child| check_depth(child, depth + 1)),
        Value::Array(_) | Value::Object(_) => Err(SpliceError::DepthLimit),
        _ => Ok(()),
    }
}

#[derive(Default)]
enum Children {
    #[default]
    Scalar,
    Array(Vec<Node>),
    Object(IndexMap<String, Node>),
}

struct Node {
    span: Range<usize>,
    #[cfg(not(target_arch = "wasm32"))]
    key_offset: usize,
    children: Children,
    duplicate: bool,
}

impl Node {
    fn contains_duplicate(&self) -> bool {
        self.duplicate
            || match &self.children {
                Children::Scalar => false,
                Children::Array(values) => values.iter().any(Node::contains_duplicate),
                Children::Object(values) => values.values().any(Node::contains_duplicate),
            }
    }
}

struct Cursor<'a> {
    text: &'a str,
    offset: usize,
    exact_integers: bool,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct JsonKeyOffsets(Node);

#[cfg(not(target_arch = "wasm32"))]
impl JsonKeyOffsets {
    pub(super) fn get_path(&self, path: &[&str]) -> Option<&usize> {
        let mut node = &self.0;
        for key in path {
            let Children::Object(children) = &node.children else {
                return None;
            };
            node = children.get(*key)?;
        }
        (!path.is_empty()).then_some(&node.key_offset)
    }
}

/// Opening-quote byte offsets for decoded keys reached through JSON objects only.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn json_key_offsets(text: &str) -> Option<JsonKeyOffsets> {
    if !serde_json::from_str::<Value>(text).ok()?.is_object() {
        return None;
    }
    let root = Cursor {
        text,
        offset: 0,
        // Reading key positions never re-encodes a value.
        exact_integers: false,
    }
    .node()
    .ok()?;
    Some(JsonKeyOffsets(root))
}

// serde_json already checked grammar, encoding and nesting depth. The cursor only locates values.
impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.offset).copied()
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.offset += 1;
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.offset += usize::from(found);
        found
    }

    fn string(&mut self) -> Result<Range<usize>, SpliceError> {
        let first = self.offset;
        if !self.take(b'"') {
            return Err(SpliceError::InvalidSpan);
        }
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.offset += 1;
                    return Ok(first..self.offset);
                }
                Some(b'\\') => self.offset += 2,
                Some(_) => self.offset += 1,
                None => return Err(SpliceError::InvalidSpan),
            }
        }
    }

    fn node(&mut self) -> Result<Node, SpliceError> {
        self.whitespace();
        let start = self.offset;
        let children = match self.peek() {
            Some(b'{') => {
                self.offset += 1;
                self.whitespace();
                let mut children = IndexMap::new();
                if !self.take(b'}') {
                    loop {
                        self.whitespace();
                        let name = self.string()?;
                        #[cfg(not(target_arch = "wasm32"))]
                        let key_start = name.start;
                        let key: String = serde_json::from_str(&self.text[name])?;
                        self.whitespace();
                        if !self.take(b':') {
                            return Err(SpliceError::InvalidSpan);
                        }
                        let mut child = self.node()?;
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            child.key_offset = key_start;
                        }
                        child.duplicate = children.contains_key(&key);
                        children.insert(key, child);
                        self.whitespace();
                        if self.take(b'}') {
                            break;
                        }
                        if !self.take(b',') {
                            return Err(SpliceError::InvalidSpan);
                        }
                    }
                }
                Children::Object(children)
            }
            Some(b'[') => {
                self.offset += 1;
                self.whitespace();
                let mut children = Vec::new();
                if !self.take(b']') {
                    loop {
                        children.push(self.node()?);
                        self.whitespace();
                        if self.take(b']') {
                            break;
                        }
                        if !self.take(b',') {
                            return Err(SpliceError::InvalidSpan);
                        }
                    }
                }
                Children::Array(children)
            }
            Some(b'"') => {
                self.string()?;
                Children::Scalar
            }
            Some(initial) => {
                while self.peek().is_some_and(|byte| {
                    !matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}')
                }) {
                    self.offset += 1;
                }
                let token = self
                    .text
                    .get(start..self.offset)
                    .ok_or(SpliceError::InvalidSpan)?;
                if self.exact_integers
                    && (initial == b'-' || initial.is_ascii_digit())
                    && !token.contains(['.', 'e', 'E'])
                    && token.parse::<i64>().is_err()
                    && token.parse::<u64>().is_err()
                {
                    return Err(SpliceError::IntegerOutOfRange);
                }
                Children::Scalar
            }
            None => return Err(SpliceError::InvalidSpan),
        };
        Ok(Node {
            span: start..self.offset,
            #[cfg(not(target_arch = "wasm32"))]
            key_offset: 0,
            children,
            duplicate: false,
        })
    }
}

struct Planner<'a, 'e> {
    text: &'a str,
    indent: &'a str,
    newline: &'a str,
    edits: &'e mut Vec<(Range<usize>, String)>,
}

impl Planner<'_, '_> {
    fn plan(
        &mut self,
        node: &Node,
        old: &Value,
        new: &Value,
        at_root: bool,
    ) -> Result<(), SpliceError> {
        if node.duplicate {
            return if same(old, new) {
                Ok(())
            } else {
                Err(SpliceError::AmbiguousObject)
            };
        }

        match (&node.children, old, new) {
            (Children::Object(children), Value::Object(old), Value::Object(new))
                if (old.len() == new.len()
                    || (at_root && !old.is_empty() && old.len() < new.len()))
                    && old.keys().eq(new.keys().take(old.len())) =>
            {
                for ((key, old), new) in old.iter().zip(new.values()) {
                    let child = children.get(key).ok_or(SpliceError::InvalidSpan)?;
                    self.plan(child, old, new, false)?;
                }
                if old.len() < new.len() {
                    self.append_members(node, children, new, old.len())?;
                }
                Ok(())
            }
            (Children::Array(children), Value::Array(old), Value::Array(new))
                if !old.is_empty() && old.len() <= new.len() =>
            {
                for ((old, new), child) in old.iter().zip(new).zip(children) {
                    self.plan(child, old, new, false)?;
                }
                if old.len() < new.len() {
                    let last = children.last().ok_or(SpliceError::InvalidSpan)?;
                    let multi = self.multiline(node);
                    let margin = if multi {
                        self.margin(last.span.start)
                    } else {
                        ""
                    };
                    let separator = self.separator(multi, margin);
                    let mut addition = String::new();
                    for value in &new[old.len()..] {
                        addition.push_str(&separator);
                        addition.push_str(&self.render(value, self.multiline(last), margin)?);
                    }
                    let end = last.span.end;
                    self.edits.push((end..end, addition));
                }
                Ok(())
            }
            _ if same(old, new) => Ok(()),
            _ if node.contains_duplicate() => Err(SpliceError::AmbiguousObject),
            _ => {
                let multi = self.multiline(node);
                let margin = if multi {
                    self.margin(node.span.start)
                } else {
                    ""
                };
                let replacement = self.render(new, multi, margin)?;
                self.edits.push((node.span.clone(), replacement));
                Ok(())
            }
        }
    }

    fn append_members(
        &mut self,
        node: &Node,
        children: &IndexMap<String, Node>,
        new: &Map<String, Value>,
        old_len: usize,
    ) -> Result<(), SpliceError> {
        let first = node.span.start + 1;
        let before_key = &self.text[first..];
        let before_key = &before_key
            [..before_key.len() - before_key.trim_start_matches([' ', '\t', '\r', '\n']).len()];
        let multi = before_key.contains('\n');
        let margin = before_key.rsplit_once('\n').map_or("", |(_, tail)| tail);
        let separator = self.separator(multi, margin);
        let mut addition = String::new();
        for (key, value) in new.iter().skip(old_len) {
            addition.push_str(&separator);
            addition.push_str(&serde_json::to_string(key)?);
            addition.push_str(": ");
            addition.push_str(&self.render(value, multi, margin)?);
        }
        let end = children
            .values()
            .map(|value| value.span.end)
            .max()
            .ok_or(SpliceError::InvalidSpan)?;
        self.edits.push((end..end, addition));
        Ok(())
    }

    fn multiline(&self, node: &Node) -> bool {
        self.text[node.span.clone()].contains('\n')
    }

    fn margin(&self, offset: usize) -> &str {
        let start = self.text[..offset]
            .rfind('\n')
            .map_or(0, |offset| offset + 1);
        let line = &self.text[start..offset];
        &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
    }

    fn separator(&self, multi: bool, margin: &str) -> String {
        if multi {
            format!(",{}{margin}", self.newline)
        } else {
            ", ".into()
        }
    }

    fn render(&self, value: &Value, multi: bool, margin: &str) -> Result<String, SpliceError> {
        let mut bytes = Vec::new();
        if multi {
            value.serialize(&mut ser::Serializer::with_formatter(
                &mut bytes,
                ser::PrettyFormatter::with_indent(self.indent.as_bytes()),
            ))?;
        } else {
            value.serialize(&mut ser::Serializer::with_formatter(&mut bytes, Inline))?;
        }
        let rendered = String::from_utf8(bytes).map_err(|_| SpliceError::InvalidSpan)?;
        Ok(if multi {
            rendered.replace('\n', &format!("{}{margin}", self.newline))
        } else {
            rendered
        })
    }
}

// Compare JSON types and signed floating-point zero, ignoring object key order.
fn same(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => {
            old.len() == new.len()
                && old
                    .iter()
                    .all(|(k, a)| new.get(k).is_some_and(|b| same(a, b)))
        }
        (Value::Array(old), Value::Array(new)) => {
            old.len() == new.len() && old.iter().zip(new).all(|(a, b)| same(a, b))
        }
        (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => {
            a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits)
        }
        _ => old == new,
    }
}

struct Inline;

impl ser::Formatter for Inline {
    fn begin_array_value<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_key<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.begin_array_value(writer, first)
    }

    fn begin_object_value<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn locates_decoded_object_keys_without_reaching_into_arrays() -> Result<(), &'static str> {
        let text = concat!(
            "{\r\n",
            r#""author": {"stale": 1},"#,
            "\r\n",
            r#""auth\u006fr": {"na\u006de": "Élie", "a.b": {"key": true}},"#,
            "\r\n",
            r#""contributor": [{"name": "Pat"}],"#,
            "\r\n",
            r#""identifier": 18446744073709551616"#,
            "\r\n}",
        );
        let keys = json_key_offsets(text).ok_or("expected valid JSON")?;
        assert_eq!(
            keys.get_path(&["author"]).copied(),
            text.find(r#""auth\u006fr""#)
        );
        assert_eq!(
            keys.get_path(&["author", "name"]).copied(),
            text.find(r#""na\u006de""#)
        );
        assert_eq!(
            keys.get_path(&["author", "a.b", "key"]).copied(),
            text.find(r#""key""#)
        );
        assert!(keys.get_path(&["author", "stale"]).is_none());
        assert!(keys.get_path(&["author", "a", "b", "key"]).is_none());
        assert_eq!(
            keys.get_path(&["contributor"]).copied(),
            text.find(r#""contributor""#)
        );
        assert!(keys.get_path(&["contributor", "name"]).is_none());
        assert!(keys.get_path(&[]).is_none());
        assert_eq!(
            keys.get_path(&["identifier"]).copied(),
            text.find(r#""identifier""#)
        );
        let changed = serde_json::json!({"identifier": "updated"});
        assert!(matches!(
            splice_json(text, &changed),
            Err(SpliceError::IntegerOutOfRange)
        ));
        Ok(())
    }
}
