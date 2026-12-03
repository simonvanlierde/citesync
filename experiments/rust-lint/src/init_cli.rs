use crate::sync_cli::{local_file, read};
use citesync_rust::citation_export::{CitationExport, render_metadata};
use citesync_rust::init_cff::init_cff;
use citesync_rust::{config, repo_rules};
use similar::TextDiff;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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
        return match repository_export(&options, format) {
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
            .as_deref()
            .unwrap_or_else(|| Path::new("."))
            .canonicalize()
            .map_err(|e| format!("cannot open root: {e}"))?;
        let source = local_file(&root, options.source.as_deref().unwrap_or("codemeta.json"))?;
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

fn repository_export(options: &Options, format: &str) -> Result<CitationExport, String> {
    let start = std::env::current_dir().map_err(|error| error.to_string())?;
    let root = options
        .root
        .clone()
        .unwrap_or_else(|| config::discover_root(&start))
        .canonicalize()
        .map_err(|error| format!("cannot open root: {error}"))?;
    if let Some(path) = options.source.as_deref()
        && path.rsplit(['/', '\\']).next() == Some("dataset.codemeta.json")
    {
        if !config::inside(&root, path) {
            return Err(format!(
                "{path}: expected a relative dataset path inside the root"
            ));
        }
        return render_metadata(path, &read(&local_file(&root, path)?)?, format);
    }

    let config = config::load(
        &root,
        &config::Overrides {
            source: options.source.clone(),
            ..config::Overrides::default()
        },
    )?;
    if !root.join(&config.source).is_file() {
        return Err(format!(
            "{}: the source file is missing from {}; name another with --source, or the repo with --root",
            config.source,
            root.display()
        ));
    }
    let source = read(&local_file(&root, &config.source)?)?;
    let dataset = repo_rules::dataset_path(&root, &config)?;
    let targets = repo_rules::discover(&root, &config)?;
    let mut inputs = repo_rules::ExportInputs::new(&root, &config.source, &source);
    for path in &targets {
        if !root.join(path).is_file()
            || dataset.as_deref() == Some(path.as_str())
            || matches!(config::format_of(path), Some("ro-crate" | "croissant"))
        {
            continue;
        }
        let text = if !repo_rules::native_readable(path) {
            None
        } else {
            Some(read(&local_file(&root, path)?).map_err(|error| format!("{path}: {error}"))?)
        };
        inputs.observe(path, text.as_deref(), false);
    }
    inputs.sort_peers();
    inputs.render(format)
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
    root: Option<PathBuf>,
    source: Option<String>,
    diff: bool,
    json: bool,
    format: Option<String>,
}

impl Options {
    fn parse(args: &[OsString], export: bool) -> Option<Self> {
        let mut options = Self {
            root: None,
            source: None,
            diff: false,
            json: false,
            format: None,
        };
        let mut args = args.iter();
        while let Some(flag) = args.next() {
            match flag.to_str()? {
                "--root" => options.root = Some(PathBuf::from(args.next()?)),
                "--source" => options.source = Some(args.next()?.to_str()?.into()),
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
