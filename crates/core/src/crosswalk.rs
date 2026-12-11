use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Mapping {
    schema_version: String,
    rows: Vec<Row>,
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

static PATHS: LazyLock<Result<Paths, String>> = LazyLock::new(|| load(MAPPING_3));
static PATHS_4: LazyLock<Result<Paths, String>> = LazyLock::new(|| load(MAPPING_4));

fn load(source: &str) -> Result<Paths, String> {
    let mapping: Mapping = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if mapping.schema_version.split('.').next() != Some("1") {
        return Err(format!(
            "unsupported mapping schema {}",
            mapping.schema_version
        ));
    }
    let mut paths: Paths = HashMap::new();
    for row in mapping.rows {
        if paths
            .entry(row.format)
            .or_default()
            .insert(row.term, row.path)
            .is_some()
        {
            return Err("duplicate row in the pinned mapping".into());
        }
    }
    Ok(paths)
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
    let (paths, format) = if format == "codemeta-4" {
        (&PATHS_4, "codemeta")
    } else {
        (&PATHS, format)
    };
    Ok(paths
        .as_ref()
        .map_err(Clone::clone)?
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
            Value::Number(value) => value.to_string() == expected,
            Value::Bool(value) => expected == if *value { "True" } else { "False" },
            _ => false,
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
            assert_eq!(load(reduced), load(full));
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
        for case in vectors.cases {
            assert_eq!(
                resolve(&case.document, &case.path)?,
                case.expected.iter().collect::<Vec<_>>(),
                "{}",
                case.name
            );
        }
        Ok(())
    }
}
