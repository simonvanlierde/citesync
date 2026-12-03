use crate::sync_cli::{local_file, read};
use citesync_rust::init_cff::init_cff;
use similar::TextDiff;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

pub(super) fn run(args: &[OsString], export: bool, stdout: &mut impl Write) -> io::Result<u8> {
    let help = if export {
        "Usage: citesync-rust export --format cff|bibtex|ris|csl-json|apa|endnote|datacite|jsonld [--root DIR] [--source FILE]"
    } else {
        "Usage: citesync-rust init [--root DIR] [--source FILE] [--diff] [--json]"
    };
    if args == ["--help"] {
        writeln!(stdout, "{help}")?;
        return Ok(0);
    }
    let Some(options) = Options::parse(args, export) else {
        let _ = writeln!(io::stderr(), "{help}");
        return Ok(2);
    };
    if let Some(format) = options.format.as_deref().filter(|format| *format != "cff") {
        let operation = || -> Result<_, String> {
            let root = options
                .root
                .canonicalize()
                .map_err(|e| format!("cannot open root: {e}"))?;
            let source = local_file(&root, &options.source)?;
            citesync_rust::citation_export::render_metadata(
                &options.source,
                &read(&source)?,
                format,
            )
        };
        return match operation() {
            Ok(exported) => {
                write!(stdout, "{}", exported.text)?;
                stdout.flush()?;
                for note in exported.notes {
                    let _ = writeln!(io::stderr(), "{note}");
                }
                Ok(0)
            }
            Err(message) => {
                let _ = writeln!(io::stderr(), "citesync-rust: {message}");
                Ok(3)
            }
        };
    }
    let operation = || -> Result<_, String> {
        let root = options
            .root
            .canonicalize()
            .map_err(|e| format!("cannot open root: {e}"))?;
        let source = local_file(&root, &options.source)?;
        let target = root.join("CITATION.cff");
        if !export {
            match fs::symlink_metadata(&target) {
                Ok(_) => return Err("CITATION.cff already exists".into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("cannot inspect CITATION.cff: {error}")),
            }
        }
        let init = init_cff(&read(&source)?)?;
        if !export && !options.diff {
            let write = || -> io::Result<()> {
                let mut builder = tempfile::Builder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    builder.permissions(fs::Permissions::from_mode(0o666));
                }
                let mut file = builder.tempfile_in(&root)?;
                file.write_all(init.text.as_bytes())?;
                file.as_file().sync_all()?;
                file.persist_noclobber(target)
                    .map_err(|error| error.error)?;
                Ok(())
            };
            write().map_err(|e| format!("cannot create CITATION.cff: {e}"))?;
        }
        Ok(init)
    };
    let init = match operation() {
        Ok(value) => value,
        Err(message) => {
            if options.json {
                serde_json::to_writer_pretty(
                    &mut *stdout,
                    &envelope(serde_json::json!({ "errors": [{ "message": message }] })),
                )?;
                writeln!(stdout)?;
            } else {
                let _ = writeln!(io::stderr(), "citesync-rust: {message}");
            }
            return Ok(3);
        }
    };
    if options.json {
        let skipped = init
            .skipped
            .iter()
            .map(|(term, reason)| serde_json::json!({ "term": term, "reason": reason }))
            .collect::<Vec<_>>();
        let output = envelope(serde_json::json!({
            "written": "CITATION.cff", "skipped": skipped, "name_splits": [], "notes": [], "errors": []
        }));
        serde_json::to_writer_pretty(&mut *stdout, &output)?;
        writeln!(stdout)?;
    } else if export {
        write!(stdout, "{}", init.text)?;
    } else if options.diff {
        write!(
            stdout,
            "{}",
            TextDiff::from_lines("", &init.text)
                .unified_diff()
                .context_radius(3)
                .header("/dev/null", "b/CITATION.cff")
        )?;
    } else {
        writeln!(stdout, "wrote CITATION.cff")?;
    }
    if !options.json {
        for (term, reason) in init.skipped {
            let _ = writeln!(io::stderr(), "{term}: {reason}");
        }
    }
    stdout.flush()?;
    Ok(0)
}

fn envelope(payload: serde_json::Value) -> serde_json::Value {
    let mut envelope = serde_json::json!({
        "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
        "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
    });
    if let (Some(output), Some(payload)) = (envelope.as_object_mut(), payload.as_object()) {
        output.extend(payload.clone());
    }
    envelope
}

struct Options {
    root: PathBuf,
    source: String,
    diff: bool,
    json: bool,
    format: Option<String>,
}

impl Options {
    fn parse(args: &[OsString], export: bool) -> Option<Self> {
        let mut options = Self {
            root: PathBuf::from("."),
            source: "codemeta.json".into(),
            diff: false,
            json: false,
            format: None,
        };
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            match flag.to_str()? {
                "--root" => options.root = PathBuf::from(args.next()?),
                "--source" => options.source = args.next()?.to_str()?.into(),
                "--format" if export => {
                    let value = args.next()?.to_str()?;
                    if !matches!(
                        value,
                        "cff"
                            | "bibtex"
                            | "ris"
                            | "csl-json"
                            | "apa"
                            | "endnote"
                            | "datacite"
                            | "jsonld"
                    ) {
                        return None;
                    }
                    options.format = Some(value.into());
                }
                "--diff" if !export => options.diff = true,
                "--json" if !export => options.json = true,
                _ => return None,
            }
        }
        (!export || options.format.is_some()).then_some(options)
    }
}
