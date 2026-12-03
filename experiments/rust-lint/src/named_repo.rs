//! The in-memory subset of repository check, write and init. Other requests go to the full reader.

use crate::{
    CATALOG, Report, crosswalk, finding, json_report, lint, people::AuthorSlots, sync::plan_sync,
    writer,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use unicode_normalization::UnicodeNormalization;

const SOURCE: &str = "CITATION.cff";
const TARGET: &str = "codemeta.json";
const CFF: &str = "cff-1.2.0";
const CODEMETA: &str = "codemeta";
const SCALARS: &[&str] = &["name", "version", "description"];
type CffFields = HashSet<&'static str>;
type JsonFields = BTreeMap<&'static str, usize>;

/// Check a CFF/CodeMeta pair or preview a write or initial CFF file without accessing a filesystem.
/// `None` means the request needs features that this boundary does not yet support.
pub fn try_repository_plan(operation: &str, request: &Value) -> Option<Value> {
    if !matches!(operation, "check" | "write" | "init")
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
    let target = files.get(TARGET)?.as_str()?;
    if operation == "init" {
        if files.len() != 1 || request.get("source")?.as_str() != Some(TARGET) {
            return None;
        }
        return preview_init(target);
    }
    if files.len() != 2
        || request
            .get("source")
            .is_some_and(|source| !source.is_null() && source.as_str() != Some(SOURCE))
    {
        return None;
    }
    let source = files.get(SOURCE)?.as_str()?;
    let checking = operation == "check";
    let (left, right) = pair_fields(source, target, checking)?;
    let terms = SCALARS
        .iter()
        .copied()
        .chain(checking.then_some("author"))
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
    if checking {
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
        json_fields(&new_text, false)?;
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
    bounded_report(result)
}

fn preview_init(input: &str) -> Option<Value> {
    if input.len() > crate::MAX_BYTES || !lint(TARGET, input.as_bytes()).findings.is_empty() {
        return None;
    }
    let object = serde_json::from_str::<Value>(input).ok()?;
    let data = object.as_object()?;
    if data.get("@context")?.as_str()? != "https://w3id.org/codemeta/4.0"
        || data.get("@type")?.as_str()? != "SoftwareSourceCode"
    {
        return None;
    }
    let mapped_authors = crosswalk::path(CODEMETA, "author").ok()?;
    let authors = mapped_authors.strip_suffix("[]")?;
    let leaf = |term| {
        crosswalk::path(CODEMETA, term)
            .ok()?
            .strip_prefix(mapped_authors)?
            .strip_prefix('.')
    };
    let kind = leaf("author.resourceType")?;
    let given = leaf("author.givenName")?;
    let family = leaf("author.familyName")?;
    let id = leaf("author.@id")?;
    let people = data.get(authors)?.as_array()?;
    if people.is_empty() {
        return None;
    }
    for item in people {
        let person = item.as_object()?;
        if person.get(kind)?.as_str() != Some("Person")
            || !plain_yaml(person.get(family)?.as_str()?)
        {
            return None;
        }
        for (key, value) in person {
            let supported = match key.as_str() {
                key if key == kind || key == family => true,
                key if key == given => plain_yaml(value.as_str()?),
                key if key == id => {
                    let bare = crate::orcid(value)?;
                    value.as_str()? == format!("https://orcid.org/{bare}")
                }
                _ => false,
            };
            if !supported {
                return None;
            }
        }
    }
    let mut present = HashSet::new();
    for (key, value) in data {
        if key == "@context" || key == "@type" || key == authors {
            continue;
        }
        let term = mapped_term(CODEMETA, key)?;
        let value = value.as_str()?;
        if !present.insert(term)
            || !(if term == "version" {
                dotted_version(value)
            } else {
                plain_yaml(value)
            })
        {
            return None;
        }
    }
    let citation = crate::init_cff::init_cff(input).ok()?;
    if !citation.skipped.is_empty() {
        return None;
    }
    let count = citation.text.lines().count();
    let mut diff = format!("--- /dev/null\n+++ b/{SOURCE}\n@@ -0,0 +1,{count} @@\n");
    for line in citation.text.split_inclusive('\n') {
        patch_line(&mut diff, '+', line);
    }
    let base = json_report(Vec::new());
    bounded_report(json!({
        "schema_version": base["schema_version"],
        "tool": base["tool"],
        "written": SOURCE,
        "skipped": [],
        "name_splits": [],
        "notes": [],
        "files": {(SOURCE): citation.text},
        "diff": diff,
        "errors": []
    }))
}

pub(crate) fn plain_yaml(value: &str) -> bool {
    // Restrict generated text to the scalars both serializers emit without quoting.
    if value.len() > 4096
        || !value.starts_with(char::is_alphabetic)
        || !value.nfc().eq(value.chars())
        || !value
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '.' | '_' | '-'))
    {
        return false;
    }
    let clean = value.split_whitespace().collect::<Vec<_>>().join(" ");
    yaml_edit::ScalarValue::string(&clean).to_yaml_string() == clean
}

