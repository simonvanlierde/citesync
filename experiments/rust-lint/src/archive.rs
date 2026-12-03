use std::io::{Cursor, Write};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use indexmap::IndexMap;
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

const MAX_FILES: usize = 64;
const MAX_CONTENT_BYTES: usize = 16_000_000;

pub(crate) fn archive_base64(files: &IndexMap<String, String>) -> Result<String, String> {
    if files.len() > MAX_FILES
        || files
            .values()
            .try_fold(MAX_CONTENT_BYTES, |remaining, text| {
                remaining.checked_sub(text.len())
            })
            .is_none()
    {
        return Err("The citation ZIP is too large to generate locally.".into());
    }

    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o600);
    let mut bundle = ZipWriter::new(Cursor::new(Vec::new()));
    let failed = |error: &dyn std::fmt::Display| format!("Could not create citation ZIP: {error}");
    for (name, content) in files {
        if matches!(name.as_str(), "" | "." | "..")
            || name.contains(['/', '\\', '\0', ':'])
            || name.len() > usize::from(u16::MAX)
        {
            return Err("The citation ZIP must contain only plain filenames.".into());
        }
        bundle
            .start_file(name, options)
            .map_err(|error| failed(&error))?;
        bundle
            .write_all(content.as_bytes())
            .map_err(|error| failed(&error))?;
    }
    let bytes = bundle
        .finish()
        .map_err(|error| failed(&error))?
        .into_inner();
    Ok(STANDARD.encode(bytes))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn python_reads_ordered_utf8_files() {
        let files = IndexMap::from([
            ("CITATION.cff".into(), "title: Jalapeño\n".into()),
            (".zenodo.json".into(), "{}\r\n".into()),
            ("引用.txt".into(), "日本語\n".into()),
        ]);
        let encoded = archive_base64(&files).unwrap();
        let mut python = Command::new("python3")
            .args([
                "-c",
                r#"import base64, io, sys, zipfile
with zipfile.ZipFile(io.BytesIO(base64.b64decode(sys.stdin.read(), validate=True))) as bundle:
    assert bundle.namelist() == ["CITATION.cff", ".zenodo.json", "引用.txt"]
    assert bundle.read("CITATION.cff") == "title: Jalapeño\n".encode()
    assert bundle.read(".zenodo.json") == b"{}\r\n"
    assert bundle.read("引用.txt") == "日本語\n".encode()
    assert bundle.testzip() is None
    for file in bundle.infolist():
        assert file.compress_type == zipfile.ZIP_DEFLATED
        assert file.date_time == (1980, 1, 1, 0, 0, 0)
"#,
            ])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        python
            .stdin
            .take()
            .unwrap()
            .write_all(encoded.as_bytes())
            .unwrap();
        assert!(python.wait().unwrap().success());
    }

    #[test]
    fn rejects_non_leaf_names_and_bounds_the_archive() {
        for name in [
            "",
            ".",
            "..",
            "../cite.txt",
            "a\\cite.txt",
            "C:cite.txt",
            "a\0.txt",
        ] {
            assert!(archive_base64(&IndexMap::from([(name.into(), String::new())])).is_err());
        }
        let too_many = (0..=MAX_FILES)
            .map(|index| (format!("{index}.txt"), String::new()))
            .collect();
        assert!(archive_base64(&too_many).is_err());
        let too_large = IndexMap::from([
            ("first.txt".into(), "a".repeat(MAX_CONTENT_BYTES)),
            ("second.txt".into(), "é".into()),
        ]);
        assert!(archive_base64(&too_large).is_err());
    }
}
