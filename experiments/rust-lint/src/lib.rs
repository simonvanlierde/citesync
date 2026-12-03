#[cfg(feature = "writer")]
mod archive;
#[cfg(feature = "writer")]
mod cff_lint;
#[cfg(feature = "writer")]
pub mod citation_export;
#[cfg(not(target_arch = "wasm32"))]
pub mod cite_replay;
#[cfg(not(target_arch = "wasm32"))]
pub mod config;
#[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
mod core_metadata;
#[cfg(feature = "writer")]
mod crosswalk;
#[cfg(feature = "writer")]
mod dataset;
#[cfg(feature = "writer")]
pub mod generation;
#[cfg(feature = "writer")]
mod generation_templates;
#[cfg(feature = "writer")]
pub mod init_cff;
#[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
pub mod lint_output;
#[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
mod manifest_edit;
#[cfg(feature = "writer")]
pub mod named_io;
#[cfg(feature = "writer")]
pub mod named_repo;
#[cfg(feature = "writer")]
pub mod new_dataset;
#[cfg(feature = "writer")]
mod people;
#[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
pub mod repo_rules;
#[cfg(not(target_arch = "wasm32"))]
pub mod rule_commands;
#[cfg(any(feature = "writer", not(target_arch = "wasm32")))]
mod rule_registry;
#[cfg(feature = "writer")]
pub mod sync;
mod syntax;
mod terms;
#[cfg(feature = "writer")]
mod versions;
#[cfg(feature = "writer")]
pub mod writer;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Vocabulary<'a> {
    #[serde(borrow)]
    context_terms: HashSet<&'a str>,
    #[serde(borrow)]
    context_types: HashSet<&'a str>,
    #[serde(borrow)]
    class_parents: HashMap<&'a str, Vec<&'a str>>,
    #[serde(borrow)]
    term_ranges: HashMap<&'a str, Vec<&'a str>>,
}

#[derive(Deserialize)]
struct Catalog<'a> {
    #[serde(borrow)]
    vocab_3: Vocabulary<'a>,
    #[serde(borrow)]
    vocab_4: Vocabulary<'a>,
    #[serde(borrow)]
    unsupported: HashSet<&'a str>,
    #[cfg(feature = "writer")]
    #[serde(borrow)]
    group_words: HashSet<&'a str>,
    #[cfg(feature = "writer")]
    #[serde(borrow)]
    cff_versions: Vec<&'a str>,
    #[cfg(feature = "writer")]
    mismatch: HashMap<String, String>,
    rules: HashMap<String, (String, String, String)>,
}

// The build generates this from checked-in files. A bad catalog is a build defect, not user input.
static CATALOG: LazyLock<Catalog<'static>> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/catalog.json")))
        .expect("generated lint catalog")
});

#[derive(Serialize)]
pub struct Report<'a> {
    file: &'a str,
    findings: Vec<Finding<'a>>,
}

impl Report<'_> {
    pub fn error_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == "error")
            .count()
    }

    pub fn exit_code(&self) -> u8 {
        u8::from(self.findings.iter().any(|f| f.severity == "error"))
    }
}

/// Combine file reports into the Python CLI's sorted JSON envelope.
pub fn json_report(reports: Vec<Report<'_>>) -> Value {
    aggregate_report(reports, true)
}

fn aggregate_report(reports: Vec<Report<'_>>, deduplicate: bool) -> Value {
    let files = reports.len();
    let mut findings: Vec<_> = reports
        .into_iter()
        .flat_map(|report| report.findings)
        .collect();
    findings.sort_by(|a, b| (a.file, a.rule, &a.term).cmp(&(b.file, b.rule, &b.term)));
    if deduplicate {
        findings.dedup_by(|a, b| (a.file, a.rule, &a.term) == (b.file, b.rule, &b.term));
    }
    let count = |severity| findings.iter().filter(|f| f.severity == severity).count();
    serde_json::json!({
        "schema_version": env!("CITESYNC_REPORT_SCHEMA").parse::<u64>().unwrap_or(1),
        "tool": { "name": "citesync", "version": env!("CITESYNC_REFERENCE_VERSION") },
        "summary": { "files": files, "errors": count("error"), "warnings": count("warning"), "info": count("info") },
        "findings": findings,
        "errors": [],
    })
}

#[derive(Serialize)]
struct Finding<'a> {
    rule: &'static str,
    severity: &'static str,
    file: &'a str,
    term: Option<String>,
    message: String,
    help: &'static str,
    url: &'static str,
    line: Option<usize>,
    column: Option<usize>,
}

