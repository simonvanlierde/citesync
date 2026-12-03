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
    if dataset::is_dataset(data.as_object()?) || !printable(&data) {
        return None;
    }
    let exported = citation_export::render_metadata("codemeta.json", input, format).ok()?;
    Some(json!({"format": format, "text": exported.text, "notes": exported.notes}))
}

fn printable(data: &Value) -> bool {
    match data {
        Value::String(text) => !text
            .chars()
            .any(|ch| ch.is_control() && !ch.is_whitespace()),
        Value::Array(values) => values.iter().all(printable),
        Value::Object(values) => values.values().all(printable),
        _ => true,
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn try_repository_export_json(request: &str) -> Option<String> {
    try_repository_export(&serde_json::from_str(request).ok()?).map(|result| result.to_string())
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
        for (key, value) in [
            ("source", Value::Null),
            ("dataset_license", json!("CC0-1.0")),
            ("dataset_codemeta", json!("measurements.json")),
            ("tags", json!(["v2.0.0"])),
            ("format", json!("jsonld")),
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
