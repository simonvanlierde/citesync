use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, OnceLock};

// The vocabulary stays raw JSON until lint asks for it: only CodeMeta lint reads it.
#[derive(Deserialize)]
struct Mapping<'a> {
    schema_version: String,
    rows: Vec<Row>,
    #[serde(borrow)]
    context_terms: &'a RawValue,
    #[serde(borrow)]
    context_types: &'a RawValue,
    #[serde(borrow)]
    class_parents: &'a RawValue,
    #[serde(borrow)]
    term_ranges: &'a RawValue,
}

/// The CodeMeta terms, types and ranges that lint checks a document against.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct Vocabulary<'a> {
    pub(crate) context_terms: HashSet<&'a str>,
    pub(crate) context_types: HashSet<&'a str>,
    pub(crate) class_parents: HashMap<&'a str, Vec<&'a str>>,
    pub(crate) term_ranges: HashMap<&'a str, Vec<&'a str>>,
}

/// One pinned mapping, parsed once: its rows by format and term, and its vocabulary on first use.
struct Pin {
    paths: Paths,
    raw: Mapping<'static>,
    vocabulary: OnceLock<Result<Vocabulary<'static>, String>>,
}

#[derive(Deserialize)]
struct Row {
    format: String,
    term: String,
    path: Option<String>,
}

type Paths = HashMap<String, HashMap<String, Option<String>>>;

/// The pinned mappings, reduced by `build.rs` to the fields the core reads.
pub(crate) const MAPPING_3: &str = include_str!(concat!(env!("OUT_DIR"), "/mapping-local.json"));
pub(crate) const MAPPING_4: &str = include_str!(concat!(env!("OUT_DIR"), "/mapping-4.0.json"));

static PIN: LazyLock<Result<Pin, String>> = LazyLock::new(|| load(MAPPING_3));
static PIN_4: LazyLock<Result<Pin, String>> = LazyLock::new(|| load(MAPPING_4));

fn load(source: &'static str) -> Result<Pin, String> {
    let mut mapping: Mapping = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if mapping.schema_version.split('.').next() != Some("1") {
        return Err(format!(
            "unsupported mapping schema {}",
            mapping.schema_version
        ));
    }
    let mut paths: Paths = HashMap::new();
    for row in std::mem::take(&mut mapping.rows) {
        if paths
            .entry(row.format)
            .or_default()
            .insert(row.term, row.path)
            .is_some()
        {
            return Err("duplicate row in the pinned mapping".into());
        }
    }
    Ok(Pin {
        paths,
        raw: mapping,
        vocabulary: OnceLock::new(),
    })
}

fn read_vocabulary(raw: &Mapping<'static>) -> Result<Vocabulary<'static>, String> {
    fn read<T: Deserialize<'static>>(raw: &'static RawValue) -> Result<T, String> {
        serde_json::from_str(raw.get()).map_err(|error| error.to_string())
    }
    Ok(Vocabulary {
        context_terms: read(raw.context_terms)?,
        context_types: read(raw.context_types)?,
        class_parents: read(raw.class_parents)?,
        term_ranges: read(raw.term_ranges)?,
    })
}

/// The vocabulary of the CodeMeta 3 or the CodeMeta 4 pin.
pub(crate) fn vocabulary(codemeta_4: bool) -> &'static Vocabulary<'static> {
    let pin = if codemeta_4 { &PIN_4 } else { &PIN };
    #[allow(clippy::expect_used)]
    let pin = pin.as_ref().expect("vendored lint vocabulary");
    #[allow(clippy::expect_used)]
    pin.vocabulary
        .get_or_init(|| read_vocabulary(&pin.raw))
        .as_ref()
        .expect("vendored lint vocabulary")
}

pub(super) fn path(format: &str, term: &str) -> Result<&'static str, String> {
    slot(format, term)?.ok_or_else(|| format!("{format} has no mapped slot for {term}"))
}

/// The slot of a person's `suffix` term (`givenName`, `@id`), relative to an entry of the
/// `role` list.
pub(super) fn person_slot(
    format: &str,
    role: &str,
    suffix: &str,
) -> Result<Option<&'static str>, String> {
    let Some(leaf) = slot(format, &format!("{role}.{suffix}"))? else {
        return Ok(None);
    };
    let list = path(format, role)?;
    Ok(leaf
        .strip_prefix(list)
        .and_then(|rest| rest.strip_prefix('.')))
}

pub(super) fn slot(format: &str, term: &str) -> Result<Option<&'static str>, String> {
    let (pin, format) = if format == "codemeta-4" {
        (&PIN_4, "codemeta")
    } else {
        (&PIN, format)
    };
    Ok(pin
        .as_ref()
        .map_err(Clone::clone)?
        .paths
        .get(format)
        .and_then(|terms| terms.get(term))
        .and_then(Option::as_deref))
}

#[cfg(test)]
pub(super) fn populated_scalar_slot<'a>(
    doc: &Value,
    path: &'a str,
) -> Result<Option<&'a str>, String> {
    scalar_slot_if(doc, path, |value| match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        _ => true,
    })
}

#[cfg(test)]
fn scalar_slot_if<'a>(
    doc: &Value,
    path: &'a str,
    accept: impl Fn(&Value) -> bool,
) -> Result<Option<&'a str>, String> {
    for alternative in path.split(" | ") {
        if alternative.contains(['[', ']', '+']) {
            return Err(format!("the path {alternative:?} is not a scalar slot"));
        }
        if scalar_at(doc, alternative).is_some_and(&accept) {
            return Ok(Some(alternative));
        }
    }
    Ok(None)
}

