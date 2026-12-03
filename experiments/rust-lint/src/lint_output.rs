//! Code-scanning output for native lint reports.

use super::{Finding, Report, rule_commands};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CodeScan {
    Github,
    Sarif,
}

impl CodeScan {
    pub fn render(
        self,
        output: &mut impl Write,
        paths: &[PathBuf],
        reports: Vec<Report<'_>>,
        quiet: bool,
    ) -> io::Result<()> {
        let files = reports.len();
        let mut errors = 0;
        let mut warnings = 0;
        let names: Vec<_> = paths.iter().map(|path| shown(path)).collect();
        let mut entries = Vec::new();
        for ((file, name), report) in paths.iter().zip(&names).zip(reports) {
            for finding in report.findings {
                match finding.severity {
                    "error" => errors += 1,
                    "warning" => warnings += 1,
                    _ => continue,
                }
                if !quiet || finding.severity == "error" {
                    entries.push((file, name, finding));
                }
            }
        }
        entries.sort_by(|(a, a_shown, fa), (b, b_shown, fb)| {
            match self {
                Self::Github => a_shown.cmp(b_shown),
                Self::Sarif => a.as_os_str().cmp(b.as_os_str()),
            }
            .then_with(|| (fa.rule, &fa.term).cmp(&(fb.rule, &fb.term)))
        });
        if self == Self::Github {
            for (_, file, finding) in &entries {
                let file = workflow_escape(&printable(file, true))
                    .replace(':', "%3A")
                    .replace(',', "%2C");
                let mut where_ = format!("file={file},");
                if let Some(line) = finding.line {
                    let _ = write!(where_, "line={line},col={},", finding.column.unwrap_or(1));
                }
                let message = workflow_escape(&format!(
                    "{}\nhelp: {}",
                    printable(&detail(finding), false),
                    finding.help
                ));
                writeln!(
                    output,
                    "::{} {where_}title=citesync {}::{message}",
                    finding.severity, finding.rule
                )?;
            }
            if !quiet {
                writeln!(
                    output,
                    "::notice::citesync: {}",
                    summary(files, errors, warnings)
                )?;
            }
        } else {
            let mut rules = BTreeMap::new();
            let results: Vec<_> = entries
                .iter()
                .map(|(file, _, finding)| {
                    let (summary, help) =
                        rule_commands::rule_text(finding.rule).unwrap_or(("", finding.help));
                    rules.entry(finding.rule).or_insert_with(|| {
                        json!({
                            "id": finding.rule,
                            "shortDescription": {"text": summary},
                            "helpUri": finding.url,
                            "help": {"text": help},
                            "defaultConfiguration": {"level": finding.severity}
                        })
                    });
                    let mut text = detail(finding);
                    if finding.help != help {
                        let _ = write!(text, "\nHelp: {}", finding.help);
                    }
                    let mut location = json!({"artifactLocation": {"uri": uri(file)}});
                    if let Some(line) = finding.line {
                        location["region"] =
                            json!({"startLine": line, "startColumn": finding.column.unwrap_or(1)});
                    }
                    json!({
                        "ruleId": finding.rule,
                        "level": finding.severity,
                        "message": {"text": text},
                        "locations": [{"physicalLocation": location}],
                    })
                })
                .collect();
            let driver = json!({
                "name": "citesync",
                "version": env!("CITESYNC_REFERENCE_VERSION"),
                "informationUri": "https://github.com/simonvanlierde/citesync",
                "rules": rules.into_values().collect::<Vec<Value>>(),
            });
            let report = json!({
                "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
                "version": "2.1.0",
                "runs": [{"tool": {"driver": driver}, "columnKind": "unicodeCodePoints", "results": results}],
            });
            serde_json::to_writer_pretty(&mut *output, &report)?;
            writeln!(output)?;
            if !quiet {
                let count = errors + warnings;
                let note = if count > 25_000 {
                    Some("refuses a run with more than 25000")
                } else if count > 5_000 {
                    Some("shows only the top 5000 by severity")
                } else {
                    None
                };
                if let Some(note) = note {
                    let _ = writeln!(
                        io::stderr(),
                        "citesync: {count} results; GitHub code scanning {note}"
                    );
                }
            }
        }
        Ok(())
    }
}

fn detail(finding: &Finding<'_>) -> String {
    finding.term.as_ref().map_or_else(
        || finding.message.clone(),
        |term| format!("{term}: {}", finding.message),
    )
}

pub fn summary(files: usize, errors: usize, warnings: usize) -> String {
    fn count(n: usize, kind: &str) -> String {
        format!("{n} {kind}{}", if n == 1 { "" } else { "s" })
    }
    format!(
        "{}, {} in {}",
        count(errors, "error"),
        count(warnings, "warning"),
        count(files, "file"),
    )
}

fn workflow_escape(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn uri(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = path.as_os_str().as_encoded_bytes();
    #[cfg(not(unix))]
    let label = shown(path);
    #[cfg(not(unix))]
    let bytes = label.as_bytes();
    let mut result = String::new();
    if path.is_absolute() {
        #[cfg(unix)]
        result.push_str("file://");
        #[cfg(not(unix))]
        result.push_str(if bytes.starts_with(b"//") {
            "file:"
        } else {
            "file:///"
        });
    }
    for (index, &byte) in bytes.iter().enumerate() {
        if byte.is_ascii_alphanumeric()
            || b"-._~/".contains(&byte)
            || (cfg!(windows) && path.is_absolute() && index == 1 && byte == b':')
        {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

pub fn shown(path: &Path) -> String {
    #[cfg(unix)]
    {
        let mut name = String::new();
        for chunk in path.as_os_str().as_encoded_bytes().utf8_chunks() {
            name.push_str(chunk.valid());
            for byte in chunk.invalid() {
                let _ = write!(name, "\\x{byte:02x}");
            }
        }
        name
    }
    #[cfg(not(unix))]
    path.to_string_lossy().replace('\\', "/")
}

pub fn printable(message: &str, keep_newline: bool) -> String {
    let mut safe = String::with_capacity(message.len());
    for ch in message.chars() {
        if (ch.is_control() && !(keep_newline && matches!(ch, '\r' | '\n')))
            || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            let code = u32::from(ch);
            if code <= 0xff {
                let _ = write!(safe, "\\x{code:02x}");
            } else {
                let _ = write!(safe, "\\u{code:04x}");
            }
        } else {
            safe.push(ch);
        }
    }
    safe
}
