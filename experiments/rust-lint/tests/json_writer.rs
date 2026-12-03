use citesync_rust::writer::splice_json;
use serde_json::{Value, json};

#[test]
fn planted_codemeta_matches_python_and_keeps_line_endings() -> Result<(), Box<dyn std::error::Error>>
{
    let before = include_str!("../../../tests/write/planted/codemeta.json");
    let expected = include_str!("../../../tests/write/expected/codemeta.json");
    let values: Value = serde_json::from_str(expected)?;
    for line_end in ["\n", "\r\n"] {
        let before = before.replace('\n', line_end);
        let expected = expected.replace('\n', line_end);
        let after = splice_json(&before, &values)?;
        assert_eq!(after, expected);
        assert_eq!(splice_json(&after, &values)?, after);
    }
    Ok(())
}

#[test]
fn leaves_equivalent_values_in_their_original_spelling() -> Result<(), Box<dyn std::error::Error>> {
    let before = r#"{"a":[1, 1.50, "\u00e9"],"b":{"z":0,"x":1}}"#;
    let new = json!({"a": [true, 1.5, "é", "x"], "b": {"x": 1, "z": 0}});
    let after = splice_json(before, &new)?;
    assert_eq!(
        after,
        r#"{"a":[true, 1.50, "\u00e9", "x"],"b":{"z":0,"x":1}}"#
    );
    Ok(())
}

#[test]
fn appends_after_duplicates_without_changing_them() -> Result<(), Box<dyn std::error::Error>> {
    let text = "{\n  \"label\": 1, \"note\": 2, \"label\": 3\n}\n";
    assert_eq!(
        splice_json(text, &json!({"label": 3, "note": 2, "version": "2.0"}))?,
        "{\n  \"label\": 1, \"note\": 2, \"label\": 3,\n  \"version\": \"2.0\"\n}\n",
    );
    assert!(splice_json(text, &json!({"label": 4, "note": 2})).is_err());
    assert!(splice_json(text, &json!({"note": 2})).is_err());
    Ok(())
}

#[test]
fn follows_editor_indentation_for_new_values() -> Result<(), Box<dyn std::error::Error>> {
    let before = "{\n\t\"items\": [\n\t\t{\n\t\t\t\"key\": \"draft\"\n\t\t}\n\t]\n}\n";
    let new = json!({"items": [{"key": "release"}, {"key": "é"}], "new": {"a": [1, 2]}});
    let after = splice_json(before, &new)?;
    assert_eq!(
        after,
        "{\n\t\"items\": [\n\t\t{\n\t\t\t\"key\": \"release\"\n\t\t},\n\t\t{\n\t\t\t\"key\": \"é\"\n\t\t}\n\t],\n\t\"new\": {\n\t\t\"a\": [\n\t\t\t1,\n\t\t\t2\n\t\t]\n\t}\n}\n",
    );
    assert_eq!(
        splice_json("{\"a\": [\n1\n]}", &json!({"a": {"b": 1}}))?,
        "{\"a\": {\n  \"b\": 1\n}}",
    );
    Ok(())
}

#[test]
fn refuses_malformed_or_out_of_range_input() {
    for text in [
        "{",
        r#"{"a":1}{}"#,
        "\u{feff}{}",
        r#"{"a":18446744073709551616}"#,
    ] {
        assert!(splice_json(text, &json!({})).is_err(), "{text:?}");
    }
}