fn finding<'a>(
    file: &'a str,
    term: Option<String>,
    rule: &'static str,
    message: String,
) -> Finding<'a> {
    let (severity, help, url) = &CATALOG.rules[rule];
    Finding {
        rule,
        severity,
        file,
        term,
        message,
        help,
        url,
        line: None,
        column: None,
    }
}

pub const MAX_BYTES: usize = 1_000_000;

pub fn supported_filename(file: &str) -> bool {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    if cfg!(feature = "writer") && name == "CITATION.cff" {
        return true;
    }
    #[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
    if matches!(
        config::format_of(name),
        Some("pkg-info" | "npm" | "zenodo" | "composer")
    ) {
        return true;
    }
    name.ends_with(".json") && !CATALOG.unsupported.contains(name)
}

pub fn unreadable(file: &str, message: impl Into<String>) -> Report<'_> {
    Report {
        file,
        findings: vec![finding(file, None, "unreadable", message.into())],
    }
}

pub fn unreadable_with_help<'a>(file: &'a str, message: &str, help: &'static str) -> Report<'a> {
    let mut problem = finding(file, None, "unreadable", message.into());
    problem.help = help;
    Report {
        file,
        findings: vec![problem],
    }
}

/// Lint one metadata file in a supported format.
/// The report holds no raw input.
pub fn lint<'a>(file: &'a str, input: &[u8]) -> Report<'a> {
    if !supported_filename(file) {
        return unreadable(file, "cannot lint this metadata format");
    }
    if input.len() > MAX_BYTES {
        return unreadable(file, "use a metadata file smaller than 1 MB");
    }
    let input = match std::str::from_utf8(input) {
        Ok(input) => input,
        Err(err) => return unreadable(file, format!("not UTF-8 at byte {}", err.valid_up_to())),
    };
    #[cfg(feature = "writer")]
    if file.rsplit(['/', '\\']).next() == Some("CITATION.cff") {
        return cff_lint::lint(file, input, &CATALOG.cff_versions);
    }
    #[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
    let format = config::format_of(file);
    #[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
    if format == Some("pkg-info") {
        return core_metadata::lint(file, input);
    }
    if input.starts_with('\u{feff}') {
        return unreadable(
            file,
            "starts with a byte order mark: save it as UTF-8 without one",
        );
    }
    // Python text-mode reads normalise newlines before parsing.
    let normalized;
    let input = if input.contains('\r') {
        normalized = input.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        input
    };
    let value: Value = match serde_json::from_str(input) {
        Ok(data) => data,
        Err(err) => return syntax::report(file, input, &err),
    };
    let Some(data) = value.as_object() else {
        return unreadable(file, "the top level is not a mapping");
    };
    #[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
    if let Some(format @ ("npm" | "zenodo" | "composer")) = format {
        return lint_mapped_json(file, format, &value);
    }
    let Some(context) = data.get("@context") else {
        return unreadable(file, "has no @context, so it isn't CodeMeta");
    };
    let active = items(context);
    let active = &active[active.iter().rposition(Value::is_null).map_or(0, |i| i + 1)..];
    let version = active.iter().find_map(version_of);
    let vocab = active.iter().rev().find_map(|item| item.get("@vocab"));
    let schema = vocab.and_then(Value::as_str).is_some_and(is_schema);
    let vocabulary = match version {
        // The pinned export has no 2.0 vocabulary. Context and Role findings still apply.
        Some("2.0") => None,
        Some("3.0" | "3.1") => Some(&CATALOG.vocab_3),
        Some("4.0") => Some(&CATALOG.vocab_4),
        None if schema => Some(&CATALOG.vocab_4),
        _ => return unreadable(file, "only CodeMeta 2.0, 3.0, 3.1 and 4.0 are supported"),
    };

    let mut findings = Vec::new();
    if version.is_none() {
        findings.push(finding(
            file,
            Some("@context".into()),
            "context-not-codemeta",
            "no CodeMeta context; read as CodeMeta 4.0 because @vocab is schema.org".into(),
        ));
    }
    let mut prefixes = IndexMap::new();
    let mut inline = HashSet::new();
    for item in active.iter().filter_map(Value::as_object) {
        inline.extend(item.keys().map(String::as_str));
        for prefix in ["codemeta", "schema"] {
            if let Some(definition) = item.get(prefix) {
                prefixes.insert(prefix, definition);
            }
        }
    }
    for (prefix, definition) in prefixes {
        let iri = if definition.is_object() {
            definition.get("@id")
        } else {
            Some(definition)
        };
        let Some(iri) = iri.filter(|iri| !iri.is_null()) else {
            continue;
        };
        let valid = match prefix {
            "schema" => iri.as_str().is_some_and(is_schema),
            _ => matches!(
                iri.as_str(),
                Some("https://codemeta.github.io/terms/" | "https://w3id.org/codemeta/terms/")
            ),
        };
        let message = if !valid {
            let expected = if prefix == "schema" {
                "schema.org"
            } else {
                "a CodeMeta term namespace"
            };
            format!("{prefix} is {}, not {expected}", syntax::display_json(iri))
        } else if definition.is_object()
            && definition.get("@prefix").and_then(Value::as_bool) != Some(true)
        {
            format!("{prefix} needs @prefix: true in its object definition")
        } else {
            continue;
        };
        findings.push(finding(
            file,
            Some("@context".into()),
            "context-prefix-mismatch",
            message,
        ));
    }
    let foreign = (vocab.is_some_and(|v| !v.is_null()) && !schema)
        || active
            .iter()
            .any(|item| item.is_string() && version_of(item).is_none());
    if let Some(vocabulary) = vocabulary {
        findings.extend(terms::check(
            file,
            data,
            vocabulary,
            version.unwrap_or("4.0"),
            &inline,
            foreign,
            schema,
        ));
    }
    findings.extend(roles(file, data));
    Report { file, findings }
}

