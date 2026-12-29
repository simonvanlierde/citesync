//! Standalone v1 lint reports. File owners and project policy belong to the planner.

mod cff_lint;
mod syntax;
mod terms;

use crate::Rule;
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;

use crate::crosswalk::{Vocabulary, vocabulary};

struct RuleDoc {
    rule: &'static str,
    severity: &'static str,
    summary: &'static str,
    help: &'static str,
    url: String,
}

static RULES: LazyLock<IndexMap<&'static str, RuleDoc>> = LazyLock::new(|| {
    // The v1 registry preserves the published descriptions. Project diagnostics are separate.
    // Sections under "Retired rules" only keep old report links working.
    let docs = include_str!("../../../docs/rules.md");
    let live = docs
        .split_once("\n## Retired rules\n")
        .map_or(docs, |(live, _)| live);
    live.split("\n## ")
        .skip(1)
        .filter_map(|section| {
            let (rule, rest) = section.split_once("\n\n")?;
            let (summary, rest) = rest.split_once(" Severity: ")?;
            let (severity, rest) = rest.split_once(".\n\n")?;
            let (_, help) = rest.rsplit_once("\n\nTo fix: ")?;
            Some((
                rule,
                RuleDoc {
                    rule,
                    severity,
                    summary,
                    help: help.trim_end(),
                    url: format!("https://simonvanlierde.com/citesync/docs/rules/#{rule}"),
                },
            ))
        })
        .collect()
});

struct Report<'a> {
    file: &'a str,
    findings: Vec<Finding<'a>>,
}

#[derive(Serialize)]
struct Finding<'a> {
    file: &'a str,
    term: Option<String>,
    rule: Rule,
    message: String,
    severity: &'static str,
    help: &'static str,
    url: String,
    line: Option<usize>,
    column: Option<usize>,
}

fn severity_of(rule: Rule) -> &'static str {
    RULES.get(rule.id()).map_or("error", |rule| rule.severity)
}

fn finding<'a>(file: &'a str, term: Option<String>, rule: Rule, message: String) -> Finding<'a> {
    let details = RULES.get(rule.id());
    Finding {
        file,
        term,
        rule,
        message,
        severity: severity_of(rule),
        help: details.map_or("", |rule| rule.help),
        url: format!("https://simonvanlierde.com/citesync/docs/rules/#{rule}"),
        line: None,
        column: None,
    }
}

/// The shapes of a lint report: the v1 JSON envelope, one `{file, findings}` line per file,
/// or SARIF 2.1.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportFormat {
    Json,
    Jsonl,
    Sarif,
}

impl std::str::FromStr for ReportFormat {
    type Err = String;

    fn from_str(format: &str) -> Result<Self, String> {
        match format {
            "json" => Ok(Self::Json),
            "jsonl" => Ok(Self::Jsonl),
            "sarif" => Ok(Self::Sarif),
            _ => Err("format must be json, jsonl or sarif".into()),
        }
    }
}

impl Finding<'_> {
    /// About the bytes it takes in a JSON report, before escaping.
    fn size(&self) -> usize {
        // The keys, severity, rule and position take about 150 bytes.
        150 + self.file.len()
            + self.term.as_ref().map_or(0, String::len)
            + self.message.len()
            + self.help.len()
            + self.url.len()
    }
}

/// The bytes of term findings a report may still hold, and the rule of each finding it left out.
struct Budget {
    left: usize,
    omitted: Vec<Rule>,
}

/// Lint each `(label, filename hint, bytes)` file. The hint selects the parser and defaults to
/// codemeta.json; the label is what findings name. Findings are sorted by file, rule and term,
/// and a repeat with the same message is dropped. JSON Lines comes back as
/// `{"jsonl": text}`, with the files in the order given.
pub fn validate<'a, B: AsRef<[u8]>>(
    files: impl IntoIterator<Item = (&'a str, Option<&'a str>, B)>,
    format: ReportFormat,
    version: &str,
) -> Value {
    validate_within(files, format, version, usize::MAX)
}

