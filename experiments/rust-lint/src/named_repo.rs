//! The in-memory subset of repository check and write. Unsupported inputs go to the caller's full reader.

use crate::{CATALOG, Report, crosswalk, finding, json_report, lint, sync::plan_sync, writer};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

const SOURCE: &str = "CITATION.cff";
const TARGET: &str = "codemeta.json";
const CFF: &str = "cff-1.2.0";
const CODEMETA: &str = "codemeta";
const SCALARS: &[&str] = &["name", "version", "description"];

/// Check a CFF/CodeMeta pair or return a write preview. Never accesses a filesystem.
/// `None` means the request needs features that this boundary does not yet support.
pub fn try_repository_plan(operation: &str, request: &Value) -> Option<Value> {
    if !matches!(operation, "check" | "write")
        || request
            .get("source")
            .is_some_and(|source| !source.is_null() && source.as_str() != Some(SOURCE))
        || request
            .get("report_format")
            .is_some_and(|format| format.as_str() != Some("json"))
        || request
            .get("tags")
            .is_some_and(|tags| !tags.as_array().is_some_and(Vec::is_empty))
        || ["dataset_codemeta", "dataset_license"]
            .iter()
            .any(|key| request.get(key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    let files = request.get("files")?.as_object()?;
    if files.len() != 2 {
        return None;
    }
    let source = files.get(SOURCE)?.as_str()?;
    let target = files.get(TARGET)?.as_str()?;
    if [source, target].iter().any(|text| {
        let crlf = text.matches("\r\n").count();
        text.len() > crate::MAX_BYTES
            || crlf != text.matches('\r').count()
            || (crlf != 0 && crlf != text.matches('\n').count())
    }) {
        return None;
    }
    let left = cff_fields(source)?;
    let right = json_fields(target)?;
    let terms = SCALARS
        .iter()
        .copied()
        .filter(|term| left.contains(term) && right.contains_key(term))
        .collect::<Vec<_>>();
    let blank = Report {
        file: TARGET,
        findings: Vec::new(),
    };
    let (mut findings, replacement, fixed) = if terms.is_empty() {
        (blank, None, 0)
    } else {
        let plan = plan_sync(SOURCE, source, TARGET, target, &terms, operation == "write").ok()?;
        (plan.report, plan.replacement, plan.fixed)
    };

    let is_present = |term: &str| left.contains(term) || right.contains_key(term);
    if operation == "check" {
        for finding in &mut findings.findings {
            let offset = *right.get(finding.term.as_deref()?)?;
            let before = target.get(..offset)?;
            finding.line = Some(before.bytes().filter(|byte| *byte == b'\n').count() + 1);
            finding.column = Some(before.rsplit('\n').next()?.chars().count() + 1);
        }
        return report(findings, is_present);
    }

    let fixed_findings = findings.findings.len();
    if fixed_findings != fixed {
        return None;
    }
    let fixed = json_report(vec![findings])["findings"].take();
    let mut result = report(
        Report {
            file: TARGET,
            findings: Vec::new(),
        },
        is_present,
    )?;
    let result_object = result.as_object_mut()?;
    let errors = result_object.shift_remove("errors")?;
    if let Some(new_text) = replacement {
        // As in the Python preview, compare the proposed bytes again before returning them.
        json_fields(&new_text)?;
        if plan_sync(SOURCE, source, TARGET, &new_text, &terms, false)
            .ok()?
            .report
            .error_count()
            != 0
        {
            return None;
        }
        result_object.insert("written_files".into(), json!([TARGET]));
        result_object.insert("fixed".into(), json!(fixed_findings));
        let diff = patch(target, &new_text)?;
        result_object.insert("files".into(), json!({(TARGET): new_text}));
        result_object.insert("diff".into(), json!(diff));
    } else {
        result_object.insert("written_files".into(), json!([]));
        result_object.insert("fixed".into(), json!(0));
        result_object.insert("files".into(), json!({}));
        result_object.insert("diff".into(), json!(""));
    }
    result_object.insert("skipped".into(), json!([]));
    result_object.insert("unreadable".into(), json!([]));
    result_object.insert("fixed_findings".into(), fixed);
    result_object.insert("errors".into(), errors);
    // Python limits the size of its ASCII JSON response. This bound also leaves room for escapes.
    (serde_json::to_string(&result).ok()?.len() <= crate::MAX_BYTES / 6).then_some(result)
}

fn report(plan: Report<'_>, is_present: impl Fn(&str) -> bool) -> Option<Value> {
    let mut terms: Vec<_> = CATALOG
        .mismatch
        .keys()
        .filter(|term| !is_present(term))
        .collect();
    terms.sort_unstable();
    let count = terms.len();
    let mut report = json_report(vec![plan]);
    report["summary"]["files"] = json!(2);
    report["summary"]["info"] = json!(count);
    let findings = report["findings"].as_array_mut()?;
    for term in terms {
        let mut item = serde_json::to_value(finding(
            "",
            Some(term.clone()),
            "not-checked",
            "no file holds a value".into(),
        ))
        .ok()?;
        item["file"] = Value::Null;
        findings.push(item);
    }
    Some(report)
}

fn mapped_term(format: &str, key: &str) -> Option<&'static str> {
    SCALARS.iter().copied().find(|term| {
        crosswalk::path(format, term).is_ok_and(|path| path.split(" | ").any(|slot| slot == key))
    })
}

fn cff_fields(text: &str) -> Option<HashSet<&'static str>> {
    if text.starts_with('\u{feff}') || lint(SOURCE, text.as_bytes()).error_count() != 0 {
        return None;
    }
    let document = writer::parse_cff(text).ok()?;
    let mapping = document.as_mapping()?;
    let mut fields = HashSet::new();
    let mut keys = HashSet::new();
    for entry in mapping.entries() {
        let key = entry.key_node()?.as_scalar()?.as_string();
        let node = entry.value_node()?;
        let scalar = node.as_scalar()?;
        let raw = scalar.value();
        let value = scalar.as_string();
        if !keys.insert(key.clone()) || raw.contains(['\\', '\r', '\n']) || !plain_text(&value) {
            return None;
        }
        match key.as_str() {
            "cff-version" if value == "1.2.0" => {}
            "type" if value == "software" => {}
            "message" => {}
            key => {
                let term = mapped_term(CFF, key)?;
                if !scalar.is_quoted()
                    && !value.starts_with(char::is_alphabetic)
                    && !(term == "version"
                        && value.matches('.').count() == 2
                        && value.split('.').all(|part| {
                            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                        }))
                {
                    return None;
                }
                if !scalar.is_quoted()
                    && matches!(
                        value.to_ascii_lowercase().as_str(),
                        "null" | "true" | "false"
                    )
                {
                    return None;
                }
                fields.insert(term);
            }
        }
    }
    keys.contains("cff-version").then_some(fields)
}

