//! Native lookup of terms and paths in the pinned mapping.

use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write};

const HELP: &str = "usage: citesync lookup [-h] [query]

positional arguments:
  query       term or field path to find (default: list all)

options:
  -h, --help  show this help message and exit

example:
  citesync lookup author";

#[derive(Deserialize)]
struct Mapping {
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    format: String,
    term: String,
    path: Option<String>,
}

#[derive(Deserialize)]
struct Catalog {
    lookup_formats: IndexMap<String, String>,
}

fn lookup(query: &str) -> serde_json::Result<Value> {
    let catalog: Catalog = serde_json::from_str(include_str!(concat!(
        env!("OUT_DIR"),
        "/config_catalog.json"
    )))?;
    let mapping: Mapping =
        serde_json::from_str(include_str!("../../../src/citesync/mapping-local.json"))?;
    let mut paths = IndexMap::new();
    for row in &mapping.rows {
        if catalog.lookup_formats.contains_key(&row.format) {
            paths
                .entry((row.format.as_str(), row.term.as_str()))
                .or_insert(row.path.as_deref());
        }
    }

    let needle = query
        .trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}'))
        .to_lowercase();
    let mut terms = IndexSet::new();
    for ((_, term), path) in &paths {
        if needle.is_empty()
            || format!("{term} {}", path.unwrap_or_default())
                .to_lowercase()
                .contains(&needle)
        {
            terms.insert(*term);
        }
    }
    let fields = terms
        .into_iter()
        .map(|term| {
            let row: IndexMap<_, _> = catalog
                .lookup_formats
                .iter()
                .map(|(format, label)| {
                    (
                        label,
                        paths.get(&(format.as_str(), term)).copied().flatten(),
                    )
                })
                .collect();
            (term, row)
        })
        .collect::<IndexMap<_, _>>();

    let pin = include_str!("../../../src/citesync/MAPPING_SOURCE")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| matches!(*key, "tag" | "commit"))
        .map(|(key, value)| (key, value.trim_start()))
        .collect::<IndexMap<_, _>>();
    Ok(json!({ "mapping": pin, "fields": fields }))
}

fn write_json(output: &mut impl Write, value: &Value) -> io::Result<()> {
    // Match the reference CLI's ASCII JSON, including non-ASCII diagnostics.
    let rendered = serde_json::to_string_pretty(value)?;
    let mut ascii = String::with_capacity(rendered.len());
    for ch in rendered.chars() {
        if ch < '\u{007f}' {
            ascii.push(ch);
        } else {
            for unit in ch.encode_utf16(&mut [0; 2]) {
                let _ = write!(ascii, "\\u{unit:04x}");
            }
        }
    }
    writeln!(output, "{ascii}")?;
    output.flush()
}

fn error(output: &mut impl Write, message: &str, help: Option<&str>, code: u8) -> io::Result<u8> {
    write_json(
        output,
        &json!({
            "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
            "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
            "errors": [{ "message": message, "help": help }]
        }),
    )?;
    Ok(code)
}

fn option(arg: &str) -> bool {
    let Some(rest) = arg.strip_prefix('-') else {
        return false;
    };
    let number = rest.strip_prefix('.').unwrap_or(rest);
    !rest.is_empty() && !number.starts_with(|ch: char| ch.is_ascii_digit())
}

pub(super) fn run(operands: &[OsString], output: &mut impl Write) -> io::Result<u8> {
    let mut query = None;
    let mut extras = Vec::new();
    let mut terminated = false;
    for arg in operands {
        let arg = arg.to_string_lossy();
        if !terminated {
            match arg.as_ref() {
                "-h" | "--help" => {
                    writeln!(output, "{HELP}")?;
                    output.flush()?;
                    return Ok(0);
                }
                "--" => {
                    terminated = true;
                    if query.is_some() && !extras.is_empty() {
                        extras.push(arg);
                    }
                    continue;
                }
                _ => {}
            }
        }
        if query.is_none() && (terminated || !option(&arg)) {
            query = Some(arg);
        } else {
            extras.push(arg);
        }
    }
    if !extras.is_empty() {
        return error(
            output,
            &format!("unrecognized arguments: {}", extras.join(" ")),
            Some("see `citesync lookup --help`"),
            2,
        );
    }

    let result = lookup(query.as_deref().unwrap_or_default());
    match result {
        Ok(report) => {
            write_json(output, &report)?;
            Ok(0)
        }
        Err(reason) => error(
            output,
            &format!("cannot load lookup mapping: {reason}"),
            None,
            3,
        ),
    }
}