pub(crate) fn dotted_version(value: &str) -> bool {
    value.matches('.').count() == 2
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn bounded_report(result: Value) -> Option<Value> {
    // Python limits the size of its ASCII JSON response. This bound also leaves room for escapes.
    (serde_json::to_string(&result).ok()?.len() <= crate::MAX_BYTES / 6).then_some(result)
}

fn report(plan: Report<'_>, is_present: impl Fn(&str) -> bool) -> Option<Value> {
    let mut report = json_report(vec![plan]);
    report["summary"]["files"] = json!(2);
    append_absent_notes(&mut report, is_present)?;
    Some(report)
}

/// Add absence notes only when the named check can account for both documents' fields.
#[cfg(not(target_arch = "wasm32"))]
pub fn add_check_absence_notes(report: &mut Value, source: &str, target: &str) -> Option<()> {
    let (left, right) = pair_fields(source, target, true)?;
    append_absent_notes(report, |term| {
        left.contains(term) || right.contains_key(term)
    })
}

fn pair_fields(source: &str, target: &str, check_authors: bool) -> Option<(CffFields, JsonFields)> {
    if [source, target].iter().any(|text| {
        let crlf = text.matches("\r\n").count();
        text.len() > crate::MAX_BYTES
            || crlf != text.matches('\r').count()
            || (crlf != 0 && crlf != text.matches('\n').count())
    }) {
        return None;
    }
    Some((
        cff_fields(source, check_authors)?,
        json_fields(target, check_authors)?,
    ))
}

fn append_absent_notes(report: &mut Value, is_present: impl Fn(&str) -> bool) -> Option<()> {
    let mut terms: Vec<_> = CATALOG
        .mismatch
        .keys()
        .filter(|term| !is_present(term))
        .collect();
    terms.sort_unstable();
    let notes = terms
        .into_iter()
        .map(|term| {
            let mut item = serde_json::to_value(finding(
                "",
                Some(term.clone()),
                "not-checked",
                "no file holds a value".into(),
            ))
            .ok()?;
            item["file"] = Value::Null;
            Some(item)
        })
        .collect::<Option<Vec<_>>>()?;
    let count = report["summary"]["info"].as_u64()? + notes.len() as u64;
    report["findings"].as_array_mut()?.extend(notes);
    report["summary"]["info"] = json!(count);
    Some(())
}

fn mapped_term(format: &str, key: &str) -> Option<&'static str> {
    SCALARS.iter().copied().find(|term| {
        crosswalk::path(format, term).is_ok_and(|path| path.split(" | ").any(|slot| slot == key))
    })
}

fn check_author(slots: AuthorSlots, author: &Map<String, Value>) -> bool {
    // Both comparators agree on ASCII split names. One given-name token also
    // keeps distinct splits from looking identical in mismatch messages.
    let name = |key| {
        author.get(key).and_then(Value::as_str).filter(|name| {
            !name.trim().is_empty()
                && name.bytes().all(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, b' ' | b'\'' | b'.' | b'-')
                })
        })
    };
    if !name(slots.given).is_some_and(|given| !given.contains(' ')) || name(slots.family).is_none()
    {
        return false;
    }
    let kind = slots.kind.and_then(|key| author.get(key));
    if kind.is_some_and(|value| value.as_str() != Some("Person")) {
        return false;
    }
    let orcid = author.get(slots.id);
    if let Some(value) = orcid {
        let bare = value
            .as_str()
            .and_then(|id| id.strip_prefix("https://orcid.org/"));
        if bare.is_none() || crate::orcid(value).as_deref() != bare {
            return false;
        }
    }
    author.len() == 2 + usize::from(kind.is_some()) + usize::from(orcid.is_some())
}

fn check_cff_authors(slots: AuthorSlots, node: &yaml_edit::YamlNode) -> Option<()> {
    let list = node.as_sequence()?;
    if list.is_empty() || list.is_flow_style() {
        return None;
    }
    for author in list.values() {
        let mapping = author.as_mapping()?;
        if mapping.is_flow_style() {
            return None;
        }
        let mut fields = Map::new();
        for entry in mapping.entries() {
            let key = entry.key_node()?.as_scalar()?.as_string();
            let node = entry.value_node()?;
            let scalar = node.as_scalar()?;
            if scalar.is_null()
                || scalar.value().contains(['\\', '\r', '\n'])
                || fields.insert(key, scalar.as_string().into()).is_some()
            {
                return None;
            }
        }
        if !check_author(slots, &fields) {
            return None;
        }
    }
    Some(())
}