#[cfg(all(feature = "writer", not(target_arch = "wasm32")))]
fn lint_mapped_json<'a>(file: &'a str, format: &str, data: &Value) -> Report<'a> {
    // Apart from npm's single-person shapes, the Python reader omits
    // unusable values in these files without requiring particular fields.
    if format == "npm" {
        for term in ["author", "contributor"] {
            let values = match crosswalk::path(format, term)
                .and_then(|path| crosswalk::resolve(data, path))
            {
                Ok(values) => values,
                Err(error) => return unreadable(file, error),
            };
            if values.into_iter().any(Value::is_array) {
                return unreadable(
                    file,
                    format!(
                        "unexpected shape ({term} holds a list, but this file takes one {term})"
                    ),
                );
            }
        }
    }
    Report {
        file,
        findings: Vec::new(),
    }
}

fn items(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
}

fn is_schema(iri: &str) -> bool {
    matches!(iri, "http://schema.org/" | "https://schema.org/")
}

fn version_of(item: &Value) -> Option<&str> {
    let context = item.as_str()?;
    if context == "https://doi.org/10.5063/schema/codemeta-2.0" {
        return Some("2.0");
    }
    let context = context.strip_suffix('\n').unwrap_or(context);
    let path = context
        .strip_prefix("https://")
        .or_else(|| context.strip_prefix("http://"))?
        .strip_prefix("w3id.org/codemeta/")?;
    let path = path.strip_prefix('v').unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    let (major, minor) = path.split_once('.')?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|ch| ch.is_ascii_digit());
    (digits(major) && digits(minor)).then_some(path)
}

fn ld<'a>(node: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    node.get(&format!("@{key}")).or_else(|| node.get(key))
}

fn strip_orcid_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let mut chars = text.chars();
    for expected in prefix.chars() {
        // Python's Unicode regex treats these characters as ASCII I and S in case-insensitive matches.
        let actual = match chars.next()? {
            '\u{0130}' | '\u{0131}' => 'i',
            '\u{017f}' => 's',
            ch => ch.to_ascii_lowercase(),
        };
        if actual != expected {
            return None;
        }
    }
    Some(chars.as_str())
}

fn orcid(value: &Value) -> Option<String> {
    // Python strip and regex whitespace also include the four information separators.
    let space = |ch: char| ch.is_whitespace() || matches!(ch, '\u{001c}'..='\u{001f}');
    let text = value.as_str()?.trim_matches(space);
    let domain = strip_orcid_prefix(text, "https://")
        .or_else(|| strip_orcid_prefix(text, "http://"))
        .unwrap_or(text);
    let domain = strip_orcid_prefix(domain, "www.").unwrap_or(domain);
    let suffix = strip_orcid_prefix(domain, "orcid.org/").unwrap_or(text);
    let id = suffix
        .trim_matches(|ch| ch == '/' || space(ch))
        .to_ascii_uppercase();
    (id.len() == 19
        && id.bytes().enumerate().all(|(i, b)| match i {
            4 | 9 | 14 => b == b'-',
            18 => b.is_ascii_digit() || b == b'X',
            _ => b.is_ascii_digit(),
        }))
    .then_some(id)
}

