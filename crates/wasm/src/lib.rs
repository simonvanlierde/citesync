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

#[wasm_bindgen]
pub fn lint_report(
    label: &str,
    filename: Option<String>,
    bytes: &[u8],
    version: &str,
) -> Result<String, JsError> {
    json(&citesync_core::hosted_lint_report(
        label,
        filename.as_deref(),
        bytes,
        version,
    ))
}

#[wasm_bindgen]
pub fn generate(path: &str, bytes: &[u8], archive: bool) -> Result<String, JsError> {
    json(&citesync_core::generate(path, bytes, archive).map_err(|error| JsError::new(&error))?)
}

#[wasm_bindgen]
pub fn details(path: &str, bytes: &[u8]) -> Result<String, JsError> {
    json(&citesync_core::details(path, bytes).map_err(|error| JsError::new(&error))?)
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
) -> Result<String, JsError> {
    json(
        &citesync_core::hosted_cite(provider, identifier, source, bytes, format)
            .map_err(|error| JsError::new(&error))?,
    )
}