fn json_fields(text: &str) -> Option<BTreeMap<&'static str, usize>> {
    // Only top-level string fields are admitted. The token reader preserves their original key offsets.
    let mut rest = ws(text).strip_prefix('{')?;
    let mut fields = BTreeMap::new();
    let mut keys = HashSet::new();
    loop {
        rest = ws(rest);
        let at = text.len() - rest.len();
        let key = string(&mut rest)?;
        rest = ws(ws(rest).strip_prefix(':')?);
        let value = string(&mut rest)?;
        if !keys.insert(key.clone()) {
            return None;
        }
        match key.as_str() {
            "@context" if value == "https://w3id.org/codemeta/4.0" => {}
            "@type" if value == "SoftwareSourceCode" => {}
            key if plain_text(&value) => {
                if fields.insert(mapped_term(CODEMETA, key)?, at).is_some() {
                    return None;
                }
            }
            _ => return None,
        }
        rest = ws(rest);
        if let Some(next) = rest.strip_prefix(',') {
            rest = next;
        } else {
            return (ws(rest.strip_prefix('}')?).is_empty()
                && keys.contains("@context")
                && lint(TARGET, text.as_bytes()).findings.is_empty())
            .then_some(fields);
        }
    }
}

fn ws(text: &str) -> &str {
    text.trim_start_matches([' ', '\t', '\r', '\n'])
}

fn string(rest: &mut &str) -> Option<String> {
    let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<String>();
    let value = stream.next()?.ok()?;
    *rest = rest.get(stream.byte_offset()..)?;
    Some(value)
}

fn plain_text(value: &str) -> bool {
    !value.trim().is_empty()
        && value
            .chars()
            .all(|ch| matches!(ch, '\'' | '"' | '\\') || ch.escape_debug().len() == 1)
}

