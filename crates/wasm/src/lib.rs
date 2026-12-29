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
        let report =
            plan(&self.files, options, &Default::default()).map_err(|e| JsError::new(&e))?;
        serde_json::to_string(&report).map_err(|e| JsError::new(&e.to_string()))
    }
}

fn json(value: &serde_json::Value) -> Result<String, JsError> {
    serde_json::to_string(value).map_err(|error| JsError::new(&error.to_string()))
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

    /// The report as `json`, `jsonl` or `sarif`, with about `limit` bytes of key findings if given.
    pub fn report(
        &self,
        format: &str,
        version: &str,
        limit: Option<usize>,
    ) -> Result<String, JsError> {
        let format = format
            .parse()
            .map_err(|error: String| JsError::new(&error))?;
        json(&citesync_core::validate_within(
            self.files.iter().map(|(label, filename, bytes)| {
                (label.as_str(), filename.as_deref(), bytes.as_slice())
            }),
            format,
            version,
            limit.unwrap_or(usize::MAX),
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
        &citesync_core::generate(path, bytes, archive, &name_corrections(names)?, None)
            .map_err(|error| JsError::new(&error))?,
    )
}

#[wasm_bindgen]
pub fn details(path: &str, bytes: &[u8], names: Option<String>) -> Result<String, JsError> {
    json(
        &citesync_core::details(path, bytes, &name_corrections(names)?)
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
    citesync_core::export(path, bytes, format, workspace.as_deref())
        .map_err(|error| JsError::new(&error))
}

#[wasm_bindgen]
pub fn rules(version: &str) -> Result<String, JsError> {
    json(&citesync_core::rules(version))
}

/// One citation lookup. `step` names the next provider response to `feed`, or gives the report.
#[wasm_bindgen]
pub struct Citation {
    request: citesync_core::CiteRequest,
    held: std::collections::HashMap<String, Option<Vec<u8>>>,
}

#[wasm_bindgen]
impl Citation {
    #[wasm_bindgen(constructor)]
    pub fn new(
        identifier: &str,
        format: &str,
        preferred: bool,
        openalex: Option<String>,
    ) -> Result<Citation, JsError> {
        let request =
            citesync_core::CiteRequest::new(identifier, format, preferred, openalex.as_deref())
                .map_err(|error| JsError::new(&error))?;
        Ok(Self {
            request,
            held: std::collections::HashMap::new(),
        })
    }

    /// Hold a provider response: its body, or none when the provider has no record.
    pub fn feed(&mut self, url: String, bytes: Option<Vec<u8>>) {
        self.held.insert(url, bytes);
    }

    /// `{"fetch": {provider, url, optional}}` or `{"report": …}`.
    pub fn step(&mut self, version: &str) -> Result<String, JsError> {
        let step = self
            .request
            .step(version, |url| {
                self.held.get(url).map(|bytes| bytes.as_deref())
            })
            .map_err(|error| JsError::new(&error))?;
        json(&match step {
            citesync_core::CiteStep::Fetch {
                provider,
                url,
                optional,
            } => {
                serde_json::json!({"fetch": {"provider": provider, "url": url, "optional": optional}})
            }
            citesync_core::CiteStep::Done(report) => serde_json::json!({ "report": report }),
        })
    }
}
