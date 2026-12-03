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

#[wasm_bindgen]
pub fn lint(path: &str, bytes: &[u8]) -> Result<String, JsError> {
    serde_json::to_string(&citesync_core::lint(path, bytes))
        .map_err(|e| JsError::new(&e.to_string()))
}
