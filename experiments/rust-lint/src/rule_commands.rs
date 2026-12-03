//! Native CLI renderers for the rule registry.

use crate::terms::matching;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::LazyLock;

#[derive(Deserialize, Serialize)]
struct Summary {
    rule: String,
    severity: String,
    summary: String,
    url: String,
}

#[derive(Deserialize, Serialize)]
struct Rule {
    #[serde(flatten)]
    summary: Summary,
    details: String,
    help: String,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/rule_catalog.json")))
        .expect("generated rule registry")
});

#[cfg(feature = "writer")]
pub(super) fn rule_text(id: &str) -> Option<(&'static str, &'static str)> {
    let rule = RULES.iter().find(|rule| rule.summary.rule == id)?;
    Some((&rule.summary.summary, &rule.help))
}

const RULES_USAGE: &str = "usage: citesync rules [-h] [--json] [--format {text,json}]";
const EXPLAIN_USAGE: &str = "usage: citesync explain [-h] [--json] rule";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Rules,
    Explain,
}

impl Command {
    fn name(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Explain => "explain",
        }
    }

    fn usage(self) -> &'static str {
        match self {
            Self::Rules => RULES_USAGE,
            Self::Explain => EXPLAIN_USAGE,
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Rules => concat!(
                "\noptions:\n",
                "  -h, --help            show this help message and exit\n",
                "  --json                print JSON\n",
                "  --format {text,json}  output format (default: text)\n\n",
                "example:\n  citesync rules --json"
            ),
            Self::Explain => concat!(
                "\npositional arguments:\n  rule        a rule id\n\n",
                "options:\n",
                "  -h, --help  show this help message and exit\n",
                "  --json      print JSON\n\n",
                "example:\n  citesync explain version-mismatch"
            ),
        }
    }
}

enum Request<'a> {
    Help,
    Rules(bool),
    Explain(&'a str, bool),
}

/// Render a `rules` or `explain` invocation, returning the command's exit status.
pub fn run(command: &str, operands: &[OsString], output: &mut impl Write) -> io::Result<u8> {
    let command = match command {
        "rules" => Command::Rules,
        "explain" => Command::Explain,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected rules or explain",
            ));
        }
    };
    let args: Vec<_> = operands.iter().map(|arg| arg.to_string_lossy()).collect();
    let args: Vec<_> = args.iter().map(|arg| arg.as_ref()).collect();

    match parse(command, &args) {
        Ok(Request::Help) => writeln!(output, "{}\n{}", command.usage(), command.help())?,
        Ok(Request::Rules(true)) => {
            let summaries: Vec<_> = RULES.iter().map(|rule| &rule.summary).collect();
            write_json(output, "rules", json!(summaries))?;
        }
        Ok(Request::Rules(false)) => {
            let width = RULES
                .iter()
                .map(|rule| rule.summary.rule.len())
                .max()
                .unwrap_or(0);
            for rule in RULES.iter() {
                let Summary {
                    rule,
                    severity,
                    summary,
                    ..
                } = &rule.summary;
                writeln!(output, "{rule:<width$}  {severity:<7}  {summary}")?;
            }
        }
        Ok(Request::Explain(name, as_json)) => {
            if let Some(rule) = RULES.iter().find(|rule| rule.summary.rule == name) {
                if as_json {
                    write_json(output, "rule", json!(rule))?;
                } else {
                    let Summary {
                        severity, summary, ..
                    } = &rule.summary;
                    writeln!(
                        output,
                        "## {name}\n\n{summary} Severity: {severity}.\n\n{}\n\nTo fix: {}",
                        rule.details, rule.help
                    )?;
                }
            } else {
                let mut help = "`citesync rules` lists them".to_owned();
                if let Some(suggestion) =
                    closest(name, RULES.iter().map(|rule| rule.summary.rule.as_str()))
                {
                    let _ = write!(help, "; did you mean '{}'?", suggestion);
                }
                let message = format!("unknown rule {}", quoted(name));
                if as_json {
                    write_json(
                        output,
                        "errors",
                        json!([{ "message": message, "help": help }]),
                    )?;
                } else {
                    writeln!(io::stderr().lock(), "citesync: {message}; {help}")?;
                }
                output.flush()?;
                return Ok(2);
            }
        }
        Err(message) => {
            if explicit_json(command, &args) {
                let help = format!("see `citesync {} --help`", command.name());
                write_json(
                    output,
                    "errors",
                    json!([{ "message": message, "help": help }]),
                )?;
            } else {
                let message = escape_terminal(&message);
                writeln!(
                    io::stderr().lock(),
                    "{}\ncitesync {}: error: {message}",
                    command.usage(),
                    command.name()
                )?;
            }
            output.flush()?;
            return Ok(2);
        }
    }
    output.flush()?;
    Ok(0)
}

