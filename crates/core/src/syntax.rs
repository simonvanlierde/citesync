pub(super) fn quote(value: &str) -> String {
    use std::fmt::Write as _;
    let delimiter = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut quoted = String::new();
    quoted.push(delimiter);
    for ch in value.chars() {
        match ch {
            '\t' => quoted.push_str("\\t"),
            '\r' => quoted.push_str("\\r"),
            '\n' => quoted.push_str("\\n"),
            ch if ch == delimiter || ch == '\\' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            ch if !printable(ch) => {
                let code = u32::from(ch);
                if code <= 0xff {
                    let _ = write!(quoted, "\\x{code:02x}");
                } else {
                    let _ = write!(quoted, "\\u{code:04x}");
                }
            }
            _ => quoted.push(ch),
        }
    }
    quoted.push(delimiter);
    quoted
}

pub(super) fn printable(ch: char) -> bool {
    !ch.is_control()
        && !(ch.is_whitespace() && ch != ' ')
        && !matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}