/// [`validate`] with at most about `limit` bytes of CodeMeta key findings, for a caller that
/// shares its memory between requests. A document can yield far more of these than its own size,
/// as each repeats the label and the key path; the other rules give a few findings per file. The
/// summary still counts what is left out, and `omitted` says how many: in the summary, on the JSON
/// Lines record of the file, or in the properties of the SARIF run.
pub fn validate_within<'a, B: AsRef<[u8]>>(
    files: impl IntoIterator<Item = (&'a str, Option<&'a str>, B)>,
    format: ReportFormat,
    version: &str,
    limit: usize,
) -> Value {
    let mut budget = Budget {
        left: limit,
        omitted: Vec::new(),
    };
    let reports: Vec<_> = files
        .into_iter()
        .map(|(label, filename, bytes)| {
            let before = budget.omitted.len();
            let mut report = lint_file(
                label,
                filename.unwrap_or("codemeta.json"),
                bytes.as_ref(),
                filename.is_some(),
                &mut budget,
            );
            debug_assert_eq!(report.file, label);
            sort(&mut report.findings);
            (report, budget.omitted.len() - before)
        })
        .collect();
    let count = reports.len();
    if format == ReportFormat::Jsonl {
        let lines: String = reports
            .iter()
            .map(|(report, omitted)| {
                let mut line = json!({"file": report.file, "findings": report.findings});
                if *omitted > 0 {
                    line["omitted"] = json!(omitted);
                }
                line.to_string() + "\n"
            })
            .collect();
        return json!({ "jsonl": lines });
    }
    let mut findings: Vec<_> = reports
        .into_iter()
        .flat_map(|(report, _)| report.findings)
        .collect();
    sort(&mut findings);
    if format == ReportFormat::Sarif {
        let mut log = sarif(&findings, version);
        if !budget.omitted.is_empty() {
            log["runs"][0]["properties"] = json!({"omitted": budget.omitted.len()});
        }
        return log;
    }
    let total = |severity| {
        findings
            .iter()
            .map(|finding| finding.severity)
            .chain(budget.omitted.iter().map(|rule| severity_of(*rule)))
            .filter(|&found| found == severity)
            .count()
    };
    let mut report = json!({
        "schema_version": 1,
        "tool": {"name": "citesync", "version": version},
        "summary": {"files": count, "errors": total("error"), "warnings": total("warning"), "info": total("info")},
        "findings": findings,
        "errors": []
    });
    if !budget.omitted.is_empty() {
        report["summary"]["omitted"] = json!(budget.omitted.len());
    }
    report
}

fn sort(findings: &mut Vec<Finding<'_>>) {
    fn key<'a>(finding: &'a Finding<'_>) -> (&'a str, &'static str, &'a Option<String>, &'a str) {
        let Finding {
            file,
            rule,
            term,
            message,
            ..
        } = finding;
        (file, rule.id(), term, message)
    }
    findings.sort_by(|a, b| key(a).cmp(&key(b)));
    findings.dedup_by(|a, b| key(a) == key(b));
}

fn sarif(findings: &[Finding<'_>], version: &str) -> Value {
    let level = |severity: &str| if severity == "info" { "note" } else { severity }.to_owned();
    let results: Vec<_> = findings
        .iter()
        .filter(|finding| !finding.file.is_empty())
        .map(|finding| {
            let path = sarif_path(finding.file);
            let uri = if path.starts_with('/') {
                format!("file://{path}")
            } else {
                path
            };
            let mut location = json!({"artifactLocation": {"uri": uri}});
            if let Some(line) = finding.line.filter(|line| *line > 0) {
                location["region"] =
                    json!({"startLine": line, "startColumn": finding.column.unwrap_or(1)});
            }
            let text = match &finding.term {
                Some(term) if !term.is_empty() => format!("{term}: {}", finding.message),
                _ => finding.message.clone(),
            };
            json!({
                "ruleId": finding.rule,
                "level": level(finding.severity),
                "message": {"text": text},
                "locations": [{"physicalLocation": location}],
            })
        })
        .collect();
    let mut ids: Vec<_> = findings
        .iter()
        .filter(|finding| !finding.file.is_empty())
        .map(|finding| finding.rule)
        .collect();
    ids.sort_by_key(|rule| rule.id());
    ids.dedup();
    let rules: Vec<_> = ids
        .into_iter()
        .map(|rule| {
            let doc = RULES.get(rule.id());
            let help = findings
                .iter()
                .find(|finding| finding.rule == rule)
                .map_or("", |finding| finding.help);
            json!({
                "id": rule,
                "shortDescription": {"text": doc.map_or(rule.id(), |doc| doc.summary)},
                "helpUri": doc.map(|doc| &doc.url),
                "help": {"text": help},
                "defaultConfiguration": {"level": level(doc.map_or("warning", |doc| doc.severity))},
            })
        })
        .collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {
                "name": "citesync",
                "version": version,
                "informationUri": "https://github.com/simonvanlierde/citesync",
                "rules": rules,
            }},
            "columnKind": "unicodeCodePoints",
            "results": results,
        }],
    })
}

