use crate::{citation_export, dataset};
use serde_json::{Value, json};

/// Run a repository export without a filesystem when the input is one software CodeMeta record.
/// Decline configurations and inputs that need the full repository reader.
pub fn try_repository_export(request: &Value) -> Option<Value> {
    let files = request.get("files")?.as_object()?;
    if files.len() != 1
        || request.get("source").and_then(Value::as_str) != Some("codemeta.json")
        || request.get("dataset_codemeta").is_some()
        || request.get("dataset_license").is_some()
        || request
            .get("tags")
            .is_some_and(|tags| !tags.as_array().is_some_and(Vec::is_empty))
    {
        return None;
    }
    let format = request.get("format")?.as_str()?;
    let input = files.get("codemeta.json")?.as_str()?;
    if input.len() > crate::MAX_BYTES {
        return None;
    }
    let data: Value = serde_json::from_str(input).ok()?;
    if data
        .get("@context")
        .is_some_and(|context| crate::non_ascii_context_version(crate::active_context(context)))
        || dataset::is_dataset(data.as_object()?)
        || !citation_export::printable_export_metadata(&data)
    {
        return None;
    }
    let exported = citation_export::render_metadata("codemeta.json", input, format).ok()?;
    Some(json!({"format": format, "text": exported.text, "notes": exported.notes}))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn try_repository_export_json(request: &str) -> Option<String> {
    try_repository_export(&serde_json::from_str(request).ok()?).map(|result| result.to_string())
}

/// Generate files for a supported software CodeMeta record without using a filesystem.
pub fn try_generate(request: &Value) -> Option<Value> {
    let mut result = crate::generation::generate_preview(request)?;
    if request.get("archive").and_then(Value::as_bool) == Some(true) {
        let files = serde_json::from_value(result.get("files")?.clone()).ok()?;
        let zip = crate::archive::archive_base64(&files).ok()?;
        let output = result.as_object_mut()?;
        let position = output.keys().position(|key| key == "templates")?;
        output.shift_insert(position, "zip".into(), Value::String(zip));
    }
    // Cap the result copied across the worker boundary, including the archive.
    (serde_json::to_string(&result).ok()?.len() <= crate::MAX_BYTES).then_some(result)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn try_generate_json(request: &str) -> Option<String> {
    try_generate(&serde_json::from_str(request).ok()?).map(|result| result.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_export_declines_options_that_need_the_project_reader() {
        let record = json!({
            "@context": "https://w3id.org/codemeta/4.0",
            "@type": "SoftwareSourceCode",
            "name": "Lens Gauge",
            "author": [{"@type": "Person", "givenName": "Ada", "familyName": "Lovelace"}]
        });
        let request = json!({
            "files": {"codemeta.json": record.to_string()},
            "source": "codemeta.json",
            "format": "csl-json",
        });
        let expected = try_repository_export(&request);
        assert_eq!(
            expected
                .as_ref()
                .and_then(|output| output["format"].as_str()),
            Some("csl-json")
        );
        let mut ambiguous = record.clone();
        ambiguous["@context"] = json!([
            "https://w3id.org/codemeta/٤.٠",
            "https://w3id.org/codemeta/4.0"
        ]);
        let mut declined = request.clone();
        declined["files"]["codemeta.json"] = json!(ambiguous.to_string());
        assert!(try_repository_export(&declined).is_none());
        for (key, value) in [
            ("source", Value::Null),
            ("dataset_license", json!("CC0-1.0")),
            ("dataset_codemeta", json!("measurements.json")),
            ("tags", json!(["v2.0.0"])),
            ("format", json!("cff")),
            (
                "files",
                json!({"codemeta.json": record.to_string(), "citesync.toml": ""}),
            ),
        ] {
            let mut declined = request.clone();
            declined[key] = value;
            assert!(try_repository_export(&declined).is_none(), "{key}");
        }
    }
}
