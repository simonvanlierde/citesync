use citesync_core::{Input, Options, Snapshot, plan};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct Repository {
    files: Snapshot,
}

#[wasm_bindgen]
impl Repository {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, path: String, bytes: Vec<u8>) -> Result<(), JsError> {
        citesync_core::project_path(&path).map_err(|e| JsError::new(&e))?;
        if self.files.contains_key(&path) {
            return Err(JsError::new("duplicate project path"));
        }
        self.files.insert(path, Input::Present(bytes));
        Ok(())
    }

    pub fn plan(
        &self,
        write: bool,
        source: Option<String>,
        migrate_codemeta: bool,
        cargo_workspace: Option<String>,
    ) -> Result<String, JsError> {
        let options = Options {
            source: source.as_deref(),
            write,
            migrate_codemeta,
            cargo_workspace: cargo_workspace.as_deref(),
        };
        let report = plan(&self.files, options).map_err(|e| JsError::new(&e))?;
        serde_json::to_string(&report).map_err(|e| JsError::new(&e.to_string()))
    }
}

fn json(value: &serde_json::Value) -> Result<String, JsError> {
    serde_json::to_string(value).map_err(|error| JsError::new(&error.to_string()))
}

#[wasm_bindgen]
pub fn lint(path: &str, bytes: &[u8]) -> Result<String, JsError> {
    let report = citesync_core::hosted_lint_report(path, Some(path), bytes, "");
    json(&report["findings"])
}

/// Files to lint together, in one report. A filename hint selects the parser; the label is
/// what findings name.
#[wasm_bindgen]
#[derive(Default)]
pub struct Lint {
    files: Vec<(String, Option<String>, Vec<u8>)>,
}

#[wasm_bindgen]
impl Lint {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, label: String, filename: Option<String>, bytes: Vec<u8>) {
        self.files.push((label, filename, bytes));
    }

    /// The report as `json`, `jsonl` or `sarif`.
    pub fn report(&self, format: &str, version: &str) -> Result<String, JsError> {
        let format = format
            .parse()
            .map_err(|error: String| JsError::new(&error))?;
        json(&citesync_core::hosted_validate(
            self.files.iter().map(|(label, filename, bytes)| {
                (label.as_str(), filename.as_deref(), bytes.as_slice())
            }),
            format,
            version,
        ))
    }
}

fn name_corrections(names: Option<String>) -> Result<Vec<citesync_core::NameCorrection>, JsError> {
    names.map_or_else(
        || Ok(Vec::new()),
        |names| serde_json::from_str(&names).map_err(|error| JsError::new(&error.to_string())),
    )
}

#[wasm_bindgen]
pub fn generate(
    path: &str,
    bytes: &[u8],
    archive: bool,
    names: Option<String>,
) -> Result<String, JsError> {
    json(
        &citesync_core::generate_with_names(path, bytes, archive, &name_corrections(names)?)
            .map_err(|error| JsError::new(&error))?,
    )
}

#[wasm_bindgen]
pub fn details(path: &str, bytes: &[u8], names: Option<String>) -> Result<String, JsError> {
    json(
        &citesync_core::details_with_names(path, bytes, &name_corrections(names)?)
            .map_err(|error| JsError::new(&error))?,
    )
}

#[wasm_bindgen]
pub fn draft(details: &str) -> Result<Vec<u8>, JsError> {
    let payload =
        serde_json::from_str(details).map_err(|error| JsError::new(&error.to_string()))?;
    citesync_core::draft(&payload).map_err(|error| JsError::new(&error))
}

#[wasm_bindgen]
pub fn render_export(
    path: &str,
    bytes: &[u8],
    format: &str,
    workspace: Option<Vec<u8>>,
) -> Result<String, JsError> {
    citesync_core::export_with_workspace(path, bytes, format, workspace.as_deref())
        .map_err(|error| JsError::new(&error))
}

#[wasm_bindgen]
pub fn rules(version: &str) -> Result<String, JsError> {
    json(&citesync_core::hosted_rules(version))
}

#[wasm_bindgen]
pub fn citation(
    provider: &str,
    identifier: &str,
    source: &str,
    bytes: &[u8],
    format: &str,
    datacite: Option<Vec<u8>>,
) -> Result<String, JsError> {
    json(
        &citesync_core::hosted_cite_enriched(
            provider,
            identifier,
            source,
            bytes,
            format,
            datacite.as_deref(),
        )
        .map_err(|error| JsError::new(&error))?,
    )
}

#[wasm_bindgen]
pub fn arxiv_lookup_id(identifier: &str, bytes: &[u8]) -> Result<String, JsError> {
    let canonical =
        citesync_core::arxiv_record_id(identifier, bytes).map_err(|error| JsError::new(&error))?;
    json(&citesync_core::arxiv_parts(&canonical).0.into())
}

#[wasm_bindgen]
pub fn citation_identifier(raw: &str) -> Result<String, JsError> {
    json(&serde_json::json!(
        citesync_core::citation_identifier(raw)
            .map(|(provider, value)| serde_json::json!({"provider": provider, "value": value}))
    ))
}

#[wasm_bindgen]
pub fn openalex_id(raw: &str) -> Option<String> {
    citesync_core::openalex_id(raw).map(str::to_owned)
}

#[wasm_bindgen]
pub fn openalex_target(id: &str, bytes: &[u8]) -> Result<String, JsError> {
    let work = citesync_core::openalex_work(id, bytes).map_err(|error| JsError::new(&error))?;
    let target = citesync_core::openalex_target(&work)
        .map_err(|error| JsError::new(&error))?
        .ok_or_else(|| {
            JsError::new(&format!(
                "OpenAlex {id}: no DOI or arXiv identifier to resolve"
            ))
        })?;
    json(&serde_json::json!({"provider": target.0, "value": target.1}))
}

#[wasm_bindgen]
pub fn openalex_evidence(
    id: &str,
    bytes: &[u8],
    references: &[u8],
    selected: &str,
) -> Result<String, JsError> {
    let work = citesync_core::openalex_work(id, bytes).map_err(|error| JsError::new(&error))?;
    let work_selected =
        serde_json::from_str(selected).map_err(|error| JsError::new(&error.to_string()))?;
    json(
        &citesync_core::openalex_evidence(id, &work, references, &work_selected)
            .map_err(|error| JsError::new(&error))?,
    )
}
