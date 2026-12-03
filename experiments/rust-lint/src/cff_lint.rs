use super::{Report, finding, unreadable};
use std::fmt::Write as _;
use yaml_edit::validator::{Rule, Severity, Validator};
use yaml_edit::{
    AnchorRegistry, AsYaml, Document, ParseErrorKind, Scalar, SyntaxKind, YamlFile, YamlNode,
};

pub(super) fn lint<'a>(
    file: &'a str,
    text: &str,
    versions: &[&str],
    scalar_keys_only: bool,
) -> Report<'a> {
    let text = normal_yaml(text);
    let doc = match parse_mapping(file, &text, scalar_keys_only, &Validator::new()) {
        Ok(doc) => doc,
        Err(report) => return report,
    };
    let Some(map) = doc.as_mapping() else {
        return unreadable(file, "the top level is not a mapping");
    };
    let version = map.get("cff-version");
    let version = match version {
        Some(YamlNode::Alias(alias)) => {
            match AnchorRegistry::from_document(&doc).resolve_alias(&alias) {
                Ok(value) => Some(value),
                Err(error) => return unreadable(file, error.to_string()),
            }
        }
        other => other,
    };
    let scalar = match &version {
        Some(YamlNode::Scalar(value)) if !value.is_null() => Some(value.as_string()),
        Some(YamlNode::TaggedNode(value)) if value.resolved_tag().as_deref() != Some("!!null") => {
            value.as_string()
        }
        _ => None,
    };
    if scalar
        .as_deref()
        .is_none_or(|value| !versions.contains(&value))
    {
        let held = version
            .as_ref()
            .map_or_else(|| "None".into(), |node| repr(node, 0));
        return unreadable(
            file,
            format!("cff-version {held}, citesync reads {}", versions.join(", ")),
        );
    }
    // Like standalone Python lint, this checks readability and CFF version, not schema conformance.
    Report {
        file,
        findings: Vec::new(),
    }
}

pub(crate) fn normal_yaml(text: &str) -> std::borrow::Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        text.into()
    }
}

pub(crate) fn parse_mapping<'a>(
    file: &'a str,
    text: &str,
    scalar_keys_only: bool,
    validator: &Validator,
) -> Result<Document, Report<'a>> {
    let parsed = YamlFile::parse(text);
    if let Some(error) = parsed.positioned_errors().first() {
        let pos = error.start_position(text);
        let (message, line, column) = if matches!(
            error.kind,
            ParseErrorKind::UnclosedFlowSequence | ParseErrorKind::UnclosedFlowMapping
        ) && error.range.start as usize == text.len()
        {
            (
                "expected the node content, but found '<stream end>'",
                pos.line,
                pos.column,
            )
        } else {
            (error.message.as_str(), pos.line, pos.column)
        };
        return Err(located(file, message.into(), line, column));
    }
    let yaml = parsed.tree();
    let mut docs = yaml.documents();
    let Some(doc) = docs.next() else {
        return Err(unreadable(file, "the top level is not a mapping"));
    };
    if let Some(second) = docs.next() {
        let point = second.as_node().map(|node| {
            yaml_edit::byte_offset_to_line_column(text, usize::from(node.text_range().start()))
        });
        return Err(point.map_or_else(
            || unreadable(file, "but found another document"),
            |pos| {
                located(
                    file,
                    "but found another document".into(),
                    pos.line,
                    pos.column,
                )
            },
        ));
    }
    if let Some(error) = validator
        .validate(&doc)
        .into_iter()
        .find(|error| error.severity == Severity::Error)
    {
        let point = error
            .text_range
            .map(|span| yaml_edit::byte_offset_to_line_column(text, span.start as usize));
        let message = if error.rule == Rule::InvalidAnchor
            && let Some(alias) = error.message.strip_prefix("Undefined alias *")
        {
            format!("found undefined alias {}", quoted(alias))
        } else {
            error.message
        };
        return Err(point.map_or_else(
            || unreadable(file, message.clone()),
            |pos| located(file, message.clone(), pos.line, pos.column),
        ));
    }
    if let Some(message) = invalid_unicode_escape(&doc) {
        return Err(unreadable(file, message));
    }
    if doc.as_mapping().is_none() {
        return Err(unreadable(file, "the top level is not a mapping"));
    }
    // yaml-edit accepts collection keys that the Python loader can reject as unhashable.
    if scalar_keys_only
        && doc.as_node().is_some_and(|node| {
            node.descendants()
                .filter(|node| node.kind() == SyntaxKind::KEY)
                .any(|key| {
                    key.children()
                        .any(|value| value.kind() != SyntaxKind::SCALAR)
                })
        })
    {
        return Err(unreadable(file, "non-scalar YAML key"));
    }
    Ok(doc)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EscapeError {
    Surrogate,
    OutOfRange,
}