fn roles<'a>(file: &'a str, data: &Map<String, Value>) -> Vec<Finding<'a>> {
    let entries = ["author", "contributor"].map(|term| {
        data.get(term)
            .into_iter()
            .flat_map(items)
            .filter_map(Value::as_object)
    });
    let is_role =
        |entry: &Map<String, Value>| ld(entry, "type").and_then(Value::as_str) == Some("Role");
    if !entries.iter().cloned().flatten().any(is_role) {
        return vec![];
    }
    let people: HashSet<_> = entries
        .iter()
        .cloned()
        .flatten()
        .filter(|e| !is_role(e))
        .filter_map(|e| ld(e, "id").and_then(orcid))
        .collect();
    ["author", "contributor"]
        .into_iter()
        .zip(entries)
        .filter_map(|(term, entries)| {
            let missing: Vec<_> = entries
                .filter(|e| is_role(e))
                .filter_map(|entry| {
                    let target = entry.get("schema:author")?;
                    orcid(if let Some(node) = target.as_object() {
                        ld(node, "id")?
                    } else {
                        target
                    })
                })
                .filter(|id| !people.contains(id))
                .collect();
            (!missing.is_empty()).then(|| {
                finding(
                    file,
                    Some(term.into()),
                    "role-dangling",
                    format!(
                        "a Role points at {}, which no Person in author or contributor has",
                        missing.join(", ")
                    ),
                )
            })
        })
        .collect()
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn lint_json(file: &str, input: &str) -> Result<String, wasm_bindgen::JsError> {
    let report = lint(file, input.as_bytes());
    serde_json::to_string(&serde_json::json!({ "exit": report.exit_code(), "report": report }))
        .map_err(Into::into)
}

#[cfg(any(test, target_arch = "wasm32"))]
fn playground_report<'a>(file: &'a str, input: &str) -> Option<Report<'a>> {
    if file != "codemeta.json" && !(cfg!(feature = "writer") && file == "CITATION.cff") {
        return None;
    }

    let report = lint(file, input.as_bytes());
    // Let Python diagnose parse and scope errors where the preview is not yet equivalent.
    (!report.findings.iter().any(|f| f.rule == "unreadable")).then_some(report)
}

#[cfg(any(test, target_arch = "wasm32"))]
fn playground_batch(files: &indexmap::IndexMap<String, String>, format: &str) -> Option<Value> {
    use std::fmt::Write as _;

    if files.is_empty()
        || files.len() > 64
        || files.values().map(String::len).sum::<usize>() > 16_000_000
        || !matches!(format, "json" | "jsonl")
    {
        return None;
    }
    let reports = files
        .iter()
        .map(|(file, text)| {
            let name = file.rsplit('/').next()?;
            let supported = matches!(name, "codemeta.json" | "dataset.codemeta.json")
                || cfg!(feature = "writer") && name == "CITATION.cff";
            if !supported || file.contains('\0') {
                return None;
            }
            let report = lint(file, text.as_bytes());
            (!report.findings.iter().any(|f| f.rule == "unreadable")).then_some(report)
        })
        .collect::<Option<Vec<_>>>()?;
    if format == "json" {
        return Some(aggregate_report(reports, false));
    }
    let mut jsonl = String::new();
    for report in reports {
        let data = serde_json::to_value(report).ok()?;
        writeln!(jsonl, "{}", syntax::display_json(&data)).ok()?;
    }
    Some(serde_json::json!({ "jsonl": jsonl }))
}

/// Validate all records with Wasm or decline the whole request for the Python worker.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn try_lint_batch(files: &str, format: &str) -> Result<Option<String>, wasm_bindgen::JsError> {
    let files = serde_json::from_str(files).map_err(wasm_bindgen::JsError::from)?;
    playground_batch(&files, format)
        .map(|output| serde_json::to_string(&output))
        .transpose()
        .map_err(Into::into)
}

/// Return the playground's report JSON, or None when the existing engine should handle the input.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn try_lint_playground(
    file: &str,
    input: &str,
) -> Result<Option<String>, wasm_bindgen::JsError> {
    playground_report(file, input)
        .map(|report| serde_json::to_string(&report))
        .transpose()
        .map_err(Into::into)
}