fn parse<'a>(command: Command, args: &[&'a str]) -> Result<Request<'a>, String> {
    let mut args = args.iter().copied();
    let mut terminated = false;
    let mut as_json = false;
    let mut name = None;
    let mut extras = Vec::new();

    while let Some(arg) = args.next() {
        if !terminated {
            match arg {
                "-h" | "--help" => return Ok(Request::Help),
                "--" => {
                    terminated = true;
                    if command == Command::Rules || name.is_some() {
                        extras.push(arg);
                    }
                    continue;
                }
                "--json" => {
                    as_json = true;
                    continue;
                }
                _ => {}
            }
            if let Some(value) = arg.strip_prefix("--json=") {
                return Err(format!(
                    "argument --json: ignored explicit argument {}",
                    quoted(value)
                ));
            }
            if command == Command::Rules && (arg == "--format" || arg.starts_with("--format=")) {
                let value = arg
                    .strip_prefix("--format=")
                    .or_else(|| args.next().filter(|value| !is_option(value)))
                    .ok_or("argument --format: expected one argument")?;
                as_json = match value {
                    "text" => false,
                    "json" => true,
                    invalid => {
                        let hint = closest(invalid, ["text", "json"])
                            .map_or_else(String::new, |value| {
                                format!(", maybe you meant '{value}'?")
                            });
                        return Err(format!(
                            "argument --format: invalid choice: {}{hint} (choose from text, json)",
                            quoted(invalid),
                        ));
                    }
                };
                continue;
            }
        }
        if command == Command::Explain && name.is_none() && (terminated || !is_option(arg)) {
            name = Some(arg);
        } else {
            extras.push(arg);
        }
    }

    if command == Command::Explain && name.is_none() {
        return Err("the following arguments are required: rule".into());
    }
    if !extras.is_empty() {
        return Err(format!("unrecognized arguments: {}", extras.join(" ")));
    }
    Ok(match name {
        Some(name) => Request::Explain(name, as_json),
        None => Request::Rules(as_json),
    })
}

fn is_option(arg: &str) -> bool {
    arg != "-" && arg.starts_with('-') && arg.parse::<f64>().is_err()
}

// The last recognized output option determines where a usage error is printed.
fn explicit_json(command: Command, args: &[&str]) -> bool {
    let mut as_json = false;
    for (index, &arg) in args.iter().enumerate() {
        if arg == "--" {
            break;
        }
        if arg == "--json" {
            as_json = true;
        } else if command == Command::Rules {
            let value = if arg == "--format" {
                args.get(index + 1).copied()
            } else {
                arg.strip_prefix("--format=")
            };
            match value {
                Some("json") => as_json = true,
                Some("text") => as_json = false,
                _ => {}
            }
        }
    }
    as_json
}

fn write_json(output: &mut impl Write, field: &str, value: Value) -> io::Result<()> {
    let mut report = json!({
        "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
        "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
    });
    report[field] = value;
    if field != "errors" {
        report["errors"] = json!([]);
    }
    // The Python CLI emits ASCII JSON, including for non-ASCII text in diagnostics.
    let rendered = serde_json::to_string_pretty(&report)?;
    let mut start = 0;
    for (index, ch) in rendered.char_indices().filter(|(_, ch)| *ch >= '\u{7f}') {
        output.write_all(&rendered.as_bytes()[start..index])?;
        for unit in ch.encode_utf16(&mut [0; 2]) {
            write!(output, "\\u{unit:04x}")?;
        }
        start = index + ch.len_utf8();
    }
    output.write_all(&rendered.as_bytes()[start..])?;
    writeln!(output)
}

pub(crate) fn closest<'a>(
    word: &str,
    choices: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let word: Vec<_> = word.chars().collect();
    choices
        .into_iter()
        .filter_map(|choice| {
            let len = choice.chars().count();
            let total = len + word.len();
            if 10 * len.min(word.len()) < 3 * total {
                return None;
            }
            let candidate: Vec<_> = choice.chars().collect();
            let equal = matching(&candidate, &word);
            (10 * equal >= 3 * total).then_some((2.0 * equal as f64 / total as f64, choice))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)))
        .map(|(_, choice)| choice)
}

fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut output = String::new();
    output.push(quote);
    for ch in text.chars() {
        match ch {
            '\t' => output.push_str("\\t"),
            '\r' => output.push_str("\\r"),
            '\n' => output.push_str("\\n"),
            ch if ch == quote || ch == '\\' => {
                output.push('\\');
                output.push(ch);
            }
            ch if is_terminal_unsafe(ch) => escaped(&mut output, ch),
            _ => output.push(ch),
        }
    }
    output.push(quote);
    output
}

fn escape_terminal(text: &str) -> String {
    let mut output = String::new();
    for ch in text.chars() {
        if is_terminal_unsafe(ch) {
            escaped(&mut output, ch);
        } else {
            output.push(ch);
        }
    }
    output
}

fn is_terminal_unsafe(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn escaped(output: &mut String, ch: char) {
    let code = u32::from(ch);
    if code <= 0xff {
        let _ = write!(output, "\\x{code:02x}");
    } else {
        let _ = write!(output, "\\u{code:04x}");
    }
}