/// A SARIF artifact URI: each path segment percent-encoded as JavaScript's `encodeURIComponent`
/// does, so `#` and spaces in a pasted filename stay part of the path.
fn sarif_path(path: &str) -> String {
    let mut uri = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

pub fn rules(version: &str) -> Value {
    let rules: Vec<_> = RULES.values().map(|rule| json!({
        "rule": rule.rule, "severity": rule.severity, "summary": rule.summary, "url": rule.url,
    })).collect();
    json!({
        "schema_version": 1,
        "tool": {"name": "citesync", "version": version},
        "rules": rules,
        "errors": []
    })
}

fn unreadable(file: &str, message: impl Into<String>) -> Report<'_> {
    Report {
        file,
        findings: vec![finding(file, None, Rule::Unreadable, message.into())],
    }
}

/// Parse CFF text as lint does, so every CFF reader refuses what lint refuses.
pub(crate) fn cff_document(text: &str) -> Result<yaml_edit::Document, String> {
    cff_lint::lint("CITATION.cff", text, &["1.2.0"], true).map_err(|report| {
        report.findings.into_iter().next().map_or_else(
            || "unreadable CFF".into(),
            |finding| match finding.line {
                Some(line) => format!("line {line}: {}", finding.message),
                None => finding.message,
            },
        )
    })
}

fn lint_file<'a>(
    file: &'a str,
    filename: &str,
    input: &[u8],
    file_input: bool,
    budget: &mut Budget,
) -> Report<'a> {
    if input.len() > crate::MAX_BYTES {
        return unreadable(file, "use a metadata file smaller than 1 MB");
    }
    let input = match std::str::from_utf8(input) {
        Ok(input) => input,
        Err(err) => return unreadable(file, format!("not UTF-8 at byte {}", err.valid_up_to())),
    };
    let name = crate::format::basename(filename);
    let format = crate::format::id(name);
    if format == Some(crate::format::CFF) {
        return match cff_lint::lint(file, input, &["1.2.0"], true) {
            Ok(doc) => Report {
                file,
                findings: omitted_orcids(file, crate::metadata::cff_record(&doc)),
            },
            Err(report) => report,
        };
    }
    // Inherited Cargo fields need the workspace, which a standalone lint does not have: read the rest.
    if format == Some("cargo") {
        let mut doc = match toml::from_str::<toml::Table>(input.trim_start_matches('\u{feff}')) {
            Ok(doc) => doc,
            Err(error) => return unreadable(file, crate::project::toml_error(&error)),
        };
        let Some(package) = doc.get_mut("package").and_then(toml::Value::as_table_mut) else {
            return Report {
                file,
                findings: Vec::new(),
            };
        };
        package
            .retain(|_, value| value.get("workspace").and_then(toml::Value::as_bool) != Some(true));
        let own = toml::to_string(&doc).unwrap_or_default();
        return match crate::metadata::read(name, own.as_bytes(), None, None) {
            Ok(metadata) => Report {
                file,
                findings: omitted_orcids(file, Ok(metadata)),
            },
            Err(message) => unreadable(file, message),
        };
    }
    if format.is_some() && name != "codemeta.json" {
        return match crate::metadata::read(name, input.as_bytes(), None, None) {
            Ok(metadata) => Report {
                file,
                findings: (format == Some("pkg-info"))
                    .then(|| crate::core_metadata::omitted(input))
                    .flatten()
                    .map(|why| {
                        finding(
                            file,
                            Some("license".into()),
                            Rule::MetadataOmitted,
                            why.into(),
                        )
                    })
                    .into_iter()
                    .chain(omitted_orcids(file, Ok(metadata)))
                    .collect(),
            },
            Err(message) => unreadable(file, message),
        };
    }
    if crate::format::read_only(name) {
        return Report {
            file,
            findings: vec![Finding {
                help: "Use a supported metadata format.",
                ..finding(
                    file,
                    None,
                    Rule::Unreadable,
                    "unsupported metadata format".into(),
                )
            }],
        };
    }
    if input.starts_with('\u{feff}') {
        return unreadable(
            file,
            "starts with a byte order mark: save it as UTF-8 without one",
        );
    }
    let normalized;
    let input = if file_input && input.contains('\r') {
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
    let Some(context) = data.get("@context") else {
        return unreadable(file, "has no @context, so it isn't CodeMeta");
    };
    let active = active_context(context);
    let version = codemeta_versions(context).next();
    let vocab = active.iter().rev().find_map(|item| item.get("@vocab"));
    let schema = vocab.and_then(Value::as_str).is_some_and(is_schema);
    let vocabulary = match version {
        // The pinned export has no 2.0 vocabulary. Context and Role findings still apply.
        Some("2.0") => None,
        Some("3.0" | "3.1") => Some(vocabulary(false)),
        Some("4.0") => Some(vocabulary(true)),
        None if schema => Some(vocabulary(true)),
        _ => return unreadable(file, "only CodeMeta 2.0, 3.0, 3.1 and 4.0 are supported"),
    };

    let mut findings = Vec::new();
    if version.is_none() {
        findings.push(finding(
            file,
            Some("@context".into()),
            Rule::ContextNotCodemeta,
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
            Rule::ContextPrefixMismatch,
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
            budget,
        ));
    }
    findings.extend(roles(file, data));
    let read = crate::metadata::read(name, input.as_bytes(), Some("codemeta"), None);
    // check and export refuse what the reader refuses, so lint must not pass it.
    if let Err(message) = &read {
        findings.push(finding(file, None, Rule::Unreadable, message.clone()));
    }
    findings.extend(omitted_orcids(file, read));
    Report { file, findings }
}