#[cfg(test)]
pub(super) fn scalar_at<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(doc, |parent, key| parent.get(key))
}

/// Resolve a crosswalk path with first-present alternatives, concatenated
/// paths, array expansion and string filters. Dots in filter values stay literal.
pub(super) fn resolve<'a>(root: &'a Value, path: &str) -> Result<Vec<&'a Value>, String> {
    fn segments(part: &str) -> Result<Vec<&str>, String> {
        let mut start = 0;
        let mut bracket = false;
        let mut steps = Vec::new();
        for (i, ch) in part.char_indices() {
            match ch {
                '[' if !bracket => bracket = true,
                ']' if bracket => bracket = false,
                '[' | ']' => return Err(format!("invalid crosswalk path {part:?}")),
                '.' if !bracket => {
                    steps.push(&part[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        if bracket {
            return Err(format!("invalid crosswalk path {part:?}"));
        }
        steps.push(&part[start..]);
        Ok(steps)
    }

    fn equals(value: &Value, expected: &str) -> bool {
        match value {
            Value::String(value) => value == expected,
            // A whole number compares as its digits, so 2.0 matches "2"; a fraction never matches.
            Value::Number(value) => value
                .as_i64()
                .or_else(|| {
                    value
                        .as_f64()
                        .filter(|n| n.fract() == 0.0)
                        .map(|n| n as i64)
                })
                .is_some_and(|n| n.to_string() == expected),
            Value::Bool(value) => expected == if *value { "true" } else { "false" },
            Value::Null | Value::Array(_) | Value::Object(_) => false,
        }
    }

    for alternative in path.split(" | ") {
        let mut result = Vec::new();
        for part in alternative.split(" + ") {
            let mut nodes = vec![root];
            for step in segments(part)? {
                let (key, predicate) = step
                    .split_once('[')
                    .map_or((step, None), |(key, rest)| (key, rest.strip_suffix(']')));
                if key.is_empty()
                    || key
                        .bytes()
                        .any(|byte| !byte.is_ascii_alphanumeric() && !b"_:@-".contains(&byte))
                {
                    return Err(format!("invalid crosswalk step {step:?}"));
                }
                let values = nodes.into_iter().filter_map(|node| node.get(key));
                nodes = match predicate {
                    None => values.collect(),
                    Some("") => values.filter_map(Value::as_array).flatten().collect(),
                    Some(rule) => {
                        let (field, expected) = rule
                            .split_once('=')
                            .filter(|(field, expected)| !field.is_empty() && !expected.is_empty())
                            .ok_or_else(|| format!("invalid crosswalk filter {rule:?}"))?;
                        values
                            .filter_map(Value::as_array)
                            .flatten()
                            .filter(|item| {
                                item.get(field).is_some_and(|value| {
                                    value.as_array().map_or_else(
                                        || equals(value, expected),
                                        |items| items.iter().any(|item| equals(item, expected)),
                                    )
                                })
                            })
                            .collect()
                    }
                };
            }
            result.extend(nodes);
        }
        if !result.is_empty() {
            return Ok(result);
        }
    }
    Ok(Vec::new())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn blank_primary_json_scalar_leaves_the_populated_alias() -> Result<(), String> {
        let version = path("codemeta", "version")?;
        for blank in [
            serde_json::json!(null),
            serde_json::json!(""),
            serde_json::json!([]),
        ] {
            let doc = serde_json::json!({"version": blank, "softwareVersion": "1.0.0"});
            assert_eq!(
                populated_scalar_slot(&doc, version)?,
                Some("softwareVersion")
            );
        }
        for nonblank in [
            serde_json::json!(" "),
            serde_json::json!(false),
            serde_json::json!([null]),
        ] {
            let doc = serde_json::json!({"version": nonblank, "softwareVersion": "1.0.0"});
            assert_eq!(populated_scalar_slot(&doc, version)?, Some("version"));
        }
        Ok(())
    }

    #[test]
    fn reduced_mappings_read_like_the_full_files() {
        for (reduced, full) in [
            (
                MAPPING_3,
                include_str!("../../../src/citesync/mapping-local.json"),
            ),
            (
                MAPPING_4,
                include_str!("../../../src/citesync/mapping-4.0.json"),
            ),
        ] {
            let (reduced, full) = (load(reduced), load(full));
            let (Ok(reduced), Ok(full)) = (&reduced, &full) else {
                panic!("{:?} {:?}", reduced.as_ref().err(), full.as_ref().err());
            };
            assert_eq!(reduced.paths, full.paths);
            assert_eq!(read_vocabulary(&reduced.raw), read_vocabulary(&full.raw));
        }
    }

    #[test]
    fn resolves_the_pinned_mapping_vectors() -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Deserialize)]
        struct Vector {
            name: String,
            path: String,
            document: Value,
            expected: Vec<Value>,
        }
        #[derive(Deserialize)]
        struct Vectors {
            cases: Vec<Vector>,
        }
        let vectors: Vectors =
            serde_json::from_str(include_str!("../../../src/citesync/mapping-vectors.json"))?;
        let failures: Vec<_> = vectors
            .cases
            .iter()
            .filter(|case| {
                resolve(&case.document, &case.path).ok()
                    != Some(case.expected.iter().collect::<Vec<_>>())
            })
            .map(|case| case.name.as_str())
            .collect();
        assert!(failures.is_empty(), "{failures:#?}");
        Ok(())
    }
}