fn patch(old: &str, new: &str) -> Option<String> {
    let old: Vec<_> = old.split_inclusive('\n').collect();
    let new: Vec<_> = new.split_inclusive('\n').collect();
    if old.len() != new.len() || old.len() > 128 {
        return None;
    }
    // Only emit a patch when equal lines have a unique alignment, as in a scalar substitution.
    let positions: HashMap<_, _> = old
        .iter()
        .copied()
        .enumerate()
        .map(|(i, line)| (line, i))
        .collect();
    if positions.len() != old.len()
        || new
            .iter()
            .enumerate()
            .any(|(i, line)| positions.get(line).is_some_and(|at| *at != i))
    {
        return None;
    }
    let changes: Vec<_> = old
        .iter()
        .zip(&new)
        .enumerate()
        .filter_map(|(i, (a, b))| (a != b).then_some(i))
        .collect();
    if changes.is_empty() {
        return None;
    }
    let mut result = format!("--- a/{TARGET}\n+++ b/{TARGET}\n");
    for hunk in changes.chunk_by(|a, b| b - a <= 7) {
        let start = hunk.first()?.saturating_sub(3);
        let end = (hunk.last()? + 4).min(old.len());
        let count = end - start;
        let range = if count == 1 {
            (start + 1).to_string()
        } else {
            format!("{},{count}", start + 1)
        };
        writeln!(result, "@@ -{range} +{range} @@").ok()?;
        let before = old.get(start..end)?;
        let after = new.get(start..end)?;
        let mut i = 0;
        while i < count {
            if before[i] == after[i] {
                patch_line(&mut result, ' ', before[i]);
                i += 1;
                continue;
            }
            let end = (i..count)
                .find(|j| before[*j] == after[*j])
                .unwrap_or(count);
            for line in &before[i..end] {
                patch_line(&mut result, '-', line);
            }
            for line in &after[i..end] {
                patch_line(&mut result, '+', line);
            }
            i = end;
        }
    }
    Some(result)
}

fn patch_line(out: &mut String, prefix: char, line: &str) {
    out.push(prefix);
    out.push_str(line);
    if !line.ends_with('\n') {
        out.push_str("\n\\ No newline at end of file\n");
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn try_repository_plan_json(operation: &str, request_json: &str) -> Option<String> {
    if request_json.len() > 12 * crate::MAX_BYTES {
        return None;
    }
    try_repository_plan(operation, &serde_json::from_str(request_json).ok()?)
        .map(|result| result.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE_TEXT: &str =
        "cff-version: 1.2.0\nmessage: Cite this.\ntitle: Clock study\nversion: 2.0.0\n";
    const TARGET_TEXT: &str =
        r#"{"@context":"https://w3id.org/codemeta/4.0","name":"Clock study","version":"1.0.0"}"#;

    fn request(source: &str, target: &str) -> Value {
        json!({"files": {(SOURCE): source, (TARGET): target}, "source": SOURCE, "tags": [], "report_format": "json"})
    }

    #[test]
    fn checks_and_previews_without_mutating_the_inputs() -> Result<(), &'static str> {
        let request = request(SOURCE_TEXT, TARGET_TEXT);
        let check = try_repository_plan("check", &request).ok_or("expected check")?;
        assert_eq!(check["findings"][0]["rule"], "version-mismatch");
        assert_eq!(check["findings"][0]["line"], 1);
        assert_eq!(check["findings"][0]["column"], 66);
        let preview = try_repository_plan("write", &request).ok_or("expected preview")?;
        assert_eq!(preview["summary"]["errors"], 0);
        assert_eq!(preview["fixed_findings"][0]["line"], Value::Null);
        assert_eq!(
            preview["files"][TARGET],
            TARGET_TEXT.replace("1.0.0", "2.0.0")
        );
        assert_eq!(request["files"][TARGET], TARGET_TEXT);
        assert!(
            preview["diff"]
                .as_str()
                .ok_or("diff")?
                .starts_with("--- a/codemeta.json\n+++ b/codemeta.json\n@@ -1 +1 @@\n")
        );
        Ok(())
    }

    #[test]
    fn declines_inputs_beyond_the_exact_subset() {
        let ordinary = request(SOURCE_TEXT, TARGET_TEXT);
        for (key, value) in [
            ("source", json!("codemeta.json")),
            ("tags", json!(["v2.0.0"])),
            ("report_format", json!("sarif")),
            ("dataset_codemeta", json!("dataset.codemeta.json")),
            ("dataset_license", json!("MIT")),
        ] {
            let mut unsupported = ordinary.clone();
            unsupported[key] = value;
            assert!(try_repository_plan("check", &unsupported).is_none());
            assert!(try_repository_plan("write", &unsupported).is_none());
        }
        let mut configured = ordinary.clone();
        configured["files"]["citesync.toml"] = Value::String(String::new());
        assert!(try_repository_plan("write", &configured).is_none());
        for bad in [
            "{",
            r#"{"@context":"https://w3id.org/codemeta/4.0","version":"1.0.0","version":"2.0.0"}"#,
            r#"{"@context":"https://w3id.org/codemeta/4.0","version":"1.0.0","softwareVersion":"2.0.0"}"#,
            r#"{"@context":"https://w3id.org/codemeta/4.0","identifier":"https://doi.org/10.0000/example"}"#,
            r#"{"@context":"https://w3id.org/codemeta/4.0","@type":"Dataset"}"#,
        ] {
            assert!(try_repository_plan("check", &request(SOURCE_TEXT, bad)).is_none());
        }
        let aliased = SOURCE_TEXT.replace("Clock study", "&title Clock study");
        assert!(try_repository_plan("write", &request(&aliased, TARGET_TEXT)).is_none());
    }
}
