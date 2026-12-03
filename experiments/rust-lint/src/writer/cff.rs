use std::fmt;
use std::ops::Range;
use yaml_edit::validator::{Severity, Validator};
use yaml_edit::{
    AsYaml, Document, Scalar, ScalarStyle, ScalarValue, Sequence, SyntaxKind, YamlFile, YamlNode,
};

/// A step in a resolved YAML path.
pub enum CffStep<'a> {
    Key(&'a str),
    Index(usize),
}

#[derive(Debug)]
pub struct CffSpliceError(String);

impl fmt::Display for CffSpliceError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for CffSpliceError {}

impl From<&str> for CffSpliceError {
    fn from(message: &str) -> Self {
        Self(message.into())
    }
}

/// Edit one existing single-line CFF scalar at a resolved path, leaving all other bytes alone.
pub fn splice_cff_scalar(
    source: &str,
    path: &[CffStep<'_>],
    value: &str,
) -> Result<String, CffSpliceError> {
    let (bom, text) = split_bom(source);
    let scalar = find_scalar(&parse_one(text)?, path)?;
    let held = ScalarValue::from_scalar(&scalar);
    if held.value() == value {
        return Ok(source.into());
    }
    let raw = scalar.value();
    let raw = raw.trim_end_matches([' ', '\t']);
    if raw.contains(['\n', '\r']) {
        return Err("cannot splice a multiline YAML scalar".into());
    }
    let style = match held.style() {
        ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted | ScalarStyle::Plain => held.style(),
        _ => return Err("cannot splice a YAML block scalar".into()),
    };
    let replacement = if style == ScalarStyle::Plain {
        let candidate = ScalarValue::parse(value);
        if candidate.style() == ScalarStyle::Plain && candidate.scalar_type() == held.scalar_type()
        {
            candidate
        } else {
            ScalarValue::plain(value)
        }
    } else {
        ScalarValue::with_style(value, style)
    }
    .to_yaml_string();
    if replacement.contains(['\n', '\r']) {
        return Err("cannot insert a multiline YAML scalar".into());
    }

    let syntax = scalar.as_node().ok_or("cannot locate the YAML scalar")?;
    let start = usize::from(syntax.text_range().start());
    let finish = start + raw.len();
    let original = text
        .get(start..finish)
        .ok_or("cannot locate the YAML scalar")?;
    if raw != original {
        return Err("cannot locate the YAML scalar".into());
    }

    let mut edited = String::new();
    edited.push_str(text.get(..start).ok_or("cannot locate the YAML scalar")?);
    edited.push_str(&replacement);
    edited.push_str(text.get(finish..).ok_or("cannot locate the YAML scalar")?);
    // Verify that the new scalar is interpreted as intended inside its original layout.
    let clear = find_scalar(&parse_one(&edited)?, path)?;
    if clear.as_string() != value {
        return Err("cannot write that value in this YAML scalar".into());
    }
    Ok(format!("{bom}{edited}"))
}

/// Rearrange a consistently indented block sequence without rewriting the items.
pub fn reorder_cff_sequence(
    source: &str,
    path: &[CffStep<'_>],
    permutation: &[usize],
) -> Result<String, CffSpliceError> {
    let order: Vec<_> = permutation
        .iter()
        .copied()
        .map(CffListItem::Existing)
        .collect();
    edit_cff_sequence(source, path, &order)
}

pub(crate) enum CffListItem {
    Existing(usize),
    Insert(Vec<(&'static str, String)>),
    InsertScalar(String),
}

/// Rearrange source blocks and insert new mapped scalars, without reserializing any existing item.
pub(crate) fn edit_cff_sequence(
    source: &str,
    path: &[CffStep<'_>],
    order: &[CffListItem],
) -> Result<String, CffSpliceError> {
    edit_sequence(source, path, order, false)
}

pub(crate) fn edit_cff_keywords(
    source: &str,
    path: &[CffStep<'_>],
    order: &[CffListItem],
) -> Result<String, CffSpliceError> {
    edit_sequence(source, path, order, true)
}

fn edit_sequence(
    source: &str,
    path: &[CffStep<'_>],
    order: &[CffListItem],
    allow_drop: bool,
) -> Result<String, CffSpliceError> {
    let (bom, text) = split_bom(source);
    let doc = parse_one(text)?;
    let list = find_sequence(&doc, path)?;
    let len = list.len();
    let mut seen = vec![false; len];
    for item in order {
        if let CffListItem::Existing(index) = item
            && seen
                .get_mut(*index)
                .is_none_or(|found| std::mem::replace(found, true))
        {
            return Err("the order must include each YAML sequence index once".into());
        }
    }
    if !allow_drop && seen.contains(&false) {
        return Err("the order must include each YAML sequence index once".into());
    }
    let (blocks, indent) = sequence_blocks(text, &list)?;
    if allow_drop {
        if order.is_empty() {
            return Err("cannot clear all items from a block YAML sequence".into());
        }
        let root = doc.as_node().ok_or("cannot locate YAML comment tokens")?;
        if root.descendants_with_tokens().any(|token| {
            if token.kind() != SyntaxKind::COMMENT {
                return false;
            }
            let start = usize::from(token.text_range().start());
            let i = blocks.partition_point(|block| block.end <= start);
            blocks
                .get(i)
                .is_some_and(|block| block.contains(&start) && !seen[i])
        }) {
            return Err("removing this YAML keyword would drop a comment".into());
        }
    }
    let first = blocks.first().ok_or("expected a nonempty YAML sequence")?;
    let last = blocks.last().ok_or("expected a nonempty YAML sequence")?;
    let first_block = text
        .get(first.clone())
        .ok_or("cannot locate the YAML template")?;
    let newline = if first_block.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let template = list.get(0);
    let mut edited = String::new();
    edited.push_str(
        text.get(..first.start)
            .ok_or("cannot locate the YAML sequence")?,
    );
    for item in order {
        match item {
            CffListItem::Existing(index) => {
                let span = blocks
                    .get(*index)
                    .ok_or("cannot locate a YAML sequence item")?;
                edited.push_str(
                    text.get(span.clone())
                        .ok_or("cannot locate a YAML sequence item")?,
                );
            }
            CffListItem::InsertScalar(value) => {
                let style = template
                    .as_ref()
                    .and_then(YamlNode::as_scalar)
                    .map(ScalarValue::from_scalar)
                    .map(|value| value.style());
                let scalar = match style {
                    Some(style @ (ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted)) => {
                        ScalarValue::with_style(value, style)
                    }
                    _ => ScalarValue::string(value),
                }
                .to_yaml_string();
                if scalar.contains(['\n', '\r']) {
                    return Err("cannot insert a multiline YAML scalar".into());
                }
                edited.push_str(indent);
                edited.push_str(&format!("- {scalar}{newline}"));
            }
            CffListItem::Insert(fields) => {
                if fields.is_empty() {
                    return Err("cannot insert an empty YAML mapping".into());
                }
                for (i, (key, value)) in fields.iter().enumerate() {
                    let old = template
                        .as_ref()
                        .and_then(YamlNode::as_mapping)
                        .and_then(|map| map.get(*key));
                    let style = old
                        .as_ref()
                        .and_then(YamlNode::as_scalar)
                        .map(ScalarValue::from_scalar)
                        .map(|value| value.style());
                    let scalar = match style {
                        Some(style @ (ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted)) => {
                            ScalarValue::with_style(value, style)
                        }
                        _ => ScalarValue::string(value),
                    }
                    .to_yaml_string();
                    if scalar.contains(['\n', '\r']) {
                        return Err("cannot insert a multiline YAML scalar".into());
                    }
                    edited.push_str(indent);
                    edited.push_str(if i == 0 { "- " } else { "  " });
                    edited.push_str(&format!("{}: {scalar}{newline}", ScalarValue::string(*key)));
                }
            }
        }
    }
    edited.push_str(
        text.get(last.end..)
            .ok_or("cannot locate the YAML sequence")?,
    );
    let reordered = find_sequence(&parse_one(&edited)?, path)?;
    if reordered.len() != order.len()
        || reordered
            .values()
            .zip(order)
            .any(|(node, item)| match item {
                CffListItem::Existing(index) => {
                    list.get(*index).is_none_or(|old| !old.yaml_eq(&node))
                }
                CffListItem::InsertScalar(value) => {
                    node.as_scalar().map(Scalar::as_string).as_ref() != Some(value)
                }
                CffListItem::Insert(fields) => node.as_mapping().is_none_or(|map| {
                    map.len() != fields.len()
                        || fields.iter().any(|(key, value)| {
                            map.get(*key)
                                .and_then(|value| value.as_scalar().map(Scalar::as_string))
                                .as_ref()
                                != Some(value)
                        })
                }),
            })
    {
        return Err("editing the YAML sequence would change values outside the plan".into());
    }
    Ok(format!("{bom}{edited}"))
}

fn sequence_blocks<'a>(
    text: &'a str,
    list: &Sequence,
) -> Result<(Vec<Range<usize>>, &'a str), CffSpliceError> {
    let tree = list.as_node().ok_or("cannot locate the YAML sequence")?;
    let mut blocks: Vec<Range<usize>> = Vec::new();
    let mut common = None;
    for entry in tree
        .children()
        .filter(|entry| entry.kind() == SyntaxKind::SEQUENCE_ENTRY)
    {
        let range = entry.text_range();
        let start = usize::from(range.start());
        let end = usize::from(range.end());
        let prefix = text
            .get(..start)
            .ok_or("cannot locate a YAML sequence item")?;
        let indentation = prefix.rsplit('\n').next().unwrap_or_default();
        let block = text
            .get(start..end)
            .ok_or("cannot locate a YAML sequence item")?;
        if indentation.is_empty()
            || !indentation.bytes().all(|byte| byte == b' ')
            || common
                .replace(indentation)
                .is_some_and(|earlier| earlier != indentation)
            || !block.starts_with('-')
            || !block.ends_with('\n')
        {
            return Err("expected consistently indented YAML items ending in a newline".into());
        }
        let start = leading_comments(text, start - indentation.len(), indentation);
        if blocks.last().is_some_and(|previous| previous.end != start) {
            return Err("ambiguous whitespace or comments between YAML items".into());
        }
        blocks.push(start..end);
    }
    if blocks.len() != list.len() {
        return Err("cannot locate every YAML sequence item".into());
    }
    let indent = common.ok_or("expected a nonempty YAML sequence")?;
    Ok((blocks, indent))
}

fn leading_comments(text: &str, mut start: usize, indentation: &str) -> usize {
    while let Some(previous) = text
        .get(..start)
        .and_then(|prefix| prefix.strip_suffix('\n'))
    {
        let line = previous.rsplit('\n').next().unwrap_or_default();
        if !line
            .strip_prefix(indentation)
            .is_some_and(|rest| rest.starts_with('#'))
        {
            break;
        }
        start = previous.len() - line.len();
    }
    start
}

fn split_bom(source: &str) -> (&str, &str) {
    source
        .strip_prefix('\u{feff}')
        .map_or(("", source), |text| ("\u{feff}", text))
}

pub(crate) fn parse_one(source: &str) -> Result<Document, CffSpliceError> {
    let file: YamlFile = source
        .parse()
        .map_err(|error: yaml_edit::YamlError| CffSpliceError(error.to_string()))?;
    let mut docs = file.documents();
    let doc = docs.next().ok_or("expected one YAML document")?;
    if docs.next().is_some() {
        return Err("expected one YAML document".into());
    }
    let syntax = doc.as_node().ok_or("cannot locate the YAML document")?;
    if syntax.descendants_with_tokens().any(|node| {
        matches!(
            node.kind(),
            SyntaxKind::ANCHOR | SyntaxKind::ALIAS | SyntaxKind::TAG | SyntaxKind::MERGE_KEY
        )
    }) {
        return Err("cannot splice YAML with anchors, aliases, tags or merges".into());
    }
    if let Some(error) = Validator::new()
        .validate(&doc)
        .into_iter()
        .find(|violation| violation.severity == Severity::Error)
    {
        return Err(CffSpliceError(error.to_string()));
    }
    if let Some(message) = crate::cff_lint::invalid_unicode_escape(&doc) {
        return Err(message.into());
    }
    Ok(doc)
}

fn find_scalar(doc: &Document, path: &[CffStep<'_>]) -> Result<Scalar, CffSpliceError> {
    find_value(doc, path)?
        .as_scalar()
        .cloned()
        .ok_or_else(|| "expected a YAML scalar".into())
}

fn find_sequence(doc: &Document, path: &[CffStep<'_>]) -> Result<Sequence, CffSpliceError> {
    find_value(doc, path)?
        .as_sequence()
        .filter(|list| !list.is_flow_style())
        .cloned()
        .ok_or_else(|| "expected a YAML block sequence".into())
}

fn find_value(doc: &Document, path: &[CffStep<'_>]) -> Result<YamlNode, CffSpliceError> {
    let Some((CffStep::Key(name), tail)) = path.split_first() else {
        return Err("expected a YAML mapping key".into());
    };
    let mut held = doc.get(*name).ok_or("cannot find the YAML field")?;
    for step in tail {
        held = match *step {
            CffStep::Key(key) => held.as_mapping().and_then(|mapping| mapping.get(key)),
            CffStep::Index(index) => held.as_sequence().and_then(|sequence| sequence.get(index)),
        }
        .ok_or("cannot find the YAML field")?;
    }
    Ok(held)
}