#[cfg(test)]
mod playground_tests {
    use super::*;

    const FILE: &str = "codemeta.json";
    const VALID: &str = r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Example"}"#;

    #[test]
    fn report_matches_the_playground_wire_shape() {
        assert_eq!(
            serde_json::json!(playground_report(FILE, VALID)),
            serde_json::json!({ "file": FILE, "findings": [] })
        );
    }

    #[test]
    fn playground_batch_preserves_submission_order_for_lines_but_sorts_reports() {
        let typo = r#"{"@context":"https://w3id.org/codemeta/4.0","ex:résumé":"Example"}"#;
        let wrong_type = r#"{"@context":"https://w3id.org/codemeta/4.0","author":1}"#;
        let mut files = indexmap::IndexMap::from([
            ("z/codemeta.json".into(), typo.into()),
            ("dataset.codemeta.json".into(), wrong_type.into()),
        ]);
        let grouped = playground_batch(&files, "json").unwrap_or(Value::Null);
        assert_eq!(grouped["summary"]["files"], 2);
        assert_eq!(grouped["summary"]["errors"], 1);
        assert_eq!(grouped["findings"][0]["file"], "dataset.codemeta.json");
        let lines = playground_batch(&files, "jsonl").unwrap_or(Value::Null);
        let lines = lines["jsonl"]
            .as_str()
            .unwrap_or("")
            .lines()
            .collect::<Vec<_>>();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with(r#"{"file": "z/codemeta.json", "findings": ["#));
        assert!(lines[0].contains(r"r\u00e9sum\u00e9"));
        assert!(lines[1].starts_with(r#"{"file": "dataset.codemeta.json", "findings": ["#));
        assert!(playground_batch(&files, "sarif").is_none());
        files.insert("CITATION.cff".into(), VALID.into());
        assert!(playground_batch(&files, "json").is_none());
        files.pop();
        files.insert("codemeta.json".into(), "{".into());
        assert!(playground_batch(&files, "jsonl").is_none());
    }

    #[test]
    fn lint_error_findings_do_not_trigger_fallback() {
        let input = r#"{"@context":"https://w3id.org/codemeta/4.0","author":1}"#;
        let result = serde_json::json!(playground_report(FILE, input));
        assert_eq!(result["findings"][0]["rule"], "wrong-type");
        assert_eq!(result["findings"][0]["severity"], "error");
    }

    #[test]
    fn unsupported_inputs_use_the_existing_engine() {
        for file in [
            "CITATION.cff",
            "package.json",
            "other.json",
            "docs/codemeta.json",
        ] {
            assert!(playground_report(file, VALID).is_none());
        }
        for version in ["1.0", "5.0"] {
            assert!(playground_report(FILE, &VALID.replace("4.0", version)).is_none());
        }
        for input in ["{", "[]", "{}", "\u{feff}{}", r#"{"name":"\ud800"}"#] {
            assert!(playground_report(FILE, input).is_none());
        }
        let oversized = format!("{VALID}{}", " ".repeat(MAX_BYTES));
        let deep = format!(
            r#"{{"@context":"https://w3id.org/codemeta/4.0","author":{}0{}}}"#,
            "[".repeat(128),
            "]".repeat(128),
        );
        assert!(playground_report(FILE, &oversized).is_none());
        assert!(playground_report(FILE, &deep).is_none());
    }

    #[test]
    fn older_codemeta_versions_do_not_trigger_fallback() {
        for version in ["2.0", "3.0", "3.1"] {
            let input = VALID.replace("4.0", version);
            assert!(playground_report(FILE, &input).is_some(), "{version}");
        }
    }

    #[cfg(feature = "writer")]
    #[test]
    fn cff_readability_can_be_checked_in_writer_enabled_wasm() {
        let valid = "cff-version: 1.2.0\n";
        assert!(playground_report("CITATION.cff", valid).is_some());
        assert!(playground_report("CITATION.cff", "cff-version: 1.1.0\n").is_none());
        assert!(playground_report("CITATION.cff", "cff-version: 1.2.0\nauthors: [\n").is_none());
        assert!(
            playground_batch(
                &indexmap::IndexMap::from([
                    ("docs/CITATION.cff".into(), valid.into()),
                    (FILE.into(), VALID.into())
                ]),
                "jsonl",
            )
            .is_some()
        );
    }
}
