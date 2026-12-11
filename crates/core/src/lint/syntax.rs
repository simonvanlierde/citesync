use super::{Report, Value, finding, unreadable};

pub(super) fn report<'a>(file: &'a str, text: &str, err: &serde_json::Error) -> Report<'a> {
    let line = err.line();
    let raw = text.split('\n').nth(line.saturating_sub(1)).unwrap_or("");
    let rendered = err.to_string();
    let reason = rendered.split(" at line ").next().unwrap_or(&rendered);
    let at = if err.is_eof() {
        err.column()
    } else {
        err.column().saturating_sub(1)
    };
    let column = raw
        .char_indices()
        .take_while(|(offset, _)| *offset < at)
        .count()
        + 1;
    let token = raw.get(at..).unwrap_or("");
    if reason == "recursion limit exceeded" {
        return unreadable(file, "metadata is nested too deeply");
    }
    if matches!(
        reason,
        "lone leading surrogate in hex escape" | "unexpected end of hex escape"
    ) {
        return unreadable(file, "contains an invalid Unicode escape");
    }
    for constant in ["-Infinity", "Infinity", "NaN"] {
        if token.starts_with(constant)
            || (constant == "-Infinity"
                && token.starts_with("Infinity")
                && raw.get(..at).is_some_and(|s| s.ends_with('-')))
        {
            return unreadable(file, format!("{constant} is not valid JSON"));
        }
    }
    let message = match reason {
        "EOF while parsing an object" if text.trim_end().ends_with('{') => {
            "Expecting property name enclosed in double quotes"
        }
        "key must be a string" | "trailing comma"
            if token.starts_with('}') || !token.starts_with(']') =>
        {
            "Expecting property name enclosed in double quotes"
        }
        "expected value" | "EOF while parsing a value" | "trailing comma" => "Expecting value",
        "expected `:`" => "Expecting ':' delimiter",
        "expected `,` or `}`" | "expected `,` or `]`" => "Expecting ',' delimiter",
        "trailing characters" => "Extra data",
        _ => reason,
    };
    let mut f = finding(file, None, crate::Rule::Unreadable, message.into());
    f.line = Some(line);
    f.column = Some(column);
    Report {
        file,
        findings: vec![f],
    }
}

// Python's diagnostic renders the offending definition as ASCII JSON.
pub(super) fn display_json(value: &Value) -> String {
    match value {
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        display_json(&Value::String(key.clone())),
                        display_json(value)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(display_json)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => value
            .to_string()
            .chars()
            .map(|ch| {
                if ch >= '\u{7f}' {
                    ch.encode_utf16(&mut [0; 2])
                        .iter()
                        .map(|code| format!("\\u{code:04x}"))
                        .collect()
                } else {
                    ch.to_string()
                }
            })
            .collect(),
    }
}
