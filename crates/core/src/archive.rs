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