fn cff_fields(text: &str, check_authors: bool) -> Option<CffFields> {
    // yaml-edit and ruamel can disagree on what ends a comment or starts a token.
    if text.chars().any(|ch| match ch {
        '\r' | '\n' => false,
        '\u{2028}' | '\u{2029}' | '\u{feff}' => true,
        _ => ch.is_control(),
    }) || lint(SOURCE, text.as_bytes()).error_count() != 0
    {
        return None;
    }
    let document = writer::parse_cff(text).ok()?;
    let mapping = document.as_mapping()?;
    let authors = check_authors.then(|| AuthorSlots::load(CFF).ok()).flatten();
    let mut fields = HashSet::new();
    let mut keys = HashSet::new();
    for entry in mapping.entries() {
        let key = entry.key_node()?.as_scalar()?.as_string();
        let node = entry.value_node()?;
        if !keys.insert(key.clone()) {
            return None;
        }
        if let Some(slots) = authors.filter(|slots| key == slots.list) {
            check_cff_authors(slots, &node)?;
            fields.insert("author");
            continue;
        }
        let scalar = node.as_scalar()?;
        let raw = scalar.value();
        let value = scalar.as_string();
        if raw.contains(['\\', '\r', '\n']) || !plain_text(&value) {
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
                    && !(term == "version" && dotted_version(&value))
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

fn json_fields(text: &str, check_authors: bool) -> Option<JsonFields> {
    // The token reader preserves the original key offsets, including the author list's key.
    let mut rest = ws(text).strip_prefix('{')?;
    let authors = check_authors
        .then(|| AuthorSlots::load(CODEMETA).ok())
        .flatten();
    let mut fields = BTreeMap::new();
    let mut keys = HashSet::new();
    loop {
        rest = ws(rest);
        let at = text.len() - rest.len();
        let key = read_json::<String>(&mut rest)?;
        rest = ws(ws(rest).strip_prefix(':')?);
        if !keys.insert(key.clone()) {
            return None;
        }
        if let Some(slots) = authors.filter(|slots| key == slots.list) {
            let people: Vec<Map<String, Value>> = read_json(&mut rest)?;
            if people.is_empty() || !people.iter().all(|person| check_author(slots, person)) {
                return None;
            }
            fields.insert("author", at);
        } else {
            let value = read_json::<String>(&mut rest)?;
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

fn read_json<T: DeserializeOwned>(rest: &mut &str) -> Option<T> {
    let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<T>();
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
        let updated = TARGET_TEXT.replace("1.0.0", "2.0.0");
        assert_eq!(
            preview["diff"],
            format!(
                "--- a/{TARGET}\n+++ b/{TARGET}\n@@ -1 +1 @@\n-{TARGET_TEXT}\n\\ No newline at end of file\n+{updated}\n\\ No newline at end of file\n"
            )
        );
        Ok(())
    }

    #[test]
    fn previews_initial_cff_only_for_explicit_software_and_structured_authors()
    -> Result<(), &'static str> {
        let init_input = json!({
            "@context": "https://w3id.org/codemeta/4.0", "@type": "SoftwareSourceCode", "name": "Clock study",
            "author": [{"@type": "Person", "givenName": "Jordan", "familyName": "Example"}]
        });
        let init_request =
            |record: &Value| json!({"files": {(TARGET): record.to_string()}, "source": TARGET});
        let ordinary = init_request(&init_input);
        let expected = concat!(
            "cff-version: 1.2.0\nmessage: If you use this software, please cite it as below.\n",
            "type: software\ntitle: Clock study\nauthors:\n  - given-names: Jordan\n    family-names: Example\n"
        );
        let preview = try_repository_plan("init", &ordinary).ok_or("expected init")?;
        assert_eq!(preview["written"], SOURCE);
        assert_eq!(preview["files"][SOURCE], expected);
        assert_eq!(preview["name_splits"], json!([]));
        assert_eq!(preview["skipped"], json!([]));
        for (key, value) in [
            ("@type", json!("Dataset")),
            ("name", json!("An ambiguous title: section two")),
            (
                "author",
                json!([{"@type": "Person", "name": "Jordan Example"}]),
            ),
            (
                "author",
                json!([{"@type": "Person", "familyName": "Example", "affiliation": "Example lab"}]),
            ),
            ("datePublished", json!("2026-01-01")),
        ] {
            let mut unsupported = init_input.clone();
            unsupported[key] = value;
            assert!(try_repository_plan("init", &init_request(&unsupported)).is_none());
        }
        let mut existing = ordinary.clone();
        existing["files"][SOURCE] = json!(SOURCE_TEXT);
        assert!(try_repository_plan("init", &existing).is_none());
        let mut unnamed = ordinary;
        unnamed["source"] = Value::Null;
        assert!(try_repository_plan("init", &unnamed).is_none());
        Ok(())
    }

    #[test]
    fn declines_inputs_beyond_the_exact_subset() {
        let ordinary = request(SOURCE_TEXT, TARGET_TEXT);
        let explicit = TARGET_TEXT.replacen('{', r#"{"@type":"SoftwareSourceCode","#, 1);
        assert!(try_repository_plan("check", &request(SOURCE_TEXT, &explicit)).is_some());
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
