use serde_json::{Map, Value};

const DATASET: &str = "https://schema.org/Dataset";

fn active_context(data: &Map<String, Value>) -> &[Value] {
    let context = data.get("@context").map_or(&[][..], crate::items);
    context.rsplit(|item| item.is_null()).next().unwrap_or(&[])
}

pub(super) fn version(data: &Map<String, Value>) -> Option<&str> {
    active_context(data).iter().find_map(crate::version_of)
}

pub(super) fn update_context(data: &mut Map<String, Value>, version: &str) {
    let iri = Value::String(format!("https://w3id.org/codemeta/{version}"));
    if let Some(Value::Array(current)) = data.get_mut("@context") {
        for item in current {
            if crate::version_of(item).is_some() {
                *item = iri.clone();
            }
        }
    } else {
        data.insert("@context".into(), iri);
    }
}

fn definition(value: &Value) -> Option<&str> {
    (if value.is_object() {
        value.get("@id")?
    } else {
        value
    })
    .as_str()
}

pub(super) fn type_key(data: &Map<String, Value>) -> &'static str {
    if data.contains_key("@type") || !data.contains_key("type") {
        return "@type";
    }
    let mut alias = Some("@type");
    if let Some(value) = data.get("@context") {
        for item in crate::items(value) {
            if item.is_null() {
                alias = None;
            } else if crate::version_of(item).is_some() {
                alias = Some("@type");
            } else if let Some(held) = item.get("type") {
                alias = definition(held);
            }
        }
    }
    if alias == Some("@type") {
        "type"
    } else {
        "@type"
    }
}

fn expand(value: &str, schema: Option<&str>) -> String {
    if let Some((suffix, schema)) = value.strip_prefix("schema:").zip(schema) {
        format!("{schema}{suffix}")
    } else {
        value.into()
    }
}

pub(super) fn is_dataset(data: &Map<String, Value>) -> bool {
    let (mut schema, mut vocab, mut alias) = (None, None, None);
    for item in active_context(data) {
        if let Some(version) = crate::version_of(item) {
            schema = Some(
                if version == "4.0" {
                    "https://schema.org/"
                } else {
                    "http://schema.org/"
                }
                .into(),
            );
        } else if let Some(item) = item.as_object() {
            if let Some(value) = item.get("schema") {
                schema = if value.is_object() && value.get("@prefix") != Some(&Value::Bool(true)) {
                    None
                } else {
                    definition(value).map(|value| expand(value, schema.as_deref()))
                };
            }
            if let Some(value) = item.get("@vocab") {
                vocab = definition(value).map(|value| expand(value, schema.as_deref()));
            }
            if let Some(value) = item.get("Dataset") {
                alias = Some(definition(value).map(|value| expand(value, schema.as_deref())));
            }
        } else {
            schema = None;
            vocab = None;
            alias = None;
        }
    }
    data.get(type_key(data))
        .into_iter()
        .flat_map(crate::items)
        .filter_map(Value::as_str)
        .any(|kind| {
            let iri = if kind == "Dataset" {
                alias
                    .clone()
                    .unwrap_or_else(|| vocab.as_deref().map(|value| format!("{value}Dataset")))
            } else {
                Some(expand(kind, schema.as_deref()))
            };
            matches!(iri.as_deref(), Some(DATASET | "http://schema.org/Dataset"))
        })
}

pub(super) fn mark_dataset(data: &mut Map<String, Value>) {
    let key = type_key(data);
    let iri = Value::String(DATASET.into());
    if let Some(Value::Array(types)) = data.get_mut(key) {
        types.push(iri);
    } else {
        data.insert(key.into(), iri);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolves_dataset_only_under_active_supported_definitions() {
        let values = [
            (
                json!({"@context":"https://w3id.org/codemeta/4.0","type":"schema:Dataset"}),
                true,
            ),
            (
                json!({"@context":["https://w3id.org/codemeta/4.0",null,{"@vocab":"http://schema.org/"}],"type":"Dataset"}),
                false,
            ),
            (
                json!({"@context":["https://w3id.org/codemeta/4.0",{"Dataset":null,"@vocab":"http://schema.org/"}],"@type":"Dataset"}),
                false,
            ),
            (
                json!({"@context":["https://w3id.org/codemeta/4.0",{"Dataset":"schema:Dataset"}],"@type":["SoftwareSourceCode","Dataset"]}),
                true,
            ),
            (
                json!({"@context":["https://w3id.org/codemeta/4.0","https://example.org/context"],"@type":"schema:Dataset"}),
                false,
            ),
            (
                json!({"@context":"https://example.org/context","@type":"https://schema.org/Dataset"}),
                true,
            ),
        ];
        for (mut value, expected) in values {
            let Some(data) = value.as_object_mut() else {
                unreachable!()
            };
            assert_eq!(is_dataset(data), expected, "{data:?}");
            if !expected {
                mark_dataset(data);
                assert!(is_dataset(data));
            }
        }
    }
}