/// ORCID slot values that check does not read as an ORCID iD, which it skips silently.
fn omitted_orcids(
    file: &str,
    metadata: Result<crate::metadata::Metadata, String>,
) -> Vec<Finding<'_>> {
    // The caller reports a file the reader rejects.
    let Ok(metadata) = metadata else {
        return Vec::new();
    };
    metadata
        .omitted
        .into_iter()
        .map(|(role, values)| {
            let values: Vec<_> = values.iter().map(|value| format!("{value:?}")).collect();
            finding(
                file,
                Some(role.into()),
                Rule::MetadataOmitted,
                format!("not read as an ORCID iD: {}", values.join(", ")),
            )
        })
        .collect()
}

fn items(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
}

fn is_schema(iri: &str) -> bool {
    matches!(iri, "http://schema.org/" | "https://schema.org/")
}

pub(super) fn codemeta_versions(context: &Value) -> impl Iterator<Item = &str> {
    active_context(context).iter().filter_map(version_of)
}

fn active_context(context: &Value) -> &[Value] {
    let items = items(context);
    &items[items.iter().rposition(Value::is_null).map_or(0, |i| i + 1)..]
}

fn version_of(item: &Value) -> Option<&str> {
    let context = item.as_str()?;
    if context == "https://doi.org/10.5063/schema/codemeta-2.0" {
        return Some("2.0");
    }
    let path = codemeta_path(context)?;
    let (major, minor) = path.split_once('.')?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|ch| ch.is_ascii_digit());
    (digits(major) && digits(minor)).then_some(path)
}

fn codemeta_path(context: &str) -> Option<&str> {
    let context = context.strip_suffix('\n').unwrap_or(context);
    let path = context
        .strip_prefix("https://")
        .or_else(|| context.strip_prefix("http://"))?
        .strip_prefix("w3id.org/codemeta/")?;
    let path = path.strip_prefix('v').unwrap_or(path);
    Some(path.strip_suffix('/').unwrap_or(path))
}

fn ld<'a>(node: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    node.get(&format!("@{key}")).or_else(|| node.get(key))
}

fn orcid(value: &Value) -> Option<String> {
    value.as_str().and_then(crate::ids::orcid)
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
                    Rule::RoleDangling,
                    format!(
                        "a Role points at {}, which no Person in author or contributor has",
                        missing.join(", ")
                    ),
                )
            })
        })
        .collect()
}
