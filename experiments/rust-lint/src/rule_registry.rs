use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Deserialize, Serialize)]
pub(super) struct Summary {
    pub(super) rule: String,
    pub(super) severity: String,
    pub(super) summary: String,
    url: String,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Rule {
    #[serde(flatten)]
    pub(super) summary: Summary,
    pub(super) details: String,
    pub(super) help: String,
}

pub(super) static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/rule_catalog.json")))
        .expect("generated rule registry")
});

pub(super) fn summaries() -> Value {
    json!(RULES.iter().map(|rule| &rule.summary).collect::<Vec<_>>())
}

pub(super) fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|rule| rule.summary.rule == name)
}

pub(super) fn envelope(field: &str, value: Value) -> Value {
    let mut report = json!({
        "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
        "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
    });
    report[field] = value;
    if field != "errors" {
        report["errors"] = json!([]);
    }
    report
}

/// Return the rule list or an explanation in the same envelope as the local API.
#[cfg(all(feature = "writer", target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn rules_operation_json(name: Option<String>) -> String {
    let report = match name {
        None => json!({"report": envelope("rules", summaries())}),
        Some(name) => rule(&name).map_or_else(
            || json!({"error": "unknown rule; see the rule list"}),
            |rule| json!({"report": envelope("rule", json!(rule))}),
        ),
    };
    report.to_string()
}