pub(crate) fn invalid_unicode_escape(doc: &Document) -> Option<&'static str> {
    doc.as_node()?
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::SCALAR)
        .filter_map(|node| node.first_token())
        .filter(|token| token.kind() == SyntaxKind::STRING && token.text().starts_with('"'))
        .filter_map(|token| escape_error(token.text()))
        // Python rejects out-of-range values during parsing, before checking surrogates.
        .max()
        .map(|error| match error {
            EscapeError::Surrogate => "contains an invalid Unicode escape",
            EscapeError::OutOfRange => "chr() arg not in range(0x110000)",
        })
}

fn escape_error(raw: &str) -> Option<EscapeError> {
    let mut bytes = raw.as_bytes().iter();
    let mut error = None;
    while let Some(&byte) = bytes.next() {
        if byte != b'\\' {
            continue;
        }
        let digits = match bytes.next() {
            Some(b'u') => 4,
            Some(b'U') => 8,
            _ => continue,
        };
        if let Some(value) = bytes
            .as_slice()
            .get(..digits)
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        {
            if value > char::MAX as u32 {
                return Some(EscapeError::OutOfRange);
            }
            if char::from_u32(value).is_none() {
                error = Some(EscapeError::Surrogate);
            }
        }
    }
    error
}

pub(crate) fn located(file: &str, message: String, line: usize, column: usize) -> Report<'_> {
    let mut problem = finding(file, None, "unreadable", message);
    problem.line = Some(line);
    problem.column = Some(column);
    Report {
        file,
        findings: vec![problem],
    }
}

pub(crate) fn repr(node: &YamlNode, depth: usize) -> String {
    if depth >= 16 {
        return "...".into();
    }
    fn scalar(value: &Scalar) -> String {
        if value.is_null() {
            "None".into()
        } else {
            quoted(&value.as_string())
        }
    }
    match node {
        YamlNode::Scalar(value) => scalar(value),
        YamlNode::Sequence(values) => format!(
            "[{}]",
            values
                .values()
                .map(|value| repr(&value, depth + 1))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        YamlNode::Mapping(values) => format!(
            "{{{}}}",
            values
                .iter()
                .map(|(key, value)| format!(
                    "{}: {}",
                    repr(&key, depth + 1),
                    repr(&value, depth + 1)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        YamlNode::TaggedNode(value) => match value.resolved_tag().as_deref() {
            Some("!!null") => "None".into(),
            _ => value
                .as_string()
                .map_or_else(|| "None".into(), |text| quoted(&text)),
        },
        YamlNode::Alias(alias) => format!("*{}", alias.name()),
    }
}

fn quoted(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for ch in value.chars() {
        match ch {
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            ch if ch == quote || ch == '\\' => {
                out.push('\\');
                out.push(ch);
            }
            ch if ch.is_control() && ch as u32 <= 0xff => {
                let _ = write!(out, "\\x{:02x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cff_lint_bounds_yaml_nesting() {
        let nested = format!(
            "cff-version: 1.2.0\nextra: {}0{}",
            "[".repeat(1_024),
            "]".repeat(1_024)
        );
        assert_eq!(
            lint("CITATION.cff", &nested, &["1.2.0"], false).exit_code(),
            1
        );
    }

    #[test]
    fn lint_and_splice_reject_invalid_escapes_but_keep_literal_backslashes() {
        let invalid = "contains an invalid Unicode escape";
        let too_high = "chr() arg not in range(0x110000)";
        for (title, expected) in [
            (r#""\uD800""#, Some(invalid)),
            (r#""\U00110000""#, Some(too_high)),
            (r#""\UFFFFFFFF""#, Some(too_high)),
            (r#""\uD800\U00110000""#, Some(too_high)),
            ("\"\\uD800\"\nextra: \"\\U00110000\"", Some(too_high)),
            (r#""\U0001F600""#, None),
            (r#""\U0010FFFF""#, None),
            (r#""\\uD800\\U00110000""#, None),
            (r"'\uD800\U00110000'", None),
        ] {
            let input = format!("cff-version: 1.2.0\nversion: 1.0.0\ntitle: {title}\n");
            let report = lint("CITATION.cff", &input, &["1.2.0"], false);
            let actual = report.findings.first();
            assert_eq!(actual.map(|item| item.message.as_str()), expected);
            assert!(actual.is_none_or(|item| item.line.is_none() && item.column.is_none()));
            let edit = crate::writer::splice_cff_scalar(
                &input,
                &[crate::writer::CffStep::Key("version")],
                "2.0.0",
            );
            match expected {
                Some(message) => assert_eq!(
                    edit.err().map(|error| error.to_string()),
                    Some(message.into())
                ),
                None => assert_eq!(
                    edit.ok(),
                    Some(input.replace("version: 1.0.0", "version: 2.0.0"))
                ),
            }
        }
    }
}
