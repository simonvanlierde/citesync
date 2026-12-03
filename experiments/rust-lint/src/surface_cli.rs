use citesync_rust::{MAX_BYTES, named_io::try_generate};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write};

const HELP: &str = "Usage: citesync-rust generate REQUEST.json|-
Generate citation files, package templates and an optional ZIP from a JSON request.
Use - to read the request from standard input.
This preview accepts a plain CodeMeta 4.0 software record with structured personal authors.
Other formats and options require the Python citesync generate command.
Exit 0 for a JSON result, 2 for incorrect usage, 3 if generation cannot run.";

pub(super) fn write_json(output: &mut impl Write, value: &Value) -> io::Result<()> {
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

pub(super) fn error(
    output: &mut impl Write,
    message: &str,
    help: Option<&str>,
    code: u8,
) -> io::Result<u8> {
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

pub(super) fn generate(operands: &[OsString], output: &mut impl Write) -> io::Result<u8> {
    let (paths, terminated) = match operands {
        [first, rest @ ..] if first == "--" => (rest, true),
        _ => (operands, false),
    };
    if !terminated && paths.iter().any(|arg| arg == "--help" || arg == "-h") {
        writeln!(output, "{HELP}")?;
        output.flush()?;
        return Ok(0);
    }
    let [path] = paths else {
        return error(
            output,
            "give one generation request file or -",
            Some("see `citesync-rust generate --help`"),
            2,
        );
    };
    if !terminated && path != "-" && path.as_encoded_bytes().starts_with(b"-") {
        return error(
            output,
            "give one generation request file or -",
            Some("see `citesync-rust generate --help`"),
            2,
        );
    }

    fn bounded(input: impl Read) -> io::Result<Vec<u8>> {
        // The metadata string may encode one character as six ASCII bytes in its JSON wrapper.
        const LIMIT: usize = 6 * MAX_BYTES + 4096;
        let mut bytes = Vec::new();
        input.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT {
            return Err(io::Error::other("request exceeds the input size limit"));
        }
        Ok(bytes)
    }

    let bytes = if path == "-" {
        bounded(io::stdin().lock())
    } else {
        File::open(path).and_then(bounded)
    };
    let request = match bytes {
        Ok(data) => serde_json::from_slice::<Value>(&data).map_err(|error| error.to_string()),
        Err(reason) => Err(reason.to_string()),
    };
    let request = match request {
        Ok(data) if data.is_object() => data,
        Ok(_) => {
            return error(
                output,
                "give a JSON object as the generation request",
                None,
                3,
            );
        }
        Err(reason) => {
            return error(
                output,
                &format!("cannot read generation request: {reason}"),
                None,
                3,
            );
        }
    };
    match try_generate(&request) {
        Some(report) => {
            write_json(output, &report)?;
            Ok(0)
        }
        None => error(
            output,
            "request is outside the Rust generation preview",
            Some("run `citesync generate` for the full input formats and options"),
            3,
        ),
    }
}
